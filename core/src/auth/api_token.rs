//! Tokens that let scripts and other apps use a part of the API.
//!
//! A token acts for one user, but only within its scopes. Routes accept these
//! tokens only if they are wrapped in [`require_scope`]; all others need a login.

use crate::api::error::ApiError;
use crate::auth::middleware::{CurrentUser, bearer_token, login_user, parse_role};
use crate::entity::{api_tokens, users};
use axum::{
    extract::{Request, State},
    http::StatusCode,
    middleware::Next,
    response::Response,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{Duration, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, DatabaseConnection, DbErr, EntityTrait, QueryFilter,
    Set, sea_query::Expr,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::sync::Arc;

const PREFIX: &str = "rp_";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    PostsWrite,
    PostsDelete,
    MediaWrite,
}

impl Scope {
    pub const ALL: [Scope; 3] = [Scope::PostsWrite, Scope::PostsDelete, Scope::MediaWrite];

    pub fn id(self) -> &'static str {
        match self {
            Scope::PostsWrite => "posts:write",
            Scope::PostsDelete => "posts:delete",
            Scope::MediaWrite => "media:write",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Scope::PostsWrite => "Publish posts and other entries, and edit existing ones",
            Scope::PostsDelete => "Delete posts and other entries",
            Scope::MediaWrite => "Upload images",
        }
    }
}

#[derive(Serialize)]
pub struct ScopeInfo {
    pub id: &'static str,
    pub description: &'static str,
}

impl From<Scope> for ScopeInfo {
    fn from(scope: Scope) -> Self {
        Self {
            id: scope.id(),
            description: scope.description(),
        }
    }
}

/// Read a list of scopes separated by spaces
pub fn parse_scopes(text: &str) -> Result<Vec<Scope>, String> {
    let mut scopes = Vec::new();
    for id in text.split_whitespace() {
        let scope = Scope::ALL
            .into_iter()
            .find(|s| s.id() == id)
            .ok_or_else(|| format!("Unknown permission {id:?}"))?;
        if !scopes.contains(&scope) {
            scopes.push(scope);
        }
    }
    if scopes.is_empty() {
        return Err("Choose at least one permission".to_string());
    }
    Ok(scopes)
}

pub fn join_scopes(scopes: &[Scope]) -> String {
    scopes.iter().map(|s| s.id()).collect::<Vec<_>>().join(" ")
}

/// 244 random bits
pub fn random_secret() -> String {
    let parts = [uuid::Uuid::new_v4(), uuid::Uuid::new_v4()];
    URL_SAFE_NO_PAD.encode([*parts[0].as_bytes(), *parts[1].as_bytes()].concat())
}

/// The secrets are random and long, so a fast hash without salt is enough
pub fn hash(secret: &str) -> String {
    format!("{:x}", Sha256::digest(secret))
}

/// Create a token. The returned text cannot be shown again later.
pub async fn issue(
    db: &DatabaseConnection,
    user_id: i64,
    name: &str,
    app_id: Option<String>,
    scopes: &[Scope],
    lifetime: Option<Duration>,
) -> Result<String, DbErr> {
    let now = Utc::now();
    api_tokens::Entity::delete_many()
        .filter(api_tokens::Column::ExpiresAt.lt(now))
        .exec(db)
        .await?;
    let token = format!("{PREFIX}{}", random_secret());
    api_tokens::ActiveModel {
        token_hash: Set(hash(&token)),
        name: Set(name.to_string()),
        user_id: Set(user_id),
        app_id: Set(app_id),
        scopes: Set(join_scopes(scopes)),
        created_at: Set(now.into()),
        expires_at: Set(lifetime.map(|l| (now + l).into())),
        ..Default::default()
    }
    .insert(db)
    .await?;
    Ok(token)
}

/// Find the user of a token. The role is read from the database, so changes to
/// the user apply to existing tokens. Also returns the scopes.
pub async fn authenticate(
    db: &DatabaseConnection,
    token: &str,
) -> Result<Option<(CurrentUser, String)>, DbErr> {
    let now = Utc::now();
    let Some(token) = api_tokens::Entity::find()
        .filter(api_tokens::Column::TokenHash.eq(hash(token)))
        .one(db)
        .await?
        .filter(|t| t.expires_at.is_none_or(|end| end > now))
    else {
        return Ok(None);
    };
    let Some(user) = users::Entity::find_by_id(token.user_id)
        .one(db)
        .await?
        .filter(|u| u.banned_at.is_none() && u.deleted_at.is_none())
    else {
        return Ok(None);
    };

    // One write per minute is enough to show when it was used
    api_tokens::Entity::update_many()
        .col_expr(api_tokens::Column::LastUsedAt, Expr::value(now))
        .filter(api_tokens::Column::Id.eq(token.id))
        .filter(
            Condition::any()
                .add(api_tokens::Column::LastUsedAt.is_null())
                .add(api_tokens::Column::LastUsedAt.lt(now - Duration::minutes(1))),
        )
        .exec(db)
        .await?;

    let user = CurrentUser {
        id: user.id,
        role: parse_role(&user.role),
        username: user.username,
    };
    Ok(Some((user, token.scopes)))
}

/// Middleware for routes that accept a login, or an API token with the scope
pub async fn require_scope(
    State((db, scope)): State<(Arc<DatabaseConnection>, Scope)>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let unauthorized = || {
        ApiError::new(
            StatusCode::UNAUTHORIZED,
            "The token is missing, invalid, expired or revoked",
        )
    };
    let token = bearer_token(request.headers()).ok_or_else(unauthorized)?;
    let user = if token.starts_with(PREFIX) {
        let (user, scopes) = authenticate(&db, &token)
            .await
            .map_err(ApiError::internal)?
            .ok_or_else(unauthorized)?;
        if !scopes.split_whitespace().any(|id| id == scope.id()) {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                format!("The token needs the permission {}", scope.id()),
            ));
        }
        user
    } else {
        login_user(&token).ok_or_else(unauthorized)?
    };
    request.extensions_mut().insert(Arc::new(user));
    Ok(next.run(request).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes() {
        let scopes = parse_scopes(" posts:write media:write  posts:write").unwrap();
        assert_eq!(scopes, [Scope::PostsWrite, Scope::MediaWrite]);
        assert_eq!(join_scopes(&scopes), "posts:write media:write");
        assert!(parse_scopes("posts:write admin").is_err());
        assert!(parse_scopes(" ").is_err());
    }

    #[test]
    fn secrets_are_unique_and_url_safe() {
        let (a, b) = (random_secret(), random_secret());
        assert_ne!(a, b);
        assert_eq!(a.len(), 43);
        assert!(
            a.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
    }
}
