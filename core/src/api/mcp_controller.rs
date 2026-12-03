//! An MCP server, so that AI assistants can work with the content of the site.
//!
//! It is stateless and answers every POST to `/mcp` with one JSON object. Clients
//! of protocol version 2026-07-28 describe each request in its metadata. Older
//! clients start with `initialize`, which needs no session here.

use crate::api::error::ApiError;
use crate::api::oauth_controller::site_origin;
use crate::api::post_controller::{ExtendedAppState, create_post, delete_post, update_post};
use crate::api::upload_controller::MAX_FILE_SIZE;
use crate::auth::api_token::{self, Scope};
use crate::auth::middleware::{CurrentUser, bearer_token};
use crate::content::{self, ContentType};
use crate::dto::{CreatePostRequest, Post, SaveDraftRequest, UpdatePostRequest};
use crate::repository::{PostRepository, UserRepository};
use crate::storage::StorageBackend;
use crate::theme::view::entry_url;
use crate::upload_ticket;
use axum::{
    Json,
    body::Bytes,
    extract::{Extension, Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use std::sync::Arc;

const VERSION: &str = "2026-07-28";
/// Versions that start with `initialize`, newest first
const OLDER_VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];

const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
const SERVER_KEY: &str = "io.modelcontextprotocol/serverInfo";

const PARSE_ERROR: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const HEADER_MISMATCH: i32 = -32020;
const UNSUPPORTED_VERSION: i32 = -32022;

const INSTRUCTIONS: &str = "Manage the posts and other entries of this website. \
Content is Markdown. Entries have a content type with its own fields: call list_content_types \
before using a type other than \"post\". create_entry and update_entry change the public website \
immediately. Use save_draft if the person wants to review the text first. To use an image file, \
call prepare_image_upload and send the file to the address it returns.";

struct RpcError {
    status: StatusCode,
    code: i32,
    message: String,
    data: Option<Value>,
}

impl RpcError {
    fn new(status: StatusCode, code: i32, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            data: None,
        }
    }

    fn bad_request(code: i32, message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, code, message)
    }

    fn respond(self, id: Option<&Value>) -> Response {
        let mut error = json!({ "code": self.code, "message": self.message });
        if let Some(data) = self.data {
            error["data"] = data;
        }
        let mut body = json!({ "jsonrpc": "2.0", "error": error });
        if let Some(id) = id {
            body["id"] = id.clone();
        }
        (self.status, Json(body)).into_response()
    }
}

/// Tell the client how to get a token with the scope
fn challenge(status: StatusCode, origin: &str, scope: Scope, error: &str) -> Response {
    let value = format!(
        "Bearer {error}scope=\"{}\", \
         resource_metadata=\"{origin}/.well-known/oauth-protected-resource/mcp\"",
        scope.id()
    );
    let message = match status {
        StatusCode::FORBIDDEN => format!("The token needs the permission {}", scope.id()),
        _ => "Sign in to use this server".to_string(),
    };
    let mut response = (status, Json(json!({ "message": message }))).into_response();
    if let Ok(value) = HeaderValue::from_str(&value) {
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, value);
    }
    response
}

fn header_text(headers: &HeaderMap, name: &str) -> Option<String> {
    headers.get(name)?.to_str().ok().map(str::to_string)
}

/// Names that do not fit into a header are sent as `=?base64?...?=`
fn decode_header(value: String) -> Option<String> {
    match value
        .strip_prefix("=?base64?")
        .and_then(|v| v.strip_suffix("?="))
    {
        Some(encoded) => String::from_utf8(STANDARD.decode(encoded).ok()?).ok(),
        None => Some(value),
    }
}

/// Check the version and that the headers describe the same request as the body.
/// Returns whether the client uses the current protocol.
fn check_protocol(headers: &HeaderMap, method: &str, params: &Value) -> Result<bool, RpcError> {
    let in_header = header_text(headers, "mcp-protocol-version");
    let in_body = params["_meta"][VERSION_KEY].as_str();
    let is_older = match (&in_header, in_body) {
        _ if method == "initialize" => true,
        (Some(version), None) => OLDER_VERSIONS.contains(&version.as_str()),
        (None, None) => true,
        _ => false,
    };
    if is_older {
        return Ok(false);
    }

    let Some(version) = in_body else {
        return Err(RpcError::bad_request(
            INVALID_PARAMS,
            format!("params._meta needs {VERSION_KEY}"),
        ));
    };
    let mismatch = |name: &str| {
        RpcError::bad_request(
            HEADER_MISMATCH,
            format!("The header {name} is missing or does not match the body"),
        )
    };
    if in_header.as_deref() != Some(version) {
        return Err(mismatch("MCP-Protocol-Version"));
    }
    if version != VERSION {
        let mut error = RpcError::bad_request(UNSUPPORTED_VERSION, "Unsupported protocol version");
        error.data = Some(json!({ "supported": [VERSION], "requested": version }));
        return Err(error);
    }
    if !params["_meta"][CAPABILITIES_KEY].is_object() {
        return Err(RpcError::bad_request(
            INVALID_PARAMS,
            format!("params._meta needs {CAPABILITIES_KEY}"),
        ));
    }
    if header_text(headers, "mcp-method").as_deref() != Some(method) {
        return Err(mismatch("Mcp-Method"));
    }
    if method == "tools/call" {
        let name = header_text(headers, "mcp-name").and_then(decode_header);
        if name.is_none() || name.as_deref() != params["name"].as_str() {
            return Err(mismatch("Mcp-Name"));
        }
    }
    Ok(true)
}

/// POST /mcp
pub async fn mcp<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): State<Arc<ExtendedAppState<PR, UR, SB>>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let origin = match site_origin(&state.db, &headers).await {
        Ok(origin) => origin,
        Err(e) => return e.into_response(),
    };
    // Pages of other sites must not use a server that only this browser can reach
    if headers
        .get(header::ORIGIN)
        .is_some_and(|value| value.as_bytes() != origin.as_bytes())
    {
        return RpcError::new(
            StatusCode::FORBIDDEN,
            INVALID_REQUEST,
            "Requests from other websites are not allowed",
        )
        .respond(None);
    }

    let authenticated = match bearer_token(&headers) {
        Some(token) => api_token::authenticate(&state.db, &token).await,
        None => Ok(None),
    };
    let (user, scopes) = match authenticated {
        Ok(Some(authenticated)) => authenticated,
        Ok(None) => {
            return challenge(StatusCode::UNAUTHORIZED, &origin, Scope::PostsWrite, "");
        }
        Err(e) => return ApiError::internal(e).into_response(),
    };

    let Ok(message) = serde_json::from_slice::<Value>(&body) else {
        return RpcError::bad_request(PARSE_ERROR, "The body is not JSON").respond(None);
    };
    let Some(method) = message["method"].as_str() else {
        return RpcError::bad_request(INVALID_REQUEST, "The body is not a request").respond(None);
    };
    let Some(id) = message.get("id") else {
        // Notifications, such as notifications/initialized, need no action
        return StatusCode::ACCEPTED.into_response();
    };
    let params = &message["params"];
    let is_current = match check_protocol(&headers, method, params) {
        Ok(is_current) => is_current,
        Err(e) => return e.respond(Some(id)),
    };

    let server = json!({ "name": "RustPress", "version": env!("CARGO_PKG_VERSION") });
    let mut result = match method {
        "server/discover" if is_current => json!({
            "supportedVersions": [VERSION],
            "capabilities": { "tools": {} },
            "instructions": INSTRUCTIONS,
            "ttlMs": 300_000,
            "cacheScope": "public",
        }),
        "initialize" => {
            let requested = params["protocolVersion"].as_str().unwrap_or_default();
            let version = OLDER_VERSIONS
                .into_iter()
                .find(|v| *v == requested)
                .unwrap_or(OLDER_VERSIONS[0]);
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": {} },
                "serverInfo": server.clone(),
                "instructions": INSTRUCTIONS,
            })
        }
        "ping" if !is_current => json!({}),
        "tools/list" => json!({
            "tools": tools(),
            "ttlMs": 300_000,
            "cacheScope": "public",
        }),
        "tools/call" => {
            let Some(tool) = params["name"].as_str().and_then(Tool::find) else {
                return RpcError::bad_request(INVALID_PARAMS, "Unknown tool").respond(Some(id));
            };
            let scope = tool.scope();
            if !scopes.split_whitespace().any(|s| s == scope.id()) {
                let error = "error=\"insufficient_scope\", ";
                return challenge(StatusCode::FORBIDDEN, &origin, scope, error);
            }
            let arguments = match &params["arguments"] {
                Value::Null => json!({}),
                arguments => arguments.clone(),
            };
            let site = Site {
                state,
                user: Arc::new(user),
                origin,
            };
            let (text, is_error) = match site.call(tool, arguments).await {
                Ok(result) => (format!("{result:#}"), false),
                Err(message) => (message, true),
            };
            json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
        }
        _ => {
            let status = if is_current {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::OK
            };
            return RpcError::new(status, METHOD_NOT_FOUND, "Method not found").respond(Some(id));
        }
    };
    if is_current {
        result["resultType"] = json!("complete");
        result["_meta"] = json!({ SERVER_KEY: server });
    }
    Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })).into_response()
}

// ---- Tools ----

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tool {
    ListContentTypes,
    ListEntries,
    GetEntry,
    CreateEntry,
    UpdateEntry,
    SaveDraft,
    PrepareImageUpload,
    DeleteEntry,
}

impl Tool {
    const ALL: [Tool; 8] = [
        Tool::ListContentTypes,
        Tool::ListEntries,
        Tool::GetEntry,
        Tool::CreateEntry,
        Tool::UpdateEntry,
        Tool::SaveDraft,
        Tool::PrepareImageUpload,
        Tool::DeleteEntry,
    ];

    fn name(self) -> &'static str {
        match self {
            Tool::ListContentTypes => "list_content_types",
            Tool::ListEntries => "list_entries",
            Tool::GetEntry => "get_entry",
            Tool::CreateEntry => "create_entry",
            Tool::UpdateEntry => "update_entry",
            Tool::SaveDraft => "save_draft",
            Tool::PrepareImageUpload => "prepare_image_upload",
            Tool::DeleteEntry => "delete_entry",
        }
    }

    fn find(name: &str) -> Option<Tool> {
        Tool::ALL.into_iter().find(|tool| tool.name() == name)
    }

    fn scope(self) -> Scope {
        match self {
            Tool::DeleteEntry => Scope::PostsDelete,
            Tool::PrepareImageUpload => Scope::MediaWrite,
            _ => Scope::PostsWrite,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Tool::ListContentTypes => "List content types",
            Tool::ListEntries => "List entries",
            Tool::GetEntry => "Read an entry",
            Tool::CreateEntry => "Publish an entry",
            Tool::UpdateEntry => "Edit a published entry",
            Tool::SaveDraft => "Save a draft",
            Tool::PrepareImageUpload => "Upload an image",
            Tool::DeleteEntry => "Delete an entry",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Tool::ListContentTypes => {
                "List the kinds of entries on this site, such as posts and projects, with the \
                 fields of each."
            }
            Tool::ListEntries => {
                "List published entries, newest first, without their full text. Can search in \
                 titles, descriptions and text."
            }
            Tool::GetEntry => "Get a published entry with its full Markdown text and fields.",
            Tool::CreateEntry => "Publish a new entry. It is public on the website immediately.",
            Tool::UpdateEntry => {
                "Change a published entry. The website changes immediately, and the old version \
                 is kept in the history. Only send what should change."
            }
            Tool::SaveDraft => {
                "Save a new entry as a draft that the person can review, edit and publish in the \
                 editor. It is not public. There is one draft for each content type."
            }
            Tool::PrepareImageUpload => {
                "Get an address that accepts one image file, for example with curl. Send the file \
                 as the body of a PUT request. The answer contains the url to use in Markdown or \
                 in an image field. The image is public to anyone who knows that url."
            }
            Tool::DeleteEntry => "Remove an entry from the website.",
        }
    }

    fn properties(self) -> (Value, &'static [&'static str]) {
        let id = json!({ "type": "integer", "description": "ID of the entry" });
        let content = json!({ "type": "string", "description": "The full text in Markdown, without the title" });
        let description = json!({ "type": "string", "description": "One or two sentences for lists and search engines" });
        let category = json!({ "type": "string" });
        let fields = json!({ "type": "object", "description": "Values of the fields that the content type defines, by field name" });
        let content_type = json!({ "type": "string", "description": "ID of the content type. The default is \"post\"" });
        match self {
            Tool::ListContentTypes | Tool::PrepareImageUpload => (json!({}), &[]),
            Tool::ListEntries => (
                json!({
                    "content_type": { "type": "string", "description": "Only entries of this type" },
                    "query": { "type": "string", "description": "Only entries that contain this text" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 30 },
                    "offset": { "type": "integer", "minimum": 0, "default": 0 },
                }),
                &[],
            ),
            Tool::GetEntry | Tool::DeleteEntry => (json!({ "id": id }), &["id"]),
            Tool::CreateEntry => (
                json!({
                    "title": { "type": "string" },
                    "content": content,
                    "description": description,
                    "category": category,
                    "content_type": content_type,
                    "fields": fields,
                }),
                &["title", "content"],
            ),
            Tool::UpdateEntry => (
                json!({
                    "id": id,
                    "title": { "type": "string" },
                    "content": content,
                    "description": description,
                    "category": category,
                    "fields": {
                        "type": "object",
                        "description": "Fields to change. Others stay the same, and null removes a value",
                    },
                    "change_note": { "type": "string", "description": "What changed, for the history" },
                }),
                &["id"],
            ),
            Tool::SaveDraft => (
                json!({
                    "title": { "type": "string" },
                    "content": content,
                    "description": description,
                    "category": category,
                    "content_type": content_type,
                    "fields": fields,
                    "replace": {
                        "type": "boolean",
                        "default": false,
                        "description": "Overwrite the existing draft. Ask the person first, because it may be their own text",
                    },
                }),
                &["title", "content"],
            ),
        }
    }

    fn annotations(self) -> Value {
        let reads = matches!(
            self,
            Tool::ListContentTypes | Tool::ListEntries | Tool::GetEntry
        );
        let destructive = matches!(
            self,
            Tool::UpdateEntry | Tool::SaveDraft | Tool::DeleteEntry
        );
        json!({
            "title": self.title(),
            "readOnlyHint": reads,
            "destructiveHint": destructive,
            "idempotentHint": !matches!(self, Tool::CreateEntry | Tool::PrepareImageUpload),
            "openWorldHint": false,
        })
    }
}

fn tools() -> Vec<Value> {
    Tool::ALL
        .into_iter()
        .map(|tool| {
            let (properties, required) = tool.properties();
            json!({
                "name": tool.name(),
                "title": tool.title(),
                "description": tool.description(),
                "inputSchema": {
                    "type": "object",
                    "properties": properties,
                    "required": required,
                    "additionalProperties": false,
                },
                "annotations": tool.annotations(),
            })
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListArguments {
    content_type: Option<String>,
    query: Option<String>,
    limit: Option<usize>,
    offset: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoArguments {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdArguments {
    id: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewEntryArguments {
    title: String,
    content: String,
    description: Option<String>,
    category: Option<String>,
    content_type: Option<String>,
    #[serde(default)]
    fields: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateArguments {
    id: i64,
    title: Option<String>,
    content: Option<String>,
    description: Option<String>,
    category: Option<String>,
    fields: Option<Map<String, Value>>,
    change_note: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DraftArguments {
    title: String,
    content: String,
    description: Option<String>,
    category: Option<String>,
    content_type: Option<String>,
    #[serde(default)]
    fields: Value,
    #[serde(default)]
    replace: bool,
}

fn parse<T: DeserializeOwned>(arguments: Value) -> Result<T, String> {
    serde_json::from_value(arguments).map_err(|e| format!("Invalid arguments: {e}"))
}

fn failed(error: impl std::fmt::Display) -> String {
    tracing::error!("MCP tool failed: {error}");
    "Something went wrong on the server".to_string()
}

/// Unknown names would be dropped silently when the values are cleaned
fn check_field_names<'a>(
    content_type: &ContentType,
    mut names: impl Iterator<Item = &'a String>,
) -> Result<(), String> {
    match names.find(|name| !content_type.fields.iter().any(|f| f.name == **name)) {
        Some(name) => {
            let known: Vec<&str> = content_type
                .fields
                .iter()
                .map(|f| f.name.as_str())
                .collect();
            Err(format!(
                "The content type {:?} has no field {name:?}. Its fields are: {}",
                content_type.id,
                known.join(", ")
            ))
        }
        None => Ok(()),
    }
}

struct Site<PR: PostRepository, UR: UserRepository, SB: StorageBackend> {
    state: Arc<ExtendedAppState<PR, UR, SB>>,
    user: Arc<CurrentUser>,
    origin: String,
}

impl<PR: PostRepository, UR: UserRepository, SB: StorageBackend> Site<PR, UR, SB> {
    async fn call(&self, tool: Tool, arguments: Value) -> Result<Value, String> {
        match tool {
            Tool::ListContentTypes => {
                let types = self.types().await?;
                Ok(json!({ "content_types": types }))
            }
            Tool::ListEntries => self.list(parse(arguments)?).await,
            Tool::GetEntry => {
                let IdArguments { id } = parse(arguments)?;
                let entry = self.find(id).await?;
                let mut result = self.summary(&entry, &self.types().await?);
                result["content"] = json!(entry.content);
                result["fields"] = entry.fields;
                Ok(result)
            }
            Tool::CreateEntry => self.create(parse(arguments)?).await,
            Tool::UpdateEntry => self.update(parse(arguments)?).await,
            Tool::SaveDraft => self.save_draft(parse(arguments)?).await,
            Tool::PrepareImageUpload => {
                let NoArguments {} = parse(arguments)?;
                self.prepare_image_upload()
            }
            Tool::DeleteEntry => {
                let IdArguments { id } = parse(arguments)?;
                let entry = self.find(id).await?;
                delete_post(
                    Path(id.to_string()),
                    State(self.state.clone()),
                    Extension(self.user.clone()),
                )
                .await
                .map_err(|status| ApiError::from(status).message().to_string())?;
                Ok(json!({ "deleted": id, "title": entry.title }))
            }
        }
    }

    async fn types(&self) -> Result<Vec<ContentType>, String> {
        content::load(&self.state.db).await.map_err(failed)
    }

    async fn content_type(&self, id: Option<String>) -> Result<ContentType, String> {
        let id = id.unwrap_or_else(|| ContentType::post().id);
        let types = self.types().await?;
        let known: Vec<String> = types.iter().map(|t| t.id.clone()).collect();
        types.into_iter().find(|t| t.id == id).ok_or_else(|| {
            format!(
                "There is no content type {id:?}. The types are: {}",
                known.join(", ")
            )
        })
    }

    async fn find(&self, id: i64) -> Result<Post, String> {
        self.state
            .app_state
            .post_repository
            .find_by_id(&id)
            .await
            .map_err(failed)?
            .filter(|p| p.deleted_at.is_none() && p.archived_at.is_none())
            .ok_or_else(|| format!("There is no entry with the ID {id}"))
    }

    fn summary(&self, entry: &Post, types: &[ContentType]) -> Value {
        json!({
            "id": entry.id,
            "title": entry.title,
            "content_type": entry.content_type,
            "description": entry.description,
            "category": entry.category,
            "url": format!("{}{}", self.origin, entry_url(entry, types)),
            "created_at": entry.created_at,
            "updated_at": entry.updated_at,
        })
    }

    async fn list(&self, arguments: ListArguments) -> Result<Value, String> {
        let types = self.types().await?;
        if let Some(id) = &arguments.content_type {
            self.content_type(Some(id.clone())).await?;
        }
        let query = arguments.query.unwrap_or_default().trim().to_lowercase();
        let contains = |text: &str| text.to_lowercase().contains(&query);
        let mut entries = self
            .state
            .app_state
            .post_repository
            .find_all()
            .await
            .map_err(failed)?;
        entries.retain(|e| {
            arguments
                .content_type
                .as_ref()
                .is_none_or(|id| e.content_type == *id)
                && (query.is_empty()
                    || contains(&e.title)
                    || contains(&e.content)
                    || e.description.as_deref().is_some_and(contains))
        });
        entries.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));
        let page: Vec<Value> = entries
            .iter()
            .skip(arguments.offset.unwrap_or(0))
            .take(arguments.limit.unwrap_or(30).clamp(1, 100))
            .map(|e| self.summary(e, &types))
            .collect();
        Ok(json!({ "total": entries.len(), "entries": page }))
    }

    async fn create(&self, arguments: NewEntryArguments) -> Result<Value, String> {
        let content_type = self.content_type(arguments.content_type).await?;
        if let Value::Object(fields) = &arguments.fields {
            check_field_names(&content_type, fields.keys())?;
        }
        if arguments.title.trim().is_empty() {
            return Err("The title is empty".to_string());
        }
        let request = CreatePostRequest {
            title: arguments.title,
            content: arguments.content,
            category: arguments.category.filter(|c| !c.trim().is_empty()),
            author_id: self.user.id,
            description: arguments.description.filter(|d| !d.trim().is_empty()),
            content_type: content_type.id,
            fields: arguments.fields,
        };
        let (_, Json(created)) = create_post(
            State(self.state.clone()),
            Extension(self.user.clone()),
            Json(request),
        )
        .await
        .map_err(|e| e.message().to_string())?;
        // Plugins can change an entry when it is published
        let entry = self.find(created.id).await?;
        Ok(json!({ "published": self.summary(&entry, &self.types().await?) }))
    }

    async fn update(&self, arguments: UpdateArguments) -> Result<Value, String> {
        let entry = self.find(arguments.id).await?;
        if arguments
            .title
            .as_ref()
            .is_some_and(|t| t.trim().is_empty())
        {
            return Err("The title is empty".to_string());
        }
        let fields = match arguments.fields {
            Some(changes) => {
                let content_type = self.content_type(Some(entry.content_type.clone())).await?;
                check_field_names(&content_type, changes.keys())?;
                let mut fields = entry.fields.as_object().cloned().unwrap_or_default();
                fields.extend(changes);
                Some(Value::Object(fields))
            }
            None => None,
        };
        let request = UpdatePostRequest {
            title: arguments.title,
            content: arguments.content,
            category: arguments.category,
            description: arguments.description,
            create_version: true,
            change_note: arguments.change_note,
            fields,
        };
        let _ = update_post(
            Path(entry.id.to_string()),
            State(self.state.clone()),
            Extension(self.user.clone()),
            Json(request),
        )
        .await
        .map_err(|e| e.message().to_string())?;
        let entry = self.find(entry.id).await?;
        Ok(json!({ "updated": self.summary(&entry, &self.types().await?) }))
    }

    fn prepare_image_upload(&self) -> Result<Value, String> {
        let ticket = self
            .state
            .upload_tickets
            .issue(self.user.id)
            .ok_or("Too many uploads were prepared but not used. Try again in ten minutes")?;
        let url = format!("{}/api/upload/once/{ticket}", self.origin);
        Ok(json!({
            "method": "PUT",
            "upload_url": url,
            "example": format!("curl --upload-file image.png {url}"),
            "formats": ["PNG", "JPEG", "GIF", "WebP", "AVIF"],
            "max_bytes": MAX_FILE_SIZE,
            "expires_in_seconds": upload_ticket::LIFETIME.as_secs(),
            "uses": 1,
        }))
    }

    async fn save_draft(&self, arguments: DraftArguments) -> Result<Value, String> {
        let content_type = self.content_type(arguments.content_type).await?;
        if let Value::Object(fields) = &arguments.fields {
            check_field_names(&content_type, fields.keys())?;
        }
        let repository = &self.state.app_state.post_repository;
        let existing = repository
            .get_draft(None, &content_type.id, self.user.id)
            .await
            .map_err(failed)?
            .filter(|d| !(d.title.trim().is_empty() && d.content.trim().is_empty()));
        if let Some(draft) = existing
            && !arguments.replace
        {
            return Err(format!(
                "There is already a draft of this type with the title {:?}. Ask the person \
                 whether to overwrite it, then set replace to true",
                draft.title
            ));
        }
        let fields = match arguments.fields {
            Value::Null => json!({}),
            fields => fields,
        };
        repository
            .save_draft(
                self.user.id,
                SaveDraftRequest {
                    post_id: None,
                    title: arguments.title,
                    content: arguments.content,
                    category: arguments.category.unwrap_or_default(),
                    description: arguments.description,
                    content_type: content_type.id.clone(),
                    fields,
                },
            )
            .await
            .map_err(failed)?;
        Ok(json!({
            "saved": true,
            "review_at": format!("{}/write/new/{}", self.origin, content_type.id),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        pairs
            .iter()
            .map(|(name, value)| {
                (
                    header::HeaderName::from_static(name),
                    HeaderValue::from_str(value).unwrap(),
                )
            })
            .collect()
    }

    fn params(version: &str) -> Value {
        json!({ "name": "get_entry", "_meta": { VERSION_KEY: version, CAPABILITIES_KEY: {} } })
    }

    #[test]
    fn older_clients() {
        let none = json!({});
        let old = headers(&[("mcp-protocol-version", "2025-06-18")]);
        for (headers, method) in [
            (HeaderMap::new(), "initialize"),
            (HeaderMap::new(), "tools/list"),
            (old, "tools/list"),
        ] {
            assert!(matches!(check_protocol(&headers, method, &none), Ok(false)));
        }
    }

    #[test]
    fn current_clients() {
        let check = |pairs: &[(&'static str, &str)], params: &Value| {
            check_protocol(&headers(pairs), "tools/call", params).map_err(|e| e.code)
        };
        let version = ("mcp-protocol-version", VERSION);
        let method = ("mcp-method", "tools/call");
        let good = [version, method, ("mcp-name", "get_entry")];
        assert_eq!(check(&good, &params(VERSION)), Ok(true));
        let encoded = [version, method, ("mcp-name", "=?base64?Z2V0X2VudHJ5?=")];
        assert_eq!(check(&encoded, &params(VERSION)), Ok(true));

        let other_name = [version, method, ("mcp-name", "delete_entry")];
        for wrong in [&other_name[..], &good[..2], &good[1..], &[]] {
            assert_eq!(check(wrong, &params(VERSION)), Err(HEADER_MISMATCH));
        }
        assert_eq!(check(&good, &json!({})), Err(INVALID_PARAMS));
        let future = [("mcp-protocol-version", "2099-01-01"), method];
        assert_eq!(
            check(&future, &params("2099-01-01")),
            Err(UNSUPPORTED_VERSION)
        );
    }

    #[test]
    fn required_properties_exist() {
        for tool in tools() {
            let schema = &tool["inputSchema"];
            for name in schema["required"].as_array().unwrap() {
                let name = name.as_str().unwrap();
                assert!(schema["properties"][name].is_object(), "{name}");
            }
        }
    }
}
