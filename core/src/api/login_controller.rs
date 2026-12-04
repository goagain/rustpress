//! Sign in with an account on another site. See [`crate::login`].
//!
//! The browser leaves this site with a signed cookie that belongs to the sign-in,
//! and comes back to the callback. The result waits in another cookie, because
//! the page keeps its tokens itself and they must not be part of an address.

use crate::api::admin_api::settings_helper::get_setting;
use crate::api::error::ApiError;
use crate::api::oauth_controller::{configured_origin, is_loopback};
use crate::api::post_controller::ExtendedAppState;
use crate::api::user_controller::login_response;
use crate::auth::JwtUtil;
use crate::auth::api_token::random_secret;
use crate::auth::middleware::{CurrentUser, find_active_user};
use crate::entity::user_identities;
use crate::login::{
    self, ALLOW_REGISTRATION_KEY, LoginCallback, LoginOutcome, LoginResult, LoginStart,
    PendingLogin, return_page,
};
use crate::plugin::host::http::is_allowed;
use crate::plugin::loaded_plugin::LoadedPlugin;
use crate::repository::{PostRepository, UserRepository};
use crate::storage::StorageBackend;
use axum::{
    Json,
    extract::{Extension, Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{AppendHeaders, IntoResponse, Redirect, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use url::Url;

type AppState<PR, UR, SB> = State<Arc<ExtendedAppState<PR, UR, SB>>>;

const PENDING_COOKIE: &str = "rustpress_login";
const RESULT_COOKIE: &str = "rustpress_login_result";
const COOKIE_PATH: &str = "/api/auth/external";
const PENDING_SECONDS: i64 = 600;
const RESULT_SECONDS: i64 = 60;
/// Tells the page that a result is waiting
const RESULT_FRAGMENT: &str = "#login-result";
/// Where users connect accounts
const ACCOUNT_PAGE: &str = "/write/account";
/// Cookies have a limit of 4 KB
const MAX_MESSAGE_CHARS: usize = 300;

/// SameSite must be Lax for a cookie that arrives when the other site sends the
/// browser back, and is Strict otherwise
fn cookie(name: &str, value: &str, seconds: i64, same_site: &str, secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!(
        "{name}={value}; Path={COOKIE_PATH}; Max-Age={seconds}; HttpOnly; SameSite={same_site}{secure}"
    )
}

fn read_cookie<T: DeserializeOwned>(headers: &HeaderMap, name: &str) -> Option<T> {
    let value = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| pair.trim().strip_prefix(name)?.strip_prefix('='))?;
    JwtUtil::verify(value).ok()
}

/// Address of this site for the other site. The Host header comes from the
/// visitor, so it only counts during development.
async fn login_origin(
    db: &Arc<DatabaseConnection>,
    headers: &HeaderMap,
) -> Result<String, ApiError> {
    if let Some(origin) = configured_origin(db).await? {
        return Ok(origin);
    }
    headers
        .get(header::HOST)
        .and_then(|host| Url::parse(&format!("http://{}", host.to_str().ok()?)).ok())
        .filter(is_loopback)
        .map(|url| url.origin().ascii_serialization())
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "An administrator must first enter the Site URL in the settings",
            )
        })
}

async fn find_provider<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    state: &ExtendedAppState<PR, UR, SB>,
    id: &str,
) -> Result<(LoadedPlugin, String), ApiError> {
    let providers = state.plugin_registry.login_providers().await;
    providers
        .into_iter()
        .find(|plugin| plugin.plugin_id == id)
        .and_then(|plugin| plugin.login_label.clone().map(|label| (plugin, label)))
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::NOT_FOUND,
                "This way to sign in is not available",
            )
        })
}

#[derive(Serialize)]
pub struct ProviderResponse {
    id: String,
    label: String,
}

/// GET /api/auth/providers
pub async fn get_providers<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
) -> Json<Vec<ProviderResponse>> {
    let providers = state.plugin_registry.login_providers().await;
    let describe = |plugin: LoadedPlugin| {
        Some(ProviderResponse {
            id: plugin.plugin_id,
            label: plugin.login_label?,
        })
    };
    Json(providers.into_iter().filter_map(describe).collect())
}

/// Returns where to send the browser, and the cookie it needs
async fn begin<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    state: &ExtendedAppState<PR, UR, SB>,
    headers: &HeaderMap,
    provider: &str,
    return_to: &str,
    connect_user: Option<i64>,
) -> Result<(String, String), ApiError> {
    let origin = login_origin(&state.db, headers).await?;
    let (plugin, label) = find_provider(state, provider).await?;

    let code_verifier = random_secret();
    let start = LoginStart {
        redirect_uri: format!("{origin}{COOKIE_PATH}/{provider}/callback"),
        state: random_secret(),
        nonce: random_secret(),
        code_challenge: URL_SAFE_NO_PAD.encode(Sha256::digest(&code_verifier)),
        url: String::new(),
    };
    let start = state
        .plugin_registry
        .start_login(&plugin, start)
        .await
        .map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, e.to_string()))?;
    let url = Url::parse(&start.url)
        .ok()
        .filter(|url| is_allowed(url, &plugin.granted_permissions, &plugin.settings))
        .ok_or_else(|| {
            tracing::error!("{provider} may not send the browser to {:?}", start.url);
            ApiError::new(
                StatusCode::BAD_GATEWAY,
                format!("The plugin for {label} returned an address that it may not use"),
            )
        })?;

    let pending = PendingLogin {
        provider: provider.to_string(),
        state: start.state,
        nonce: start.nonce,
        code_verifier,
        redirect_uri: start.redirect_uri,
        return_to: return_to.to_string(),
        connect_user,
        exp: Utc::now().timestamp() + PENDING_SECONDS,
    };
    let value = JwtUtil::sign(&pending).map_err(ApiError::internal)?;
    let secure = origin.starts_with("https:");
    let cookie = cookie(PENDING_COOKIE, &value, PENDING_SECONDS, "Lax", secure);
    Ok((url.to_string(), cookie))
}

/// Send the browser back to a page, which then collects the result
fn finish(return_to: &str, outcome: LoginOutcome, secure: bool) -> Result<Response, ApiError> {
    let result = LoginResult {
        login_result: outcome,
        exp: Utc::now().timestamp() + RESULT_SECONDS,
    };
    let value = JwtUtil::sign(&result).map_err(ApiError::internal)?;
    let cookies = [
        cookie(RESULT_COOKIE, &value, RESULT_SECONDS, "Strict", secure),
        cookie(PENDING_COOKIE, "", 0, "Lax", secure),
    ];
    Ok((
        AppendHeaders(cookies.map(|cookie| (header::SET_COOKIE, cookie))),
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        Redirect::to(&format!("{return_to}{RESULT_FRAGMENT}")),
    )
        .into_response())
}

fn failed(error: ApiError) -> LoginOutcome {
    LoginOutcome::Failed(error.message().chars().take(MAX_MESSAGE_CHARS).collect())
}

#[derive(Deserialize)]
pub struct StartQuery {
    return_to: String,
}

/// GET /api/auth/external/{provider}/start?return_to=/login
pub async fn start_login<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Path(provider): Path<String>,
    Query(query): Query<StartQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let return_to = return_page(&query.return_to)
        .ok_or_else(|| ApiError::bad_request("The page to return to is not valid"))?;
    match begin(&state, &headers, &provider, &return_to, None).await {
        Ok((url, cookie)) => Ok((
            [
                (header::SET_COOKIE, cookie),
                (header::CACHE_CONTROL, "no-store".to_string()),
            ],
            Redirect::to(&url),
        )
            .into_response()),
        // Show the problem on the page that the person came from
        Err(e) => finish(&return_to, failed(e), false),
    }
}

#[derive(Serialize)]
pub struct ConnectResponse {
    url: String,
}

/// POST /api/auth/external/{provider}/connect
pub async fn connect_account<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Extension(user): Extension<Arc<CurrentUser>>,
    Path(provider): Path<String>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    let (url, cookie) = begin(&state, &headers, &provider, ACCOUNT_PAGE, Some(user.id)).await?;
    Ok(([(header::SET_COOKIE, cookie)], Json(ConnectResponse { url })))
}

#[derive(Deserialize)]
pub struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

/// GET /api/auth/external/{provider}/callback
pub async fn login_callback<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Path(provider): Path<String>,
    Query(query): Query<CallbackQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let pending = read_cookie::<PendingLogin>(&headers, PENDING_COOKIE)
        .filter(|p| p.provider == provider && query.state.as_ref() == Some(&p.state));
    let Some(pending) = pending else {
        let message = "This sign-in has expired or was started in another window. Try again.";
        return finish("/login", LoginOutcome::Failed(message.to_string()), false);
    };
    let return_to = pending.return_to.clone();
    let secure = pending.redirect_uri.starts_with("https:");
    let outcome = complete(&state, pending, query).await.unwrap_or_else(failed);
    finish(&return_to, outcome, secure)
}

async fn complete<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    state: &ExtendedAppState<PR, UR, SB>,
    pending: PendingLogin,
    query: CallbackQuery,
) -> Result<LoginOutcome, ApiError> {
    let provider = &pending.provider;
    let (plugin, label) = find_provider(state, provider).await?;
    let code = match (query.code, query.error.as_deref()) {
        (Some(code), None) => code,
        (_, Some("access_denied")) => {
            return Err(ApiError::bad_request(format!(
                "You canceled the sign-in with {label}"
            )));
        }
        (_, error) => {
            tracing::warn!("{provider} refused a sign-in: {error:?}");
            return Err(ApiError::bad_request(format!(
                "{label} refused the sign-in"
            )));
        }
    };
    let callback = LoginCallback {
        code,
        redirect_uri: pending.redirect_uri,
        nonce: pending.nonce,
        code_verifier: pending.code_verifier,
        ..Default::default()
    };
    let account = state
        .plugin_registry
        .finish_login(&plugin, callback)
        .await
        .map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, e.to_string()))?
        .account;

    if let Some(user_id) = pending.connect_user {
        login::connect(&state.db, provider, &label, &account, user_id).await?;
        return Ok(LoginOutcome::Connected);
    }
    let allow_registration = get_setting(&state.db, ALLOW_REGISTRATION_KEY)
        .await
        .map_err(ApiError::internal)?
        .is_some_and(|value| value == "true");
    let user_id =
        login::sign_in(&state.db, provider, &label, &account, allow_registration).await?;
    Ok(LoginOutcome::SignedIn(user_id))
}

/// POST /api/auth/external/result
///
/// Returns tokens after a sign-in, and nothing after an account was connected
pub async fn take_login_result<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let clear = cookie(RESULT_COOKIE, "", 0, "Strict", false);
    (
        [
            (header::SET_COOKIE, clear),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        read_result(&state.db, &headers).await,
    )
}

async fn read_result(db: &DatabaseConnection, headers: &HeaderMap) -> Result<Response, ApiError> {
    let result: LoginResult = read_cookie(headers, RESULT_COOKIE).ok_or_else(|| {
        ApiError::new(
            StatusCode::UNAUTHORIZED,
            "This sign-in has expired. Try again.",
        )
    })?;
    match result.login_result {
        LoginOutcome::SignedIn(user_id) => {
            let user = find_active_user(db, user_id)
                .await
                .map_err(ApiError::internal)?
                .ok_or(StatusCode::FORBIDDEN)?;
            let tokens = login_response(user).map_err(ApiError::internal)?;
            Ok(Json(tokens).into_response())
        }
        LoginOutcome::Connected => Ok(StatusCode::NO_CONTENT.into_response()),
        LoginOutcome::Failed(message) => Err(ApiError::bad_request(message)),
    }
}

#[derive(Serialize)]
pub struct IdentityResponse {
    provider: String,
    label: String,
    /// False if the plugin was disabled or removed
    available: bool,
    email: Option<String>,
    /// Empty if no account is connected
    connected_at: Option<DateTime<Utc>>,
}

/// GET /api/auth/identities
pub async fn get_identities<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Extension(user): Extension<Arc<CurrentUser>>,
) -> Result<Json<Vec<IdentityResponse>>, ApiError> {
    let mut connected = user_identities::Entity::find()
        .filter(user_identities::Column::UserId.eq(user.id))
        .all(&*state.db)
        .await
        .map_err(ApiError::internal)?;
    let mut identities = Vec::new();
    for plugin in state.plugin_registry.login_providers().await {
        let position = connected
            .iter()
            .position(|c| c.provider == plugin.plugin_id);
        let identity = position.map(|i| connected.swap_remove(i));
        identities.push(IdentityResponse {
            label: plugin.login_label.unwrap_or_default(),
            provider: plugin.plugin_id,
            available: true,
            email: identity.as_ref().map(|i| i.email.clone()),
            connected_at: identity.map(|i| i.created_at.into()),
        });
    }
    identities.extend(connected.into_iter().map(|identity| IdentityResponse {
        label: identity.provider.clone(),
        provider: identity.provider,
        available: false,
        email: Some(identity.email),
        connected_at: Some(identity.created_at.into()),
    }));
    Ok(Json(identities))
}

/// DELETE /api/auth/identities/{provider}
pub async fn delete_identity<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppState<PR, UR, SB>,
    Extension(user): Extension<Arc<CurrentUser>>,
    Path(provider): Path<String>,
) -> Result<StatusCode, ApiError> {
    let result = user_identities::Entity::delete_many()
        .filter(user_identities::Column::UserId.eq(user.id))
        .filter(user_identities::Column::Provider.eq(provider))
        .exec(&*state.db)
        .await
        .map_err(ApiError::internal)?;
    if result.rows_affected == 0 {
        return Err(StatusCode::NOT_FOUND.into());
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookies_are_signed_and_not_interchangeable() {
        let result = LoginResult {
            login_result: LoginOutcome::SignedIn(7),
            exp: Utc::now().timestamp() + 60,
        };
        let value = JwtUtil::sign(&result).unwrap();
        let headers = |cookie: String| {
            let mut headers = HeaderMap::new();
            headers.insert(header::COOKIE, cookie.parse().unwrap());
            headers
        };
        let good = headers(format!("a=b; {RESULT_COOKIE}={value}"));
        let read = read_cookie::<LoginResult>(&good, RESULT_COOKIE).unwrap();
        assert!(matches!(read.login_result, LoginOutcome::SignedIn(7)));
        // The name of the other cookie starts with the same text
        assert!(read_cookie::<LoginResult>(&good, PENDING_COOKIE).is_none());

        let changed = headers(format!("{RESULT_COOKIE}={value}x"));
        assert!(read_cookie::<LoginResult>(&changed, RESULT_COOKIE).is_none());

        // A cookie is not a token for the API, and the other way round
        assert!(JwtUtil::verify_token(&value).is_err());
        let token = JwtUtil::generate_access_token(7, "a".into(), "Root".into()).unwrap();
        assert!(JwtUtil::verify::<LoginResult>(&token).is_err());
        assert!(JwtUtil::verify::<PendingLogin>(&token).is_err());
        assert!(JwtUtil::verify::<PendingLogin>(&value).is_err());
    }
}
