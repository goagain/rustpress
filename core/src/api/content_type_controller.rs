//! Content type definitions

use crate::api::error::ApiError;
use crate::api::post_controller::ExtendedAppState;
use crate::content::{self, ContentType};
use crate::entity::content_types;
use crate::repository::{PostRepository, UserRepository};
use crate::storage::StorageBackend;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::Json,
};
use sea_orm::EntityTrait;
use std::sync::Arc;

type AppState<PR, UR, SB> = State<Arc<ExtendedAppState<PR, UR, SB>>>;

/// GET /api/content-types
pub async fn get_content_types<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
) -> Result<Json<Vec<ContentType>>, ApiError> {
    let types = content::load(&state.db).await.map_err(ApiError::internal)?;
    Ok(Json(types))
}

/// PUT /api/admin/content-types/:id creates or replaces a type
pub async fn put_content_type<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Path(id): Path<String>,
    Json(definition): Json<ContentType>,
) -> Result<Json<ContentType>, ApiError> {
    let definition = ContentType {
        id,
        plugin: None,
        ..definition
    };
    definition.validate().map_err(ApiError::bad_request)?;

    let mut types = content::load(&state.db).await.map_err(ApiError::internal)?;
    types.retain(|t| t.id != definition.id || t.plugin.is_some());
    if let Some(problem) = content::conflict(&types, &definition) {
        return Err(ApiError::new(StatusCode::CONFLICT, problem));
    }
    content::save(&state.db, &definition)
        .await
        .map_err(ApiError::internal)?;
    Ok(Json(definition))
}

/// DELETE /api/admin/content-types/:id
pub async fn delete_content_type<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let count = state
        .app_state
        .post_repository
        .count_by_type(&id)
        .await
        .map_err(ApiError::internal)?;
    if count > 0 {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            format!("Delete its {count} entries first"),
        ));
    }
    let result = content_types::Entity::delete_by_id(&id)
        .exec(&*state.db)
        .await
        .map_err(ApiError::internal)?;
    if result.rows_affected == 0 {
        return Err(StatusCode::NOT_FOUND.into());
    }
    Ok(StatusCode::NO_CONTENT)
}
