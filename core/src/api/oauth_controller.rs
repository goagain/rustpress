//! Access for scripts and other apps: personal tokens, and OAuth 2.0 with
//! authorization codes and PKCE (RFC 6749 and 7636).
//!
//! Apps have no secret, because programs that run on someone's computer cannot
//! keep one. PKCE and the registered redirect addresses protect the code. Apps
//! that publish a document about themselves do not have to be registered.

use crate::api::admin_api::settings_helper::get_setting;
use crate::api::error::ApiError;
use crate::api::post_controller::ExtendedAppState;
use crate::auth::api_token::{self, Scope, ScopeInfo, hash, join_scopes, parse_scopes};
use crate::auth::client_document::{self, is_document_url};
use crate::auth::middleware::CurrentUser;
use crate::entity::{api_apps, api_codes, api_tokens, users};
use crate::repository::{PostRepository, UserRepository};
use crate::storage::StorageBackend;
use axum::{
    Form, Json,
    extract::{Extension, Path, Query, RawQuery, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Duration, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder, Set,
    sea_query::OnConflict,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Arc;
use url::Url;

type AppState<PR, UR, SB> = State<Arc<ExtendedAppState<PR, UR, SB>>>;

const CODE_MINUTES: i64 = 5;
const APP_TOKEN_DAYS: i64 = 90;
const MAX_TOKEN_DAYS: i64 = 3650;

fn clean_name(name: &str) -> Result<String, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(ApiError::bad_request(
            "Enter a name with at most 80 characters",
        ));
    }
    Ok(name.to_string())
}

pub fn is_loopback(url: &Url) -> bool {
    url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"))
}

/// Codes may only be sent over HTTPS, or to a program on the same computer
fn check_redirect_uri(text: &str) -> Result<Url, String> {
    let url = Url::parse(text).map_err(|_| format!("{text:?} is not an address"))?;
    if url.scheme() != "https" && !is_loopback(&url) {
        return Err(format!(
            "{text:?} must start with https://, or with http://127.0.0.1 for a program on your computer"
        ));
    }
    if url.fragment().is_some() || !url.username().is_empty() || url.password().is_some() {
        return Err(format!("{text:?} must not contain a login or a # part"));
    }
    Ok(url)
}

/// Addresses must be equal. Only the port of programs on the same computer may
/// differ, because they use whichever is free (RFC 8252).
fn redirect_matches(registered: &str, requested: &str) -> bool {
    let (Ok(mut a), Ok(mut b)) = (
        check_redirect_uri(registered),
        check_redirect_uri(requested),
    ) else {
        return false;
    };
    registered == requested
        || (is_loopback(&a)
            && is_loopback(&b)
            && a.set_port(None).is_ok()
            && b.set_port(None).is_ok()
            && a == b)
}

fn pkce_matches(challenge: &str, verifier: &str) -> bool {
    (43..=128).contains(&verifier.len())
        && URL_SAFE_NO_PAD.encode(Sha256::digest(verifier)) == challenge
}

/// Public address of the site from the settings
pub async fn configured_origin(db: &Arc<DatabaseConnection>) -> Result<Option<String>, ApiError> {
    let url = get_setting(db, "site_url")
        .await
        .map_err(ApiError::internal)?
        .and_then(|url| Url::parse(url.trim()).ok())
        .filter(|url| matches!(url.scheme(), "http" | "https"));
    Ok(url.map(|url| url.origin().ascii_serialization()))
}

/// Public address of the site, such as `https://example.com`. Apps compare it
/// with the address that they connected to, so it should be set in the settings.
pub async fn site_origin(
    db: &Arc<DatabaseConnection>,
    headers: &HeaderMap,
) -> Result<String, ApiError> {
    if let Some(origin) = configured_origin(db).await? {
        return Ok(origin);
    }
    let host = headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok())
        .ok_or(StatusCode::BAD_REQUEST)?;
    let local = Url::parse(&format!("http://{host}")).map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok(if is_loopback(&local) {
        local.origin().ascii_serialization()
    } else {
        format!("https://{host}")
    })
}

// ---- Settings page ----

#[derive(Serialize)]
pub struct AppResponse {
    id: String,
    name: String,
    redirect_uris: serde_json::Value,
}

impl From<api_apps::Model> for AppResponse {
    fn from(app: api_apps::Model) -> Self {
        Self {
            id: app.id,
            name: app.name,
            redirect_uris: app.redirect_uris,
        }
    }
}

#[derive(Serialize)]
pub struct TokenInfo {
    id: i64,
    name: String,
    username: String,
    /// Set if the token belongs to a connected app
    app_id: Option<String>,
    scopes: Vec<String>,
    created_at: DateTime<Utc>,
    expires_at: Option<DateTime<Utc>>,
    last_used_at: Option<DateTime<Utc>>,
}

#[derive(Serialize)]
pub struct AccessResponse {
    scopes: Vec<ScopeInfo>,
    apps: Vec<AppResponse>,
    tokens: Vec<TokenInfo>,
}

/// GET /api/admin/access
pub async fn get_access<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
) -> Result<Json<AccessResponse>, ApiError> {
    let db = &*state.db;
    let apps = api_apps::Entity::find()
        .order_by_asc(api_apps::Column::Name)
        .all(db)
        .await
        .map_err(ApiError::internal)?;
    let tokens = api_tokens::Entity::find()
        .order_by_desc(api_tokens::Column::Id)
        .all(db)
        .await
        .map_err(ApiError::internal)?;
    let names: HashMap<i64, String> = users::Entity::find()
        .filter(users::Column::Id.is_in(tokens.iter().map(|t| t.user_id)))
        .all(db)
        .await
        .map_err(ApiError::internal)?
        .into_iter()
        .map(|u| (u.id, u.username))
        .collect();
    Ok(Json(AccessResponse {
        scopes: Scope::ALL.map(ScopeInfo::from).into(),
        apps: apps.into_iter().map(AppResponse::from).collect(),
        tokens: tokens
            .into_iter()
            .map(|t| TokenInfo {
                id: t.id,
                name: t.name,
                username: names.get(&t.user_id).cloned().unwrap_or_default(),
                app_id: t.app_id,
                scopes: t.scopes.split_whitespace().map(String::from).collect(),
                created_at: t.created_at.into(),
                expires_at: t.expires_at.map(Into::into),
                last_used_at: t.last_used_at.map(Into::into),
            })
            .collect(),
    }))
}

#[derive(Deserialize)]
pub struct CreateTokenRequest {
    name: String,
    scopes: Vec<String>,
    /// The token does not expire if this is empty
    expires_in_days: Option<i64>,
}

/// POST /api/admin/access/tokens
pub async fn create_token<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Extension(user): Extension<Arc<CurrentUser>>,
    Json(request): Json<CreateTokenRequest>,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let name = clean_name(&request.name)?;
    let scopes = parse_scopes(&request.scopes.join(" ")).map_err(ApiError::bad_request)?;
    if let Some(days) = request.expires_in_days
        && !(1..=MAX_TOKEN_DAYS).contains(&days)
    {
        return Err(ApiError::bad_request(format!(
            "A token can be valid for 1 to {MAX_TOKEN_DAYS} days"
        )));
    }
    let lifetime = request.expires_in_days.map(Duration::days);
    let token = api_token::issue(&state.db, user.id, &name, None, &scopes, lifetime)
        .await
        .map_err(ApiError::internal)?;
    tracing::info!("{} created the API token {name:?}", user.username);
    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({ "token": token })),
    ))
}

fn deleted(rows: u64) -> Result<StatusCode, ApiError> {
    match rows {
        0 => Err(StatusCode::NOT_FOUND.into()),
        _ => Ok(StatusCode::NO_CONTENT),
    }
}

/// DELETE /api/admin/access/tokens/:id
pub async fn delete_token<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let result = api_tokens::Entity::delete_by_id(id)
        .exec(&*state.db)
        .await
        .map_err(ApiError::internal)?;
    deleted(result.rows_affected)
}

#[derive(Deserialize)]
pub struct CreateAppRequest {
    name: String,
    redirect_uris: Vec<String>,
}

/// POST /api/admin/access/apps
pub async fn create_app<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Json(request): Json<CreateAppRequest>,
) -> Result<(StatusCode, Json<AppResponse>), ApiError> {
    let name = clean_name(&request.name)?;
    let uris: Vec<&str> = request
        .redirect_uris
        .iter()
        .map(|uri| uri.trim())
        .filter(|uri| !uri.is_empty())
        .collect();
    if uris.is_empty() || uris.len() > 10 {
        return Err(ApiError::bad_request("Enter 1 to 10 redirect addresses"));
    }
    for uri in &uris {
        check_redirect_uri(uri).map_err(ApiError::bad_request)?;
    }
    let app = api_apps::ActiveModel {
        id: Set(uuid::Uuid::new_v4().simple().to_string()),
        name: Set(name),
        redirect_uris: Set(serde_json::json!(uris)),
        created_at: Set(Utc::now().into()),
    }
    .insert(&*state.db)
    .await
    .map_err(ApiError::internal)?;
    Ok((StatusCode::CREATED, Json(app.into())))
}

/// DELETE /api/admin/access/apps/:id also revokes the tokens of the app
pub async fn delete_app<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let result = api_apps::Entity::delete_by_id(id)
        .exec(&*state.db)
        .await
        .map_err(ApiError::internal)?;
    deleted(result.rows_affected)
}

// ---- Authorization ----

/// GET /oauth/authorize is where apps send the browser. The admin panel asks
/// for the login and the approval.
pub async fn authorize_page(RawQuery(query): RawQuery) -> Redirect {
    Redirect::to(&format!("/admin/authorize?{}", query.unwrap_or_default()))
}

#[derive(Deserialize)]
pub struct AuthorizationRequest {
    #[serde(default)]
    response_type: String,
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    redirect_uri: String,
    #[serde(default)]
    scope: String,
    state: Option<String>,
    #[serde(default)]
    code_challenge: String,
    #[serde(default)]
    code_challenge_method: String,
    /// The address that the app wants to use the token for (RFC 8707)
    resource: Option<String>,
}

/// Registered apps are in the database. Others are described by their document.
async fn find_app(db: &DatabaseConnection, client_id: &str) -> Result<api_apps::Model, ApiError> {
    if is_document_url(client_id) {
        let document = client_document::fetch(client_id)
            .await
            .map_err(ApiError::bad_request)?;
        return Ok(api_apps::Model {
            id: client_id.to_string(),
            name: clean_name(&document.client_name)?,
            redirect_uris: serde_json::json!(document.redirect_uris),
            created_at: Utc::now().into(),
        });
    }
    api_apps::Entity::find_by_id(client_id)
        .one(db)
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| ApiError::bad_request("This app is not registered on this site"))
}

impl AuthorizationRequest {
    /// Problems are shown to the user and not sent to the redirect address,
    /// which may belong to someone else.
    async fn check(
        &self,
        db: &DatabaseConnection,
        origin: &str,
    ) -> Result<(api_apps::Model, Url, Vec<Scope>), ApiError> {
        let app = find_app(db, &self.client_id).await?;
        let registered: Vec<String> =
            serde_json::from_value(app.redirect_uris.clone()).map_err(ApiError::internal)?;
        if !registered
            .iter()
            .any(|uri| redirect_matches(uri, &self.redirect_uri))
        {
            return Err(ApiError::bad_request(
                "The app wants to continue at an address that is not registered for it",
            ));
        }
        let redirect = check_redirect_uri(&self.redirect_uri).map_err(ApiError::bad_request)?;
        if self.response_type != "code" {
            return Err(ApiError::bad_request("response_type must be code"));
        }
        if self.code_challenge_method != "S256" || self.code_challenge.len() != 43 {
            return Err(ApiError::bad_request(
                "The app must use PKCE with code_challenge_method=S256",
            ));
        }
        // Tokens only work on this site, so an app must not expect anything else
        if let Some(resource) = &self.resource
            && !Url::parse(resource).is_ok_and(|r| r.origin().ascii_serialization() == origin)
        {
            return Err(ApiError::bad_request(format!(
                "The app asked for access to {resource:?}, but this site is {origin}"
            )));
        }
        let scopes = parse_scopes(&self.scope).map_err(ApiError::bad_request)?;
        Ok((app, redirect, scopes))
    }
}

#[derive(Serialize)]
pub struct AuthorizationInfo {
    app: String,
    /// The site that published the document about the app. Empty for registered apps
    publisher: Option<String>,
    /// The app runs on the user's computer
    local: bool,
    /// Where the browser continues afterwards
    destination: String,
    scopes: Vec<ScopeInfo>,
    username: String,
    valid_days: i64,
}

/// GET /api/admin/access/authorization describes what the app asks for
pub async fn get_authorization<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Extension(user): Extension<Arc<CurrentUser>>,
    headers: HeaderMap,
    Query(request): Query<AuthorizationRequest>,
) -> Result<Json<AuthorizationInfo>, ApiError> {
    let origin = site_origin(&state.db, &headers).await?;
    let (app, redirect, scopes) = request.check(&state.db, &origin).await?;
    Ok(Json(AuthorizationInfo {
        publisher: client_document::publisher(&app.id),
        local: is_loopback(&redirect),
        app: app.name,
        destination: redirect.origin().ascii_serialization(),
        scopes: scopes.into_iter().map(ScopeInfo::from).collect(),
        username: user.username.clone(),
        valid_days: APP_TOKEN_DAYS,
    }))
}

#[derive(Deserialize)]
pub struct AuthorizationDecision {
    approve: bool,
    #[serde(flatten)]
    request: AuthorizationRequest,
}

/// POST /api/admin/access/authorization returns where the browser continues
pub async fn decide_authorization<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Extension(user): Extension<Arc<CurrentUser>>,
    headers: HeaderMap,
    Json(decision): Json<AuthorizationDecision>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let request = decision.request;
    let origin = site_origin(&state.db, &headers).await?;
    let (app, mut redirect, scopes) = request.check(&state.db, &origin).await?;
    if decision.approve {
        if is_document_url(&app.id) {
            let columns = [api_apps::Column::Name, api_apps::Column::RedirectUris];
            api_apps::Entity::insert(api_apps::ActiveModel::from(app.clone()))
                .on_conflict(
                    OnConflict::column(api_apps::Column::Id)
                        .update_columns(columns)
                        .to_owned(),
                )
                .exec_without_returning(&*state.db)
                .await
                .map_err(ApiError::internal)?;
        }
        let now = Utc::now();
        api_codes::Entity::delete_many()
            .filter(api_codes::Column::ExpiresAt.lt(now))
            .exec(&*state.db)
            .await
            .map_err(ApiError::internal)?;
        let code = api_token::random_secret();
        tracing::info!("{} connected the app {:?}", user.username, app.name);
        api_codes::ActiveModel {
            code_hash: Set(hash(&code)),
            app_id: Set(app.id),
            user_id: Set(user.id),
            redirect_uri: Set(request.redirect_uri),
            scopes: Set(join_scopes(&scopes)),
            code_challenge: Set(request.code_challenge),
            expires_at: Set((now + Duration::minutes(CODE_MINUTES)).into()),
        }
        .insert(&*state.db)
        .await
        .map_err(ApiError::internal)?;
        redirect.query_pairs_mut().append_pair("code", &code);
    } else {
        redirect
            .query_pairs_mut()
            .append_pair("error", "access_denied");
    }
    if let Some(state) = &request.state {
        redirect.query_pairs_mut().append_pair("state", state);
    }
    // Lets the app notice answers from another server (RFC 9207)
    redirect.query_pairs_mut().append_pair("iss", &origin);
    Ok(Json(
        serde_json::json!({ "redirect_to": redirect.as_str() }),
    ))
}

// ---- Endpoints for apps ----

/// GET /.well-known/oauth-authorization-server describes the OAuth endpoints (RFC 8414)
pub async fn authorization_server_metadata<
    PR: PostRepository,
    UR: UserRepository,
    SB: StorageBackend,
>(
    State(state): AppState<PR, UR, SB>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    let origin = site_origin(&state.db, &headers).await?;
    Ok(Json(serde_json::json!({
        "issuer": origin,
        "authorization_endpoint": format!("{origin}/oauth/authorize"),
        "token_endpoint": format!("{origin}/oauth/token"),
        "revocation_endpoint": format!("{origin}/oauth/revoke"),
        "scopes_supported": Scope::ALL.map(Scope::id),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "revocation_endpoint_auth_methods_supported": ["none"],
        "client_id_metadata_document_supported": true,
        "authorization_response_iss_parameter_supported": true,
    })))
}

/// GET /.well-known/oauth-protected-resource tells MCP clients where to get a token (RFC 9728)
pub async fn protected_resource_metadata<
    PR: PostRepository,
    UR: UserRepository,
    SB: StorageBackend,
>(
    State(state): AppState<PR, UR, SB>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    let origin = site_origin(&state.db, &headers).await?;
    Ok(Json(serde_json::json!({
        "resource": format!("{origin}/mcp"),
        "authorization_servers": [origin],
        "scopes_supported": Scope::ALL.map(Scope::id),
        "bearer_methods_supported": ["header"],
    })))
}

#[derive(Deserialize)]
pub struct TokenRequest {
    #[serde(default)]
    grant_type: String,
    #[serde(default)]
    code: String,
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    redirect_uri: String,
    #[serde(default)]
    code_verifier: String,
}

/// The error format that OAuth libraries expect
fn oauth_error(status: StatusCode, error: &str, description: &str) -> Response {
    let body = serde_json::json!({ "error": error, "error_description": description });
    (status, [(header::CACHE_CONTROL, "no-store")], Json(body)).into_response()
}

/// POST /oauth/token exchanges a code for a token
pub async fn exchange_code<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Form(request): Form<TokenRequest>,
) -> Response {
    if request.grant_type != "authorization_code" {
        return oauth_error(
            StatusCode::BAD_REQUEST,
            "unsupported_grant_type",
            "grant_type must be authorization_code",
        );
    }
    match redeem(&state.db, &request).await {
        Ok(Some(token)) => ([(header::CACHE_CONTROL, "no-store")], Json(token)).into_response(),
        Ok(None) => oauth_error(
            StatusCode::BAD_REQUEST,
            "invalid_grant",
            "The code is invalid, expired or already used, or does not belong to this request",
        ),
        Err(e) => {
            tracing::error!("Failed to issue a token: {e}");
            oauth_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "server_error",
                "Something went wrong",
            )
        }
    }
}

async fn redeem(
    db: &DatabaseConnection,
    request: &TokenRequest,
) -> anyhow::Result<Option<serde_json::Value>> {
    let Some(code) = api_codes::Entity::find_by_id(hash(&request.code))
        .one(db)
        .await?
    else {
        return Ok(None);
    };
    // Only the request that deletes the code may use it. A failed attempt uses it up.
    let result = api_codes::Entity::delete_by_id(&code.code_hash)
        .exec(db)
        .await?;
    if result.rows_affected != 1
        || code.expires_at < Utc::now()
        || code.app_id != request.client_id
        || code.redirect_uri != request.redirect_uri
        || !pkce_matches(&code.code_challenge, &request.code_verifier)
    {
        return Ok(None);
    }
    let Some(app) = api_apps::Entity::find_by_id(&code.app_id).one(db).await? else {
        return Ok(None);
    };
    let scopes = parse_scopes(&code.scopes).map_err(anyhow::Error::msg)?;
    let lifetime = Duration::days(APP_TOKEN_DAYS);
    let token = api_token::issue(
        db,
        code.user_id,
        &app.name,
        Some(app.id),
        &scopes,
        Some(lifetime),
    )
    .await?;
    Ok(Some(serde_json::json!({
        "access_token": token,
        "token_type": "Bearer",
        "expires_in": lifetime.num_seconds(),
        "scope": code.scopes,
    })))
}

#[derive(Deserialize)]
pub struct RevokeRequest {
    token: String,
}

/// POST /oauth/revoke lets an app delete its token (RFC 7009). The answer is the
/// same for unknown tokens.
pub async fn revoke_token<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Form(request): Form<RevokeRequest>,
) -> Result<StatusCode, ApiError> {
    api_tokens::Entity::delete_many()
        .filter(api_tokens::Column::TokenHash.eq(hash(&request.token)))
        .exec(&*state.db)
        .await
        .map_err(ApiError::internal)?;
    Ok(StatusCode::OK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_addresses() {
        for good in [
            "https://app.example/callback",
            "http://127.0.0.1/cb",
            "http://localhost:5000/",
        ] {
            assert!(check_redirect_uri(good).is_ok(), "{good}");
        }
        for bad in [
            "http://app.example/callback",
            "http://127.0.0.1.evil.example/",
            "javascript:alert(1)",
            "data:text/html,x",
            "https://user@app.example/",
            "https://app.example/#x",
            "/callback",
        ] {
            assert!(check_redirect_uri(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn redirect_matching() {
        let matches = redirect_matches;
        assert!(matches("https://a.example/cb", "https://a.example/cb"));
        assert!(matches("http://127.0.0.1/cb", "http://127.0.0.1:53124/cb"));
        for other in [
            "https://a.example/cb/x",
            "https://a.example/cb?x=1",
            "https://a.example:8443/cb",
            "https://evil.example/cb",
        ] {
            assert!(!matches("https://a.example/cb", other), "{other}");
        }
        for other in [
            "http://127.0.0.1:53124/other",
            "http://localhost/cb",
            "https://evil.example/cb",
        ] {
            assert!(!matches("http://127.0.0.1/cb", other), "{other}");
        }
    }

    #[test]
    fn pkce() {
        // Example from RFC 7636, appendix B
        let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert!(pkce_matches(challenge, verifier));
        assert!(!pkce_matches(challenge, &verifier.replace('d', "e")));
        assert!(!pkce_matches(challenge, ""));
    }
}
