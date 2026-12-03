//! Image upload controller
//! 
//! Handles image upload requests and delegates to storage backend

use crate::api::error::ApiError;
use crate::api::post_controller::ExtendedAppState;
use crate::auth::middleware::find_active_user;
use crate::repository::{PostRepository, UserRepository};
use crate::storage::StorageBackend;
use axum::{
    body::Body,
    extract::{Extension, Multipart, Path, State},
    http::StatusCode,
    response::Json,
};
use futures::StreamExt;
use serde::Serialize;
use std::sync::Arc;

/// Largest image in bytes
pub const MAX_FILE_SIZE: usize = 10 * 1024 * 1024;

/// Upload response DTO
#[derive(Debug, Serialize)]
pub struct UploadResponse {
    pub url: String,
    pub filename: String,
}

/// Detect an allowed image format from its magic bytes.
/// SVG is deliberately excluded because it can contain scripts.
fn detect_image(data: &[u8]) -> Option<(&'static str, &'static str)> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(("png", "image/png"))
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(("jpg", "image/jpeg"))
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some(("gif", "image/gif"))
    } else if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        Some(("webp", "image/webp"))
    } else if data.len() >= 12 && &data[4..12] == b"ftypavif" {
        Some(("avif", "image/avif"))
    } else {
        None
    }
}

/// Keep uploaded files inert even if opened directly. This also covers files
/// that were stored before uploads were validated.
pub async fn upload_security_headers(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::http::{HeaderValue, header};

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
    response
}

/// Upload image endpoint
/// 
/// Accepts multipart/form-data with an "image" field
/// Returns the URL where the uploaded image can be accessed
pub async fn upload_image<PR, UR, SB>(
    State(state): State<Arc<crate::api::post_controller::ExtendedAppState<PR, UR, SB>>>,
    Extension(_current_user): Extension<Arc<crate::auth::middleware::CurrentUser>>,
    mut multipart: Multipart,
) -> Result<Json<UploadResponse>, StatusCode>
where
    PR: crate::repository::PostRepository,
    UR: crate::repository::UserRepository,
    SB: StorageBackend,
{
    // Find the image field in the multipart data
    while let Some(field) = multipart.next_field().await.map_err(|_| StatusCode::BAD_REQUEST)? {
        let field_name = field.name();
        
        // Only process fields named "image"
        if field_name != Some("image") {
            continue;
        }

        let file_name = field
            .file_name()
            .ok_or(StatusCode::BAD_REQUEST)?
            .to_string();
        
        // Read file data
        let file_data = field
            .bytes()
            .await
            .map_err(|_| StatusCode::BAD_REQUEST)?
            .to_vec();

        if file_data.len() > MAX_FILE_SIZE {
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }

        // The client controls the file name and content type, so derive both
        // from the file contents.
        let (extension, content_type) =
            detect_image(&file_data).ok_or(StatusCode::UNSUPPORTED_MEDIA_TYPE)?;

        // Upload to storage backend
        let url = state.storage
            .upload_file(
                file_data,
                format!("image.{extension}"),
                content_type.to_string(),
            )
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

        return Ok(Json(UploadResponse { url, filename: file_name }));
    }

    Err(StatusCode::BAD_REQUEST)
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
        } else if size > limit + 2 * MAX_FILE_SIZE {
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

    let data = read_body(body, MAX_FILE_SIZE).await?;
    let (extension, content_type) = detect_image(&data).ok_or_else(|| {
        ApiError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "The file is not a PNG, JPEG, GIF, WebP or AVIF image",
        )
    })?;
    let url = state
        .storage
        .upload_file(
            data,
            format!("image.{extension}"),
            content_type.to_string(),
        )
        .await
        .map_err(ApiError::internal)?;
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

    #[test]
    fn accepts_images_by_content() {
        assert_eq!(detect_image(b"\x89PNG\r\n\x1a\n....").unwrap().0, "png");
        assert_eq!(detect_image(&[0xFF, 0xD8, 0xFF, 0xE0]).unwrap().0, "jpg");
        assert_eq!(detect_image(b"RIFF\0\0\0\0WEBPVP8 ").unwrap().0, "webp");
    }

    #[test]
    fn rejects_html_svg_and_empty_files() {
        assert!(detect_image(b"<html><script>alert(1)</script>").is_none());
        assert!(detect_image(b"<svg xmlns='http://www.w3.org/2000/svg'/>").is_none());
        assert!(detect_image(b"").is_none());
    }
}
