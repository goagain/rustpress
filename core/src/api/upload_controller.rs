//! Uploading files, and serving them under /uploads

use crate::api::error::ApiError;
use crate::api::post_controller::ExtendedAppState;
use crate::auth::middleware::{CurrentUser, find_active_user};
use crate::media::{self, DirectUpload};
use crate::repository::{PostRepository, UserRepository};
use crate::storage::StorageBackend;
use axum::{
    Json,
    body::Body,
    extract::{Extension, Multipart, Path, Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

type AppState<PR, UR, SB> = State<Arc<ExtendedAppState<PR, UR, SB>>>;

#[derive(Debug, Serialize)]
pub struct UploadResponse {
    pub url: String,
    pub filename: String,
}

/// Keep uploaded files inert even if opened directly. This also covers files
/// that were stored before uploads were validated.
pub async fn upload_security_headers(request: Request, next: Next) -> Response {
    let download = media::is_download(request.uri().path());
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
    if download {
        headers.insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_static("attachment"),
        );
    }
    response
}

/// Send visitors to files that a plugin stores outside this server
pub async fn redirect_external_files(
    State(db): State<Arc<sea_orm::DatabaseConnection>>,
    request: Request,
    next: Next,
) -> Response {
    let name = request.uri().path().trim_start_matches('/');
    match media::external_url(&db, name).await {
        Ok(Some(url)) => (
            StatusCode::FOUND,
            [
                (header::LOCATION, url),
                (header::CACHE_CONTROL, "public, max-age=3600".to_string()),
            ],
        )
            .into_response(),
        Ok(None) => next.run(request).await,
        Err(e) => ApiError::internal(e).into_response(),
    }
}

/// Read one form field and store it
async fn receive<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    state: &ExtendedAppState<PR, UR, SB>,
    mut multipart: Multipart,
    field_name: &str,
    max_bytes: usize,
) -> Result<Json<UploadResponse>, ApiError> {
    let unreadable = |e: axum::extract::multipart::MultipartError| {
        ApiError::new(e.status(), e.body_text())
    };
    while let Some(field) = multipart.next_field().await.map_err(unreadable)? {
        if field.name() != Some(field_name) {
            continue;
        }
        let filename = field
            .file_name()
            .ok_or_else(|| ApiError::bad_request("The file has no name"))?
            .to_string();
        let data = field.bytes().await.map_err(unreadable)?;
        if data.len() > max_bytes {
            return Err(ApiError::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                format!("The file is larger than {} MB", max_bytes / 1024 / 1024),
            ));
        }
        let url = media::save(
            &state.db,
            &state.plugin_registry,
            &*state.storage,
            &filename,
            data,
        )
        .await?;
        return Ok(Json(UploadResponse { url, filename }));
    }
    Err(ApiError::bad_request(format!(
        "Send the file in the form field {field_name:?}"
    )))
}

/// POST /api/upload/image accepts only images, in the form field "image"
pub async fn upload_image<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    multipart: Multipart,
) -> Result<Json<UploadResponse>, ApiError> {
    receive(&state, multipart, "image", media::MAX_IMAGE_BYTES).await
}

/// POST /api/upload/file accepts all allowed files, in the form field "file"
pub async fn upload_file<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    multipart: Multipart,
) -> Result<Json<UploadResponse>, ApiError> {
    receive(&state, multipart, "file", media::MAX_FILE_BYTES).await
}

#[derive(Deserialize)]
pub struct DirectUploadRequest {
    filename: String,
    size: u64,
}

#[derive(Serialize)]
pub struct DirectUploadResponse {
    /// Empty if files are stored on this server. Use /api/upload/file then.
    upload: Option<DirectUpload>,
}

/// POST /api/upload/direct prepares an upload to the external storage, which does
/// not pass through this server
pub async fn start_direct_upload<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Extension(user): Extension<Arc<CurrentUser>>,
    Json(request): Json<DirectUploadRequest>,
) -> Result<Json<DirectUploadResponse>, ApiError> {
    let upload = media::start_direct(
        &state.db,
        &state.plugin_registry,
        user.id,
        &request.filename,
        request.size,
    )
    .await?;
    Ok(Json(DirectUploadResponse { upload }))
}

/// POST /api/upload/direct/:name publishes the file after it was sent
pub async fn finish_direct_upload<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Extension(user): Extension<Arc<CurrentUser>>,
    Path(name): Path<String>,
) -> Result<Json<UploadResponse>, ApiError> {
    let url = media::finish_direct(&state.db, user.id, &name).await?;
    Ok(Json(UploadResponse {
        url,
        filename: name,
    }))
}

/// Read a body that should have at most `limit` bytes. Some more are received and
/// dropped, because clients that are still sending would not see the answer.
async fn read_body(body: Body, limit: usize) -> Result<Vec<u8>, ApiError> {
    let mut data = Vec::new();
    let mut size = 0;
    let mut chunks = body.into_data_stream();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.map_err(|_| ApiError::bad_request("The file was not sent completely"))?;
        size += chunk.len();
        if size <= limit {
            data.extend_from_slice(&chunk);
        } else if size > limit + 2 * media::MAX_IMAGE_BYTES {
            break;
        }
    }
    if size > limit {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!("The file is larger than {} MB", limit / 1024 / 1024),
        ));
    }
    Ok(data)
}

/// PUT /api/upload/once/:ticket accepts one image as the body. The ticket takes
/// the place of a token, see [`crate::upload_ticket`].
pub async fn upload_with_ticket<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): State<Arc<ExtendedAppState<PR, UR, SB>>>,
    Path(ticket): Path<String>,
    body: Body,
) -> Result<Json<serde_json::Value>, ApiError> {
    // Checked before the file is kept in memory, because anyone can send a request
    let user = match state.upload_tickets.redeem(&ticket) {
        Some(user_id) => find_active_user(&state.db, user_id)
            .await
            .map_err(ApiError::internal)?,
        None => None,
    };
    let Some(user) = user else {
        let _ = read_body(body, 0).await;
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "This address was already used or has expired. Ask for a new one",
        ));
    };

    let data = read_body(body, media::MAX_IMAGE_BYTES).await?;
    if media::detect_image(&data).is_none() {
        return Err(ApiError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "The file is not a PNG, JPEG, GIF, WebP or AVIF image",
        ));
    }
    let url = media::save(
        &state.db,
        &state.plugin_registry,
        &*state.storage,
        "image",
        data.into(),
    )
    .await?;
    tracing::info!("{} uploaded {url}", user.username);
    Ok(Json(serde_json::json!({ "url": url })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn bodies_are_limited() {
        let read = |size: usize, limit| read_body(Body::from(vec![1; size]), limit);
        assert_eq!(read(10, 10).await.unwrap().len(), 10);
        assert!(read(11, 10).await.is_err());
        assert!(read(0, 0).await.unwrap().is_empty());
    }
}
