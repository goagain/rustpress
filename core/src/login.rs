//! Sign in with an account on another site, such as Google.
//!
//! A plugin only finds out whose account it is. This module decides which user
//! the account belongs to: the one who connected it before, or a new one if the
//! site allows that. It never matches users by email address, because an address
//! can be wrong or pass to someone else.

use crate::api::error::ApiError;
use crate::auth::middleware::find_active_user;
use crate::dto::plugin::PluginManifest;
use crate::entity::{user_identities, users};
use axum::http::StatusCode;
use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, DbErr, EntityTrait, PaginatorTrait,
    QueryFilter, Set, SqlErr, TransactionTrait,
    sea_query::{Expr, ExprTrait, Func},
};
use serde::{Deserialize, Serialize};
use url::Url;

/// Setting that lets new people in
pub const ALLOW_REGISTRATION_KEY: &str = "allow_registration";

const MAX_SUBJECT_BYTES: usize = 255;
const MAX_EMAIL_BYTES: usize = 254;
const MAX_USERNAME_CHARS: usize = 30;
/// Names that could look official
const RESERVED_NAMES: [&str; 4] = ["root", "admin", "administrator", "rustpress"];

/// Passed to `start_login`
#[derive(Debug, Default)]
pub struct LoginStart {
    pub redirect_uri: String,
    pub state: String,
    pub nonce: String,
    pub code_challenge: String,
    /// Set by the plugin
    pub url: String,
}

/// Passed to `finish_login`
#[derive(Debug, Default)]
pub struct LoginCallback {
    pub code: String,
    pub redirect_uri: String,
    pub nonce: String,
    pub code_verifier: String,
    /// Set by the plugin
    pub account: Account,
}

/// An account on another site
#[derive(Debug, Default, Clone)]
pub struct Account {
    pub subject: String,
    pub email: String,
    pub email_verified: bool,
    pub name: String,
}

/// What the browser has to remember until it comes back. It is in a signed
/// cookie, so that nobody can continue a sign-in that someone else started.
#[derive(Debug, Serialize, Deserialize)]
pub struct PendingLogin {
    pub provider: String,
    pub state: String,
    pub nonce: String,
    pub code_verifier: String,
    pub redirect_uri: String,
    pub return_to: String,
    /// The user who connects an account. Empty to sign in
    pub connect_user: Option<i64>,
    pub exp: i64,
}

/// Result of a sign-in, which the page collects after the browser returned
#[derive(Debug, Serialize, Deserialize)]
pub struct LoginResult {
    pub login_result: LoginOutcome,
    pub exp: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum LoginOutcome {
    SignedIn(i64),
    Connected,
    Failed(String),
}

/// Check that a plugin implements a sign-in completely
pub fn check_manifest(manifest: &PluginManifest) -> Result<(), String> {
    let has = |hook: &str| manifest.plugin.hooks.iter().any(|h| h == hook);
    let label = manifest.login.as_ref().map(|login| login.label.trim());
    match (has("start_login"), has("finish_login"), label) {
        (false, false, None) => Ok(()),
        (true, true, Some(label)) if !label.is_empty() && label.chars().count() <= 40 => Ok(()),
        _ => Err(
            "Plugins to sign in with need the hooks start_login and finish_login, \
             and a login label with at most 40 characters"
                .to_string(),
        ),
    }
}

/// Page on this site to return to after a sign-in. Other addresses are refused.
pub fn return_page(path: &str) -> Option<String> {
    let base = Url::parse("http://localhost").ok()?;
    let url = base.join(path).ok()?;
    let is_app = ["/login", "/write", "/admin"].iter().any(|app| {
        url.path()
            .strip_prefix(app)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    });
    let query = url.query().map(|q| format!("?{q}")).unwrap_or_default();
    (path.starts_with('/') && url.origin() == base.origin() && is_app)
        .then(|| format!("{}{query}", url.path()))
}

fn check_account(account: &Account) -> Result<(), ApiError> {
    if account.subject.is_empty() || account.subject.len() > MAX_SUBJECT_BYTES {
        tracing::error!("A login plugin did not set a valid subject");
        return Err(ApiError::new(
            StatusCode::BAD_GATEWAY,
            "The plugin did not say whose account this is",
        ));
    }
    Ok(())
}

async fn find(
    db: &DatabaseConnection,
    provider: &str,
    account: &Account,
) -> Result<Option<user_identities::Model>, DbErr> {
    let id = (provider.to_string(), account.subject.clone());
    user_identities::Entity::find_by_id(id).one(db).await
}

fn identity(provider: &str, account: &Account, user_id: i64) -> user_identities::ActiveModel {
    user_identities::ActiveModel {
        provider: Set(provider.to_string()),
        subject: Set(account.subject.clone()),
        user_id: Set(user_id),
        email: Set(account.email.chars().take(MAX_EMAIL_BYTES).collect()),
        created_at: Set(Utc::now().into()),
    }
}

/// The user that an account belongs to
pub async fn sign_in(
    db: &DatabaseConnection,
    provider: &str,
    label: &str,
    account: &Account,
    allow_registration: bool,
) -> Result<i64, ApiError> {
    check_account(account)?;
    let identity = find(db, provider, account)
        .await
        .map_err(ApiError::internal)?;
    if let Some(identity) = identity {
        let user = find_active_user(db, identity.user_id)
            .await
            .map_err(ApiError::internal)?;
        return user
            .map(|user| user.id)
            .ok_or_else(|| ApiError::new(StatusCode::FORBIDDEN, "This user is banned"));
    }
    if !allow_registration {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            format!(
                "This {label} account is not connected to a user. \
                 Sign in with your password, then connect it under Account."
            ),
        ));
    }
    register(db, provider, label, account).await
}

async fn register(
    db: &DatabaseConnection,
    provider: &str,
    label: &str,
    account: &Account,
) -> Result<i64, ApiError> {
    let email = account.email.trim();
    if !account.email_verified || !email.contains('@') || email.len() > MAX_EMAIL_BYTES {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            format!("This {label} account has no verified email address"),
        ));
    }
    let taken_error = || {
        ApiError::new(
            StatusCode::CONFLICT,
            format!(
                "There is already a user with this email address. \
                 Sign in with your password, then connect {label} under Account."
            ),
        )
    };
    let same_email = users::Entity::find()
        .filter(Expr::expr(Func::lower(Expr::col(users::Column::Email))).eq(email.to_lowercase()))
        .count(db)
        .await
        .map_err(ApiError::internal)?;
    if same_email > 0 {
        return Err(taken_error());
    }

    let mut username = username(&account.name);
    let same_name = users::Entity::find()
        .filter(users::Column::Username.eq(&username))
        .count(db)
        .await
        .map_err(ApiError::internal)?;
    if same_name > 0 || RESERVED_NAMES.contains(&username.as_str()) {
        let random = uuid::Uuid::new_v4().simple().to_string();
        username = format!("{username}-{}", &random[..8]);
    }

    let transaction = db.begin().await.map_err(ApiError::internal)?;
    let user = users::ActiveModel {
        username: Set(username),
        email: Set(email.to_string()),
        role: Set("User".to_string()),
        salt: Set(String::new()),
        // Not a hash, so no password matches until an administrator sets one
        password_hash: Set("!".to_string()),
        ..Default::default()
    }
    .insert(&transaction)
    .await
    .map_err(|e| match e.sql_err() {
        Some(SqlErr::UniqueConstraintViolation(_)) => taken_error(),
        _ => ApiError::internal(e),
    })?;
    identity(provider, account, user.id)
        .insert(&transaction)
        .await
        .map_err(ApiError::internal)?;
    transaction.commit().await.map_err(ApiError::internal)?;
    tracing::info!("Created the user {} with {provider}", user.username);
    Ok(user.id)
}

/// Make a username from the name of an account
fn username(name: &str) -> String {
    let words: Vec<String> = name
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(String::from)
        .collect();
    let name: String = words.join("-").chars().take(MAX_USERNAME_CHARS).collect();
    match name.trim_end_matches('-') {
        "" => "user".to_string(),
        name => name.to_string(),
    }
}

/// Let a user sign in with an account from now on
pub async fn connect(
    db: &DatabaseConnection,
    provider: &str,
    label: &str,
    account: &Account,
    user_id: i64,
) -> Result<(), ApiError> {
    check_account(account)?;
    let conflict = |message: String| ApiError::new(StatusCode::CONFLICT, message);
    find_active_user(db, user_id)
        .await
        .map_err(ApiError::internal)?
        .ok_or(StatusCode::FORBIDDEN)?;
    let existing = find(db, provider, account)
        .await
        .map_err(ApiError::internal)?;
    if let Some(existing) = existing {
        return if existing.user_id == user_id {
            Ok(())
        } else {
            Err(conflict(format!(
                "This {label} account is already connected to another user"
            )))
        };
    }
    identity(provider, account, user_id)
        .insert(db)
        .await
        .map_err(|e| match e.sql_err() {
            Some(SqlErr::UniqueConstraintViolation(_)) => conflict(format!(
                "You are already connected to another {label} account. Disconnect it first."
            )),
            _ => ApiError::internal(e),
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_returns_to_the_apps_of_this_site() {
        assert_eq!(return_page("/login").unwrap(), "/login");
        assert_eq!(
            return_page("/admin/authorize?client_id=a&state=b").unwrap(),
            "/admin/authorize?client_id=a&state=b"
        );
        assert_eq!(return_page("/write/5#x").unwrap(), "/write/5");
        for bad in [
            "",
            "login",
            "/",
            "/uploads/a.html",
            "/administrator",
            "/admin/../uploads/a.html",
            "//evil.example/login",
            "/\\evil.example/login",
            "/.//evil.example/login",
            "https://evil.example/login",
            "javascript:alert(1)",
        ] {
            assert_eq!(return_page(bad), None, "{bad}");
        }
    }

    #[test]
    fn usernames_from_names() {
        assert_eq!(username("Jane Doe"), "jane-doe");
        assert_eq!(username(" 张 三 "), "张-三");
        assert_eq!(username("<b>O'Neil</b>"), "b-o-neil-b");
        assert_eq!(username("…"), "user");
        assert_eq!(username(&"a".repeat(100)).len(), MAX_USERNAME_CHARS);
    }

    #[test]
    fn login_plugins_must_be_complete() {
        let check = |hooks: &str, login: &str| {
            let manifest = format!(
                "[package]\nid = \"a\"\nname = \"a\"\nversion = \"1.0.0\"\n\
                 [plugin]\napi = \"1.3\"\nhooks = [{hooks}]\n{login}"
            );
            check_manifest(&toml::from_str(&manifest).unwrap()).is_ok()
        };
        let both = "\"start_login\", \"finish_login\"";
        assert!(check("", ""));
        assert!(check(both, "[login]\nlabel = \"Google\""));
        assert!(!check(both, ""));
        assert!(!check(both, "[login]\nlabel = \" \""));
        assert!(!check("\"start_login\"", "[login]\nlabel = \"Google\""));
        assert!(!check("", "[login]\nlabel = \"Google\""));
    }
}
