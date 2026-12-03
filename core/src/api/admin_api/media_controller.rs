//! Where uploaded files are stored, and the settings of plugins

use crate::api::error::ApiError;
use crate::api::post_controller::ExtendedAppState;
use crate::auth::middleware::CurrentUser;
use crate::dto::plugin::PluginManifest;
use crate::entity::plugins;
use crate::media::{self, BatchResult, LocalFiles, MediaError, MediaPage};
use crate::plugin::settings::{self, PluginSettings, SettingDefinition, SettingKind};
use crate::repository::{PostRepository, UserRepository};
use crate::storage::StorageBackend;
use axum::{
    Json,
    extract::{Extension, Path, Query, State},
    http::StatusCode,
};
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

type AppState<PR, UR, SB> = State<Arc<ExtendedAppState<PR, UR, SB>>>;

/// The smallest PNG: one transparent pixel
const TEST_IMAGE: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0x64, 0xf8, 0xcf, 0x50,
    0x0f, 0x00, 0x03, 0x86, 0x01, 0x80, 0x5a, 0x34, 0x7d, 0x6b, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

impl From<MediaError> for ApiError {
    fn from(error: MediaError) -> Self {
        match error {
            MediaError::Refused(reason) => ApiError::bad_request(reason),
            MediaError::Store(reason) => ApiError::new(StatusCode::BAD_GATEWAY, reason),
            MediaError::Internal(e) => ApiError::internal(e),
        }
    }
}

#[derive(Serialize)]
pub struct MediaStore {
    plugin_id: String,
    /// Required settings without a value. Files stay local until they are filled in
    missing: Vec<String>,
}

#[derive(Serialize)]
pub struct MediaResponse {
    /// The plugin that stores new files, if one is enabled
    store: Option<MediaStore>,
    local: LocalFiles,
    external: u64,
}

/// GET /api/admin/media
pub async fn get_media<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
) -> Result<Json<MediaResponse>, ApiError> {
    let store = state.plugin_registry.media_store().await;
    Ok(Json(MediaResponse {
        store: store.map(|plugin| MediaStore {
            missing: plugin.settings.missing().to_vec(),
            plugin_id: plugin.plugin_id,
        }),
        local: media::count_local(&state.db, &*state.storage).await?,
        external: media::count_external(&state.db).await?,
    }))
}

/// POST /api/admin/media/test stores a small image and reads it back
pub async fn test_media_store<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let image = bytes::Bytes::from_static(TEST_IMAGE);
    let url = media::test_store(&state.plugin_registry, image).await?;
    Ok(Json(serde_json::json!({ "url": url })))
}

#[derive(Deserialize)]
pub struct BatchRequest {
    /// `next` from the previous answer
    after: Option<String>,
}

/// POST /api/admin/media/move moves some files. Repeat it until `next` is empty.
pub async fn move_media<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Json(request): Json<BatchRequest>,
) -> Result<Json<BatchResult>, ApiError> {
    if state.plugin_registry.ready_media_store().await.is_none() {
        return Err(ApiError::bad_request(
            "Enable a plugin that stores files, and fill in its settings first",
        ));
    }
    let result = media::move_files(
        &state.db,
        &state.plugin_registry,
        &*state.storage,
        request.after,
    )
    .await?;
    Ok(Json(result))
}

/// POST /api/admin/media/addresses uses the current public address for some of
/// the stored files. Repeat it until `next` is empty.
pub async fn update_media_addresses<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Json(request): Json<BatchRequest>,
) -> Result<Json<BatchResult>, ApiError> {
    let result =
        media::update_addresses(&state.db, &state.plugin_registry, request.after).await?;
    Ok(Json(result))
}

#[derive(Deserialize)]
pub struct ListRequest {
    page: Option<usize>,
    #[serde(default)]
    unused: bool,
}

/// GET /api/admin/media/files?page=1&unused=true
pub async fn list_media_files<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Query(request): Query<ListRequest>,
) -> Result<Json<MediaPage>, ApiError> {
    let page = request.page.unwrap_or(1);
    let files = media::list(&state.db, &*state.storage, page, request.unused).await?;
    Ok(Json(files))
}

/// DELETE /api/admin/media/files/:name
pub async fn delete_media_file<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Extension(user): Extension<Arc<CurrentUser>>,
    Path(name): Path<String>,
) -> Result<StatusCode, ApiError> {
    media::delete(&state.db, &state.plugin_registry, &*state.storage, &name).await?;
    tracing::info!("{} deleted the file {name:?}", user.username);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
pub struct SettingResponse {
    #[serde(flatten)]
    definition: SettingDefinition,
    /// Always empty for secrets
    value: Option<String>,
    is_set: bool,
}

async fn find_plugin(
    db: &DatabaseConnection,
    plugin_id: &str,
) -> Result<(plugins::Model, Vec<SettingDefinition>), ApiError> {
    let plugin = plugins::Entity::find()
        .filter(plugins::Column::PluginId.eq(plugin_id))
        .one(db)
        .await
        .map_err(ApiError::internal)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let definitions = plugin
        .manifest
        .clone()
        .and_then(|m| serde_json::from_value::<PluginManifest>(m).ok())
        .map(|manifest| manifest.settings)
        .unwrap_or_default();
    Ok((plugin, definitions))
}

fn describe(plugin: &plugins::Model, definitions: Vec<SettingDefinition>) -> Vec<SettingResponse> {
    let values = PluginSettings::new(&definitions, plugin.config.as_ref());
    definitions
        .into_iter()
        .map(|definition| {
            let value = values.get(&definition.name).cloned();
            SettingResponse {
                is_set: value.is_some(),
                value: value.filter(|_| definition.kind != SettingKind::Secret),
                definition,
            }
        })
        .collect()
}

/// GET /api/admin/plugins/:id/settings
pub async fn get_plugin_settings<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Path(plugin_id): Path<String>,
) -> Result<Json<Vec<SettingResponse>>, ApiError> {
    let (plugin, definitions) = find_plugin(&state.db, &plugin_id).await?;
    Ok(Json(describe(&plugin, definitions)))
}

/// PUT /api/admin/plugins/:id/settings changes the given settings. An empty text
/// removes a value.
pub async fn update_plugin_settings<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Path(plugin_id): Path<String>,
    Json(changes): Json<HashMap<String, String>>,
) -> Result<Json<Vec<SettingResponse>>, ApiError> {
    let (plugin, definitions) = find_plugin(&state.db, &plugin_id).await?;
    let config = settings::update(&definitions, plugin.config.as_ref(), &changes)
        .map_err(ApiError::bad_request)?;
    let mut model: plugins::ActiveModel = plugin.into();
    model.config = Set(Some(config));
    model.updated_at = Set(chrono::Utc::now().into());
    let plugin = model
        .update(&*state.db)
        .await
        .map_err(ApiError::internal)?;
    state
        .plugin_registry
        .apply_settings(
            &plugin_id,
            PluginSettings::new(&definitions, plugin.config.as_ref()),
        )
        .await;
    Ok(Json(describe(&plugin, definitions)))
}
