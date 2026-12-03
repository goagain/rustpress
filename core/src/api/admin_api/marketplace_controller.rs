//! Installing plugins and themes from the marketplace, and managing themes

use crate::api::error::ApiError;
use crate::api::post_controller::ExtendedAppState;
use crate::entity::{plugins, settings};
use crate::marketplace::{Kind, Listing};
use crate::plugin::registry::{InstallError, InstallOutcome};
use crate::repository::{PostRepository, UserRepository};
use crate::storage::StorageBackend;
use crate::theme::{ACTIVE_THEME_KEY, DEFAULT_THEME_ID};
use axum::{
    extract::{Multipart, Path, State},
    http::StatusCode,
    response::Json,
};
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

impl From<InstallError> for ApiError {
    fn from(error: InstallError) -> Self {
        match error {
            InstallError::Refused(reason) => ApiError::bad_request(reason),
            InstallError::Internal(e) => ApiError::internal(e),
        }
    }
}

fn unavailable(e: anyhow::Error) -> ApiError {
    tracing::error!("Marketplace: {e:#}");
    ApiError::new(
        StatusCode::BAD_GATEWAY,
        format!("The marketplace could not be used: {e}"),
    )
}

/// GET /api/admin/marketplace
pub async fn get_marketplace<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): State<Arc<ExtendedAppState<PR, UR, SB>>>,
) -> Result<Json<Vec<Listing>>, ApiError> {
    let packages = state.marketplace.packages().await.map_err(unavailable)?;
    let plugins: HashMap<String, String> = plugins::Entity::find()
        .all(&*state.db)
        .await
        .map_err(ApiError::internal)?
        .into_iter()
        .map(|p| (p.plugin_id, p.version))
        .collect();
    let themes: HashMap<String, String> = state
        .themes
        .list()
        .into_iter()
        .filter_map(|id| state.themes.get(&id))
        .map(|theme| (theme.id.clone(), theme.manifest.version.clone()))
        .collect();
    let mut listings: Vec<Listing> = Vec::new();
    for package in packages.iter() {
        let installed = match package.kind {
            Kind::Plugin => plugins.get(&package.id),
            Kind::Theme => themes.get(&package.id),
        };
        listings.extend(package.listing(installed.map(String::as_str)));
    }
    Ok(Json(listings))
}

#[derive(Deserialize)]
pub struct InstallRequest {
    kind: Kind,
    id: String,
    /// The version whose permissions the administrator saw
    version: String,
}

#[derive(Serialize)]
pub struct InstallResponse {
    result: InstallOutcome,
}

/// POST /api/admin/marketplace/install
pub async fn install_from_marketplace<
    PR: PostRepository,
    UR: UserRepository,
    SB: StorageBackend,
>(
    State(state): State<Arc<ExtendedAppState<PR, UR, SB>>>,
    Json(request): Json<InstallRequest>,
) -> Result<Json<InstallResponse>, ApiError> {
    let package = state
        .marketplace
        .find(request.kind, &request.id)
        .await
        .map_err(unavailable)?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "This package does not exist"))?;
    let release = package
        .release(&request.version)
        .map_err(ApiError::bad_request)?;
    let data = state
        .marketplace
        .download(release)
        .await
        .map_err(unavailable)?;

    let result = match package.kind {
        Kind::Plugin => {
            let manifest = crate::rpk::parse_rpk(&data)
                .map_err(|e| ApiError::bad_request(e.to_string()))?
                .manifest;
            release
                .check_manifest(&package.id, &manifest)
                .map_err(ApiError::bad_request)?;
            state.plugin_registry.install_plugin(&data).await?
        }
        Kind::Theme => {
            let expected = (package.id.as_str(), request.version.as_str());
            install_theme(&state, data, Some(expected)).await?
        }
    };
    tracing::info!(
        "Installed {} {} from the marketplace",
        package.id,
        request.version
    );
    Ok(Json(InstallResponse { result }))
}

/// Parsing a theme takes CPU time, so it runs on a blocking thread
async fn install_theme<PR, UR, SB>(
    state: &Arc<ExtendedAppState<PR, UR, SB>>,
    data: Vec<u8>,
    expected: Option<(&str, &str)>,
) -> Result<InstallOutcome, ApiError>
where
    PR: PostRepository,
    UR: UserRepository,
    SB: StorageBackend,
{
    let themes = state.themes.clone();
    let expected = expected.map(|(id, version)| (id.to_string(), version.to_string()));
    tokio::task::spawn_blocking(move || themes.install(&data, expected))
        .await
        .map_err(ApiError::internal)?
        .map_err(|e| ApiError::bad_request(format!("{e:#}")))
}

#[derive(Serialize)]
pub struct ThemeResponse {
    id: String,
    name: String,
    version: String,
    description: String,
    author: String,
    active: bool,
    /// Installed from a package, so it can be removed here
    removable: bool,
}

async fn active_theme(db: &DatabaseConnection) -> Result<String, ApiError> {
    Ok(settings::Entity::find()
        .filter(settings::Column::Key.eq(ACTIVE_THEME_KEY))
        .one(db)
        .await
        .map_err(ApiError::internal)?
        .map_or_else(|| DEFAULT_THEME_ID.to_string(), |s| s.value))
}

/// GET /api/admin/themes
pub async fn get_themes<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): State<Arc<ExtendedAppState<PR, UR, SB>>>,
) -> Result<Json<Vec<ThemeResponse>>, ApiError> {
    let selected = active_theme(&state.db).await?;
    let ids = state.themes.list();
    let active = if ids.contains(&selected) {
        selected
    } else {
        DEFAULT_THEME_ID.to_string()
    };
    let themes = ids.iter().filter_map(|id| state.themes.get(id));
    Ok(Json(
        themes
            .map(|theme| ThemeResponse {
                id: theme.id.clone(),
                name: theme.manifest.name.clone(),
                version: theme.manifest.version.clone(),
                description: theme.manifest.description.clone(),
                author: theme.manifest.author.clone(),
                active: theme.id == active,
                removable: state.themes.is_package(&theme.id),
            })
            .collect(),
    ))
}

/// POST /api/admin/themes/upload
pub async fn upload_theme<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): State<Arc<ExtendedAppState<PR, UR, SB>>>,
    mut multipart: Multipart,
) -> Result<Json<InstallResponse>, ApiError> {
    let field = multipart.next_field().await.ok().flatten();
    let field = field.ok_or_else(|| ApiError::bad_request("No file was sent"))?;
    let data = field
        .bytes()
        .await
        .map_err(|e| ApiError::new(e.status(), e.body_text()))?;
    let result = install_theme(&state, data.into(), None).await?;
    Ok(Json(InstallResponse { result }))
}

/// DELETE /api/admin/themes/:id
pub async fn delete_theme<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): State<Arc<ExtendedAppState<PR, UR, SB>>>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    if active_theme(&state.db).await? == id {
        return Err(ApiError::bad_request(
            "This theme is in use. Activate another one first",
        ));
    }
    state
        .themes
        .remove(&id)
        .map_err(|e| ApiError::bad_request(format!("{e:#}")))?;
    Ok(StatusCode::NO_CONTENT)
}
