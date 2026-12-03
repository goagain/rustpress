//! Uploaded files. They are always published as `/uploads/<name>`.
//!
//! The files are in the local storage, unless a plugin stores them elsewhere,
//! such as in S3. Then the address redirects to their public address. Content
//! never contains that address, so it does not change when files are moved or
//! the site gets another CDN.
//!
//! Plugins only say where a file should go. The browser sends it there directly,
//! or the server does when it already has the data. An address is used only after
//! the file was found there.

use crate::entity::{media_files, post_drafts, posts, settings};
use crate::plugin::loaded_plugin::LoadedPlugin;
use crate::plugin::registry::PluginRegistry;
use crate::storage::{StorageBackend, StoredFile};
use bytes::{Bytes, BytesMut};
use chrono::{DateTime, Utc};
use reqwest::{Client, Response, StatusCode};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, DbErr, EntityTrait, PaginatorTrait,
    QueryFilter, QuerySelect, Set,
};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use url::{Host, Url};

/// Files that are sent through this server
pub const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_FILE_BYTES: usize = 50 * 1024 * 1024;
/// Files that the browser sends to the external storage
const MAX_DIRECT_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Batches stop after this time, so that the request does not time out
const BATCH_TIME: Duration = Duration::from_secs(10);

/// Uploads that were started but never finished are forgotten after this time
const ABANDONED_HOURS: i64 = 24;

const IMAGES: [(&str, &str); 5] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("avif", "image/avif"),
];

/// Files other than images. HTML, SVG and everything else that browsers run
/// scripts from must not be added.
const OTHER_FILES: [(&str, &str); 18] = [
    ("pdf", "application/pdf"),
    ("epub", "application/epub+zip"),
    ("txt", "text/plain; charset=utf-8"),
    ("csv", "text/csv; charset=utf-8"),
    (
        "docx",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    ),
    (
        "xlsx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    ),
    (
        "pptx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    ),
    ("zip", "application/zip"),
    ("gz", "application/gzip"),
    ("7z", "application/x-7z-compressed"),
    ("mp4", "video/mp4"),
    ("webm", "video/webm"),
    ("mov", "video/quicktime"),
    ("mp3", "audio/mpeg"),
    ("m4a", "audio/mp4"),
    ("ogg", "audio/ogg"),
    ("wav", "audio/wav"),
    ("flac", "audio/flac"),
];

/// Does not follow redirects, because they could lead to another server
static CLIENT: LazyLock<Client> = LazyLock::new(|| {
    Client::builder()
        .user_agent(concat!("RustPress/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(100))
        .build()
        .expect("the HTTP client has a valid configuration")
});

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    /// The file or the request is wrong
    #[error("{0}")]
    Refused(String),
    /// The external storage does not work. The reason is meant for the person
    /// who uploads or moves files.
    #[error("{0}")]
    Store(String),
    #[error("{0}")]
    Internal(String),
}

fn internal(e: impl std::fmt::Display) -> MediaError {
    MediaError::Internal(e.to_string())
}

/// A file that a plugin chooses the destination for
#[derive(Debug, Clone, Default)]
pub struct MediaUpload {
    pub name: String,
    pub content_type: String,
    pub size: u64,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub public_url: String,
}

/// A file that a plugin chooses how to delete
#[derive(Debug, Clone, Default)]
pub struct MediaDeletion {
    pub name: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
}

/// A destination that was checked
struct Target {
    plugin_id: String,
    upload_url: Url,
    headers: BTreeMap<String, String>,
    public_url: Url,
}

// ---- Names and types ----

/// Detect an allowed image format from its magic bytes.
/// SVG is deliberately excluded because it can contain scripts.
pub fn detect_image(data: &[u8]) -> Option<(&'static str, &'static str)> {
    let extension = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "jpg"
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        "gif"
    } else if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        "webp"
    } else if data.len() >= 12 && &data[4..12] == b"ftypavif" {
        "avif"
    } else {
        return None;
    };
    IMAGES.into_iter().find(|(e, _)| *e == extension)
}

/// Find the type of a file by its name
fn type_of(file_name: &str) -> Option<(&'static str, &'static str)> {
    let (_, extension) = file_name.rsplit_once('.')?;
    let extension = extension.to_ascii_lowercase();
    let extension = if extension == "jpeg" { "jpg" } else { &extension };
    IMAGES
        .into_iter()
        .chain(OTHER_FILES)
        .find(|(e, _)| *e == extension)
}

fn is_image(extension: &str) -> bool {
    IMAGES.iter().any(|(e, _)| *e == extension)
}

/// Whether browsers should download a file instead of showing it
pub fn is_download(file_name: &str) -> bool {
    !type_of(file_name).is_some_and(|(_, content_type)| {
        ["image/", "video/", "audio/"]
            .iter()
            .any(|kind| content_type.starts_with(kind))
    })
}

fn unsupported() -> MediaError {
    let extensions: Vec<&str> = IMAGES.iter().chain(&OTHER_FILES).map(|(e, _)| *e).collect();
    MediaError::Refused(format!(
        "This type of file cannot be uploaded. Possible are: {}",
        extensions.join(", ")
    ))
}

/// Create a unique name. Files that people download keep a readable part.
fn new_name(file_name: &str, extension: &str) -> String {
    let id = uuid::Uuid::new_v4();
    if is_image(extension) {
        return format!("{id}.{extension}");
    }
    let stem = file_name.rsplit_once('.').map_or("", |(stem, _)| stem);
    let words: Vec<String> = stem
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let mut readable = words.join("-");
    readable.truncate(60);
    let id = id.simple().to_string();
    match readable.trim_end_matches('-') {
        "" => format!("{id}.{extension}"),
        readable => format!("{}-{readable}.{extension}", &id[..12]),
    }
}

// ---- External storage ----

/// Where a file is, if a plugin stores it
pub async fn external_url(db: &DatabaseConnection, name: &str) -> Result<Option<String>, DbErr> {
    let file = media_files::Entity::find_by_id(name).one(db).await?;
    Ok(file.filter(|f| f.uploaded).map(|f| f.url))
}

/// Plugins can only choose addresses on servers that the administrator entered
fn check_url(plugin: &LoadedPlugin, what: &str, url: &str) -> Result<Url, MediaError> {
    Url::parse(url)
        .ok()
        .filter(|url| plugin.settings.allows(url))
        .ok_or_else(|| {
            // The address can contain a signature, so it is not shown
            MediaError::Store(format!(
                "The plugin chose {what} that is not on a server from its settings"
            ))
        })
}

/// Ask the plugin where a file goes
async fn find_target(
    plugins: &PluginRegistry,
    name: &str,
    content_type: &str,
    size: u64,
) -> Result<Target, MediaError> {
    let plugin = plugins
        .ready_media_store()
        .await
        .ok_or_else(|| MediaError::Store("No plugin is ready to store files".to_string()))?;
    let upload = MediaUpload {
        name: name.to_string(),
        content_type: content_type.to_string(),
        size,
        ..Default::default()
    };
    let upload = plugins
        .store_media(&plugin, upload)
        .await
        .map_err(|e| MediaError::Store(format!("{e:#}")))?;
    let upload_url = check_url(&plugin, "an upload address", &upload.url)?;
    let public_url = check_url(&plugin, "a public address", &upload.public_url)?;
    let is_local = match public_url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        Some(Host::Domain(name)) => name == "localhost",
        None => false,
    };
    if public_url.scheme() != "https" && !is_local {
        return Err(MediaError::Store(
            "The public address must start with https://, or browsers do not show the files"
                .to_string(),
        ));
    }
    Ok(Target {
        plugin_id: plugin.plugin_id,
        upload_url,
        headers: upload.headers,
        public_url,
    })
}

/// Read a body, but stop when it is too long
async fn read_body(mut response: Response, max_bytes: usize) -> Result<Bytes, String> {
    let mut body = BytesMut::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        body.extend_from_slice(&chunk);
        if body.len() > max_bytes {
            return Err("the response is too long".to_string());
        }
    }
    Ok(body.freeze())
}

/// Describe a failed request without its address, which can contain a signature
fn describe(error: &reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "the server did not answer in time"
    } else if error.is_connect() {
        "could not connect to the server"
    } else {
        "the request failed"
    }
}

/// S3 explains errors in XML, such as `<Code>InvalidAccessKeyId</Code>`
fn explain(body: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(body);
    let find = |tag: &str| {
        let (_, rest) = text.split_once(&format!("<{tag}>"))?;
        let (value, _) = rest.split_once(&format!("</{tag}>"))?;
        Some(value.chars().take(300).collect::<String>())
    };
    Some(match (find("Code")?, find("Message")) {
        (code, Some(message)) => format!("{code}, {message}"),
        (code, None) => code,
    })
}

/// Send data that this server has
async fn send(target: &Target, content_type: &str, data: Bytes) -> Result<(), MediaError> {
    let mut request = CLIENT
        .put(target.upload_url.clone())
        .header("content-type", content_type);
    for (name, value) in &target.headers {
        request = request.header(name, value);
    }
    let response = request
        .body(data)
        .send()
        .await
        .map_err(|e| MediaError::Store(format!("Could not store the file: {}", describe(&e))))?;
    if response.status().is_success() {
        return Ok(());
    }
    Err(refusal("The storage server refused the file", response).await)
}

async fn refusal(what: &str, response: Response) -> MediaError {
    let status = response.status();
    let body = read_body(response, 64 * 1024).await.unwrap_or_default();
    let reason = explain(&body).unwrap_or_default();
    MediaError::Store(format!("{what}: {status} {reason}").trim_end().to_string())
}

/// What is found at a public address
struct Found {
    content_type: String,
    size: Option<u64>,
    start: Bytes,
}

async fn look_up(url: &Url) -> Result<Found, String> {
    const START_BYTES: usize = 64;
    let response = CLIENT
        .get(url.clone())
        .header("range", format!("bytes=0-{}", START_BYTES - 1))
        // Compressed answers do not tell the size
        .header("accept-encoding", "identity")
        .send()
        .await
        .map_err(|e| describe(&e).to_string())?;
    let header = |name: &str| {
        let value = response.headers().get(name)?.to_str().ok()?;
        Some(value.to_string())
    };
    let size = match response.status() {
        StatusCode::OK => header("content-length"),
        StatusCode::PARTIAL_CONTENT => {
            header("content-range").and_then(|r| Some(r.rsplit_once('/')?.1.to_string()))
        }
        status => return Err(format!("the server answered {status}")),
    };
    let content_type = header("content-type").unwrap_or_default();
    let mut response = response;
    let mut start = BytesMut::new();
    while start.len() < START_BYTES {
        match response.chunk().await.map_err(|e| e.to_string())? {
            Some(chunk) => start.extend_from_slice(&chunk),
            None => break,
        }
    }
    start.truncate(START_BYTES);
    Ok(Found {
        content_type,
        size: size.and_then(|s| s.parse().ok()),
        start: start.freeze(),
    })
}

/// Check that visitors can read the file that was stored
async fn verify(
    url: &Url,
    name: &str,
    content_type: &str,
    size: u64,
    data: Option<&Bytes>,
) -> Result<(), MediaError> {
    let check = async || {
        let found = look_up(url).await?;
        let base = |t: &str| t.split(';').next().unwrap_or_default().trim().to_lowercase();
        if found.size != Some(size) {
            return Err("the size is different".to_string());
        }
        if base(&found.content_type) != base(content_type) {
            return Err(format!(
                "the type is {:?} and not {content_type:?}",
                found.content_type
            ));
        }
        // A file that claims to be an image must be one
        let extension = type_of(name).map(|(e, _)| e);
        if extension.is_some_and(is_image)
            && detect_image(&found.start).map(|(e, _)| e) != extension
        {
            return Err("the content does not match the file type".to_string());
        }
        if data.is_some_and(|data| !data.starts_with(&found.start)) {
            return Err("the content is different".to_string());
        }
        Ok(())
    };
    let mut problem = String::new();
    // Some services need a moment until a new file is available
    for attempt in 0..3 {
        tokio::time::sleep(Duration::from_secs(attempt)).await;
        match check().await {
            Ok(()) => return Ok(()),
            Err(e) => problem = e,
        }
    }
    Err(MediaError::Store(format!(
        "The file could not be read from {url}: {problem}. Check the public address in the \
         settings of the plugin, and that everyone can read the files"
    )))
}

/// Store data that this server has in the external storage
async fn store_externally(
    db: &DatabaseConnection,
    plugins: &PluginRegistry,
    name: &str,
    content_type: &str,
    data: Bytes,
) -> Result<(), MediaError> {
    let target = try_store(plugins, name, content_type, data.clone()).await?;
    media_files::ActiveModel {
        name: Set(name.to_string()),
        url: Set(target.public_url.into()),
        plugin_id: Set(target.plugin_id),
        content_type: Set(content_type.to_string()),
        size: Set(data.len() as i64),
        user_id: Set(None),
        uploaded: Set(true),
        created_at: Set(Utc::now().into()),
    }
    .insert(db)
    .await
    .map_err(internal)?;
    Ok(())
}

async fn try_store(
    plugins: &PluginRegistry,
    name: &str,
    content_type: &str,
    data: Bytes,
) -> Result<Target, MediaError> {
    let size = data.len() as u64;
    let target = find_target(plugins, name, content_type, size).await?;
    send(&target, content_type, data.clone()).await?;
    verify(&target.public_url, name, content_type, size, Some(&data)).await?;
    Ok(target)
}

/// Store a small image to check the settings. Returns its public address.
pub async fn test_store(plugins: &PluginRegistry, image: Bytes) -> Result<String, MediaError> {
    let (_, content_type) = detect_image(&image).ok_or_else(|| internal("not an image"))?;
    let target = try_store(plugins, "rustpress-test.png", content_type, image).await?;
    Ok(target.public_url.into())
}

// ---- Uploads ----

/// Store a file that was sent to this server, and return its address
pub async fn save(
    db: &DatabaseConnection,
    plugins: &PluginRegistry,
    storage: &impl StorageBackend,
    file_name: &str,
    data: Bytes,
) -> Result<String, MediaError> {
    // The sender chooses the name, so images are recognized by their content
    let (extension, content_type) = match detect_image(&data) {
        Some(image) => image,
        None => type_of(file_name)
            .filter(|(extension, _)| !is_image(extension))
            .ok_or_else(unsupported)?,
    };
    let name = new_name(file_name, extension);
    if plugins.ready_media_store().await.is_some() {
        store_externally(db, plugins, &name, content_type, data).await?;
    } else {
        storage.write_file(&name, &data).await.map_err(internal)?;
    }
    Ok(format!("/uploads/{name}"))
}

/// Where the browser sends a file
#[derive(Debug, Serialize)]
pub struct DirectUpload {
    /// Identifies the upload when it is finished
    pub name: String,
    pub method: &'static str,
    pub url: String,
    pub headers: BTreeMap<String, String>,
}

/// Prepare an upload from the browser to the external storage. Returns nothing
/// if files are stored on this server.
pub async fn start_direct(
    db: &DatabaseConnection,
    plugins: &PluginRegistry,
    user_id: i64,
    file_name: &str,
    size: u64,
) -> Result<Option<DirectUpload>, MediaError> {
    let (extension, content_type) = type_of(file_name).ok_or_else(unsupported)?;
    if plugins.ready_media_store().await.is_none() {
        return Ok(None);
    }
    if size == 0 || size > MAX_DIRECT_BYTES {
        return Err(MediaError::Refused(
            "The file is empty or larger than 2 GB".to_string(),
        ));
    }
    let name = new_name(file_name, extension);
    let target = find_target(plugins, &name, content_type, size).await?;

    let now = Utc::now();
    media_files::Entity::delete_many()
        .filter(media_files::Column::Uploaded.eq(false))
        .filter(media_files::Column::CreatedAt.lt(now - chrono::Duration::hours(ABANDONED_HOURS)))
        .exec(db)
        .await
        .map_err(internal)?;
    media_files::ActiveModel {
        name: Set(name.clone()),
        url: Set(target.public_url.into()),
        plugin_id: Set(target.plugin_id),
        content_type: Set(content_type.to_string()),
        size: Set(size as i64),
        user_id: Set(Some(user_id)),
        uploaded: Set(false),
        created_at: Set(now.into()),
    }
    .insert(db)
    .await
    .map_err(internal)?;

    let mut headers = target.headers;
    headers.insert("Content-Type".to_string(), content_type.to_string());
    Ok(Some(DirectUpload {
        name,
        method: "PUT",
        url: target.upload_url.into(),
        headers,
    }))
}

/// Start to use a file that the browser has sent, and return its address
pub async fn finish_direct(
    db: &DatabaseConnection,
    user_id: i64,
    name: &str,
) -> Result<String, MediaError> {
    let file = media_files::Entity::find_by_id(name)
        .filter(media_files::Column::UserId.eq(user_id))
        .one(db)
        .await
        .map_err(internal)?
        .ok_or_else(|| MediaError::Refused("This upload does not exist".to_string()))?;
    if !file.uploaded {
        let url = Url::parse(&file.url).map_err(internal)?;
        verify(&url, name, &file.content_type, file.size as u64, None).await?;
        let mut file: media_files::ActiveModel = file.into();
        file.uploaded = Set(true);
        file.update(db).await.map_err(internal)?;
    }
    Ok(format!("/uploads/{name}"))
}

// ---- Existing files ----

#[derive(Debug, Default, Serialize)]
pub struct LocalFiles {
    /// Files that are only in the local storage
    pub count: usize,
    pub bytes: u64,
}

/// Files that no plugin stores, in alphabetical order
async fn local_files(
    db: &DatabaseConnection,
    storage: &impl StorageBackend,
) -> Result<Vec<StoredFile>, MediaError> {
    let external: HashSet<String> = media_files::Entity::find()
        .filter(media_files::Column::Uploaded.eq(true))
        .select_only()
        .column(media_files::Column::Name)
        .into_tuple()
        .all(db)
        .await
        .map_err(internal)?
        .into_iter()
        .collect();
    let mut files = storage.list_files().await.map_err(internal)?;
    files.retain(|file| type_of(&file.name).is_some() && !external.contains(&file.name));
    files.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(files)
}

pub async fn count_local(
    db: &DatabaseConnection,
    storage: &impl StorageBackend,
) -> Result<LocalFiles, MediaError> {
    let files = local_files(db, storage).await?;
    Ok(LocalFiles {
        count: files.len(),
        bytes: files.iter().map(|file| file.size).sum(),
    })
}

/// How many files plugins store
pub async fn count_external(db: &DatabaseConnection) -> Result<u64, MediaError> {
    media_files::Entity::find()
        .filter(media_files::Column::Uploaded.eq(true))
        .count(db)
        .await
        .map_err(internal)
}

#[derive(Debug, Serialize)]
pub struct FailedFile {
    name: String,
    reason: String,
}

#[derive(Debug, Default, Serialize)]
pub struct BatchResult {
    done: usize,
    failed: Vec<FailedFile>,
    /// Pass this to continue. Empty if every file was tried.
    next: Option<String>,
}

/// Collects results until the time is over
struct Batch {
    start: Instant,
    result: BatchResult,
}

impl Batch {
    fn new() -> Self {
        Self {
            start: Instant::now(),
            result: BatchResult::default(),
        }
    }

    /// Add the result for a file. Returns whether to stop here.
    fn add(
        &mut self,
        name: &str,
        result: Result<(), MediaError>,
        is_last: bool,
    ) -> Result<bool, MediaError> {
        match result {
            Ok(()) => self.result.done += 1,
            Err(MediaError::Internal(e)) => return Err(MediaError::Internal(e)),
            Err(e) => self.result.failed.push(FailedFile {
                name: name.to_string(),
                reason: e.to_string(),
            }),
        }
        let stop = !is_last && self.start.elapsed() > BATCH_TIME;
        if stop {
            self.result.next = Some(name.to_string());
        }
        Ok(stop)
    }
}

async fn move_file(
    db: &DatabaseConnection,
    plugins: &PluginRegistry,
    storage: &impl StorageBackend,
    name: &str,
) -> Result<(), MediaError> {
    let data: Bytes = storage.read_file(name).await.map_err(internal)?.into();
    let (extension, content_type) = type_of(name).ok_or_else(unsupported)?;
    // A file with the wrong extension would not be shown from there
    if is_image(extension) && detect_image(&data).map(|(e, _)| e) != Some(extension) {
        return Err(MediaError::Refused(
            "The content does not match the file type".to_string(),
        ));
    }
    store_externally(db, plugins, name, content_type, data).await
}

async fn update_address(
    db: &DatabaseConnection,
    plugins: &PluginRegistry,
    file: media_files::Model,
) -> Result<(), MediaError> {
    let size = file.size as u64;
    let target = find_target(plugins, &file.name, &file.content_type, size).await?;
    if target.public_url.as_str() == file.url {
        return Ok(());
    }
    verify(&target.public_url, &file.name, &file.content_type, size, None).await?;
    let mut file: media_files::ActiveModel = file.into();
    file.url = Set(target.public_url.into());
    file.update(db).await.map_err(internal)?;
    Ok(())
}

/// Move a part of the local files to the external storage. The local copies are
/// kept.
pub async fn move_files(
    db: &DatabaseConnection,
    plugins: &PluginRegistry,
    storage: &impl StorageBackend,
    after: Option<String>,
) -> Result<BatchResult, MediaError> {
    let mut files = local_files(db, storage).await?;
    files.retain(|file| after.as_ref().is_none_or(|after| file.name > *after));
    let mut batch = Batch::new();
    let count = files.len();
    for (i, file) in files.iter().enumerate() {
        let result = move_file(db, plugins, storage, &file.name).await;
        if batch.add(&file.name, result, i + 1 == count)? {
            break;
        }
    }
    Ok(batch.result)
}

/// Use the current public address of the plugin for files that it stored before,
/// for example after the CDN was changed. Files that cannot be read from the new
/// address keep the old one.
pub async fn update_addresses(
    db: &DatabaseConnection,
    plugins: &PluginRegistry,
    after: Option<String>,
) -> Result<BatchResult, MediaError> {
    let plugin = plugins
        .ready_media_store()
        .await
        .ok_or_else(|| MediaError::Refused("No plugin is ready to store files".to_string()))?;
    let mut files = media_files::Entity::find()
        .filter(media_files::Column::Uploaded.eq(true))
        .filter(media_files::Column::PluginId.eq(&plugin.plugin_id))
        .all(db)
        .await
        .map_err(internal)?;
    files.retain(|file| after.as_ref().is_none_or(|after| file.name > *after));
    files.sort_by(|a, b| a.name.cmp(&b.name));
    let mut batch = Batch::new();
    let count = files.len();
    for (i, file) in files.into_iter().enumerate() {
        let name = file.name.clone();
        let result = update_address(db, plugins, file).await;
        if batch.add(&name, result, i + 1 == count)? {
            break;
        }
    }
    Ok(batch.result)
}

// ---- List and delete ----

/// Where a file is used
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Use {
    pub title: String,
    /// Empty for drafts of new entries and for the site settings
    pub post_id: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct MediaFile {
    pub name: String,
    pub url: String,
    pub is_image: bool,
    pub size: u64,
    pub created_at: DateTime<Utc>,
    /// Whether a plugin stores the file
    pub external: bool,
    pub used_in: Vec<Use>,
}

#[derive(Debug, Serialize)]
pub struct MediaPage {
    pub files: Vec<MediaFile>,
    /// Number of files on all pages
    pub total: usize,
}

const FILES_PER_PAGE: usize = 24;

/// Find the names of uploaded files in a text
fn names_in(text: &str) -> HashSet<String> {
    text.split("/uploads/")
        .skip(1)
        .filter_map(|rest| {
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || "-_.%".contains(c)))
                .unwrap_or(rest.len());
            // A sentence can end after the address
            let name = rest[..end].trim_end_matches('.');
            let name = percent_encoding::percent_decode_str(name).decode_utf8().ok()?;
            (!name.is_empty()).then(|| name.into_owned())
        })
        .collect()
}

/// Find where files are used: in entries, their drafts and the site settings.
/// Deleted entries and old versions are not included.
async fn find_uses(db: &DatabaseConnection) -> Result<HashMap<String, Vec<Use>>, MediaError> {
    let mut uses: HashMap<String, Vec<Use>> = HashMap::new();
    let mut add = |text: String, place: Use| {
        for name in names_in(&text) {
            let places = uses.entry(name).or_default();
            if !places.contains(&place) {
                places.push(place.clone());
            }
        }
    };
    let entries = posts::Entity::find()
        .filter(posts::Column::DeletedAt.is_null())
        .all(db)
        .await
        .map_err(internal)?;
    for post in entries {
        let text = format!("{}\n{}", post.content, post.fields);
        add(text, Use { title: post.title, post_id: Some(post.id) });
    }
    for draft in post_drafts::Entity::find().all(db).await.map_err(internal)? {
        let text = format!("{}\n{}", draft.content, draft.fields);
        let title = format!("{} (draft)", draft.title);
        add(text, Use { title, post_id: draft.post_id });
    }
    for setting in settings::Entity::find().all(db).await.map_err(internal)? {
        let title = "Site settings".to_string();
        add(setting.value, Use { title, post_id: None });
    }
    Ok(uses)
}

/// List uploaded files, the newest first. Pages start at 1.
pub async fn list(
    db: &DatabaseConnection,
    storage: &impl StorageBackend,
    page: usize,
    only_unused: bool,
) -> Result<MediaPage, MediaError> {
    let mut uses = find_uses(db).await?;
    let mut file = |name: String, size: u64, created_at: DateTime<Utc>, external: bool| MediaFile {
        url: format!("/uploads/{name}"),
        is_image: type_of(&name).is_some_and(|(extension, _)| is_image(extension)),
        used_in: uses.remove(&name).unwrap_or_default(),
        name,
        size,
        created_at,
        external,
    };
    let mut files: Vec<MediaFile> = media_files::Entity::find()
        .filter(media_files::Column::Uploaded.eq(true))
        .all(db)
        .await
        .map_err(internal)?
        .into_iter()
        .map(|f| file(f.name, f.size as u64, f.created_at.to_utc(), true))
        .collect();
    for f in local_files(db, storage).await? {
        files.push(file(f.name, f.size, f.modified.into(), false));
    }
    files.retain(|file| !only_unused || file.used_in.is_empty());
    files.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.name.cmp(&b.name)));
    let total = files.len();
    let start = page.saturating_sub(1).saturating_mul(FILES_PER_PAGE);
    Ok(MediaPage {
        files: files.into_iter().skip(start).take(FILES_PER_PAGE).collect(),
        total,
    })
}

/// Delete a file everywhere, including the copy that stays on this server after a
/// file was moved. Nothing is forgotten until the external storage has deleted it,
/// so this can be repeated after an error.
pub async fn delete(
    db: &DatabaseConnection,
    plugins: &PluginRegistry,
    storage: &impl StorageBackend,
    name: &str,
) -> Result<(), MediaError> {
    let external = media_files::Entity::find_by_id(name)
        .filter(media_files::Column::Uploaded.eq(true))
        .one(db)
        .await
        .map_err(internal)?;
    // Only names from the list are used as paths
    let files = storage.list_files().await.map_err(internal)?;
    let is_local = type_of(name).is_some() && files.iter().any(|file| file.name == name);
    if external.is_none() && !is_local {
        return Err(MediaError::Refused("This file does not exist".to_string()));
    }
    if let Some(file) = &external {
        delete_externally(plugins, file).await?;
    }
    if is_local {
        storage.delete_file(name).await.map_err(internal)?;
    }
    if external.is_some() {
        media_files::Entity::delete_by_id(name)
            .exec(db)
            .await
            .map_err(internal)?;
    }
    Ok(())
}

async fn delete_externally(
    plugins: &PluginRegistry,
    file: &media_files::Model,
) -> Result<(), MediaError> {
    let plugin = plugins
        .ready_media_store()
        .await
        .filter(|plugin| plugin.plugin_id == file.plugin_id)
        .ok_or_else(|| {
            MediaError::Refused(format!(
                "The plugin {} stores this file. Enable it and fill in its settings first",
                file.plugin_id
            ))
        })?;
    if !plugin.registered_hooks.iter().any(|hook| hook == "delete_media") {
        return Err(MediaError::Refused(
            "The installed version of the plugin cannot delete files. Update it first".to_string(),
        ));
    }
    // Storage servers also report success for files that do not exist. With other
    // settings, the file would therefore stay there and be forgotten here.
    let target = find_target(plugins, &file.name, &file.content_type, file.size as u64).await?;
    if target.public_url.as_str() != file.url {
        return Err(MediaError::Refused(
            "The settings of the plugin were changed after this file was stored. Choose \
             \"Use the new public address\" first"
                .to_string(),
        ));
    }

    let deletion = MediaDeletion {
        name: file.name.clone(),
        ..Default::default()
    };
    let deletion = plugins
        .delete_media(&plugin, deletion)
        .await
        .map_err(|e| MediaError::Store(format!("{e:#}")))?;
    let mut request = CLIENT.delete(check_url(&plugin, "an address", &deletion.url)?);
    for (name, value) in &deletion.headers {
        request = request.header(name, value);
    }
    let response = request
        .send()
        .await
        .map_err(|e| MediaError::Store(format!("Could not delete the file: {}", describe(&e))))?;
    let status = response.status();
    if status.is_success() || status == StatusCode::NOT_FOUND {
        return Ok(());
    }
    Err(refusal("The storage server did not delete the file", response).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_used_files() {
        let text = r#"![a](/uploads/a-1.png) <img src="https://x.example/uploads/b.jpg?w=1">
            {"cover":"/uploads/c.webp"} See /uploads/d.pdf. /uploads/e%20f.zip /uploads/ /other/g.png"#;
        let mut names: Vec<String> = names_in(text).into_iter().collect();
        names.sort();
        assert_eq!(names, ["a-1.png", "b.jpg", "c.webp", "d.pdf", "e f.zip"]);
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
        for name in ["a.html", "a.svg", "a.js", "a.xml", "a.xhtml", "a", "pdf", "a.pdf.html"] {
            assert!(type_of(name).is_none(), "{name}");
        }
    }

    #[test]
    fn file_types() {
        assert_eq!(type_of("a.JPEG").unwrap(), ("jpg", "image/jpeg"));
        assert_eq!(type_of("a.b.pdf").unwrap().1, "application/pdf");
        assert!(is_download("a.pdf") && is_download("a.zip") && is_download("a.html"));
        assert!(!is_download("a.png") && !is_download("a.mp4") && !is_download("a.mp3"));
    }

    #[test]
    fn names() {
        assert!(new_name("../../My Report (final).pdf", "pdf").ends_with("-my-report-final.pdf"));
        assert!(!new_name("secret holiday.png", "png").contains("holiday"));
        let chinese = new_name("报告.pdf", "pdf");
        assert_eq!(chinese.len(), 32 + 4, "{chinese}");
        assert!(new_name(&"a".repeat(500), "zip").len() < 100);
        assert_ne!(new_name("a.pdf", "pdf"), new_name("a.pdf", "pdf"));
    }

    #[test]
    fn s3_errors() {
        let body = b"<?xml version=\"1.0\"?><Error><Code>NoSuchBucket</Code><Message>No bucket</Message></Error>";
        assert_eq!(explain(body).unwrap(), "NoSuchBucket, No bucket");
        assert!(explain(b"<html>502</html>").is_none());
    }
}
