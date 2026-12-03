use crate::api::error::ApiError;
use crate::auth::jwt::JwtUtil;
use crate::dto::UserRole;
use crate::entity::users;
use axum::{
    extract::{Request, State},
    http::{HeaderMap, StatusCode},
    middleware::Next,
    response::Response,
};
use sea_orm::{ColumnTrait, DatabaseConnection, DbErr, EntityTrait, QueryFilter};
use std::sync::Arc;

/// Current user context stored in request extensions
#[derive(Debug, Clone)]
pub struct CurrentUser {
    pub id: i64,
    pub username: String,
    pub role: UserRole,
}

pub fn parse_role(role: &str) -> UserRole {
    match role {
        "Root" => UserRole::Root,
        "Admin" => UserRole::Admin,
        _ => UserRole::User,
    }
}

/// Load a user who may use the site. The database is asked on every request, so
/// that bans and role changes apply immediately.
pub async fn find_active_user(
    db: &DatabaseConnection,
    id: i64,
) -> Result<Option<CurrentUser>, DbErr> {
    let user = users::Entity::find_by_id(id)
        .filter(users::Column::BannedAt.is_null())
        .filter(users::Column::DeletedAt.is_null())
        .one(db)
        .await?;
    Ok(user.map(|user| CurrentUser {
        id: user.id,
        role: parse_role(&user.role),
        username: user.username,
    }))
}

/// The user of a login token
pub async fn login_user(
    db: &DatabaseConnection,
    token: &str,
) -> Result<Option<CurrentUser>, DbErr> {
    match JwtUtil::verify_token(token) {
        Ok(claims) if claims.token_type == "access" => find_active_user(db, claims.sub).await,
        _ => Ok(None),
    }
}

/// Middleware for routes that need a login
pub async fn auth_middleware(
    State(db): State<Arc<DatabaseConnection>>,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let token = bearer_token(request.headers()).ok_or(StatusCode::UNAUTHORIZED)?;
    let user = login_user(&db, &token)
        .await
        .map_err(ApiError::internal)?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    request.extensions_mut().insert(Arc::new(user));
    Ok(next.run(request).await)
}

/// Extract the token from the Authorization header
pub fn bearer_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(|s| s.to_string())
}

/// Helper function to extract current user from Extension
/// Returns None if user is not authenticated
pub fn get_current_user(request: &Request) -> Option<Arc<CurrentUser>> {
    // In Axum 0.7+, extensions store values directly
    request
        .extensions()
        .get::<Arc<CurrentUser>>()
        .cloned()
}

/// Helper function to require authentication
/// Returns error if user is not authenticated
pub fn require_auth(request: &Request) -> Result<Arc<CurrentUser>, StatusCode> {
    get_current_user(request).ok_or(StatusCode::UNAUTHORIZED)
}

/// Check if user is admin or root
impl CurrentUser {
    pub fn is_admin(&self) -> bool {
        matches!(self.role, UserRole::Admin | UserRole::Root)
    }

    pub fn is_root(&self) -> bool {
        matches!(self.role, UserRole::Root)
    }

    /// Administrators manage all users except Root
    pub fn can_manage(&self, role: &UserRole) -> bool {
        self.is_root() || (self.is_admin() && *role != UserRole::Root)
    }

    pub fn is_author_or_admin(&self, author_id: i64) -> bool {
        self.id == author_id || self.is_admin()
    }
}

/// Admin middleware
/// Checks if the user is authenticated and has admin or root role
/// This middleware must be used after auth_middleware
pub async fn admin_middleware(
    request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    // Get current user from request extensions (set by auth_middleware)
    let current_user = require_auth(&request)?;

    // Check if user is admin or root
    if !current_user.is_admin() {
        return Err(StatusCode::FORBIDDEN);
    }

    Ok(next.run(request).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use UserRole::{Admin, Root, User};

    #[test]
    fn who_manages_whom() {
        let can = |role: UserRole, other: UserRole| {
            let user = CurrentUser {
                id: 1,
                username: String::new(),
                role,
            };
            user.can_manage(&other)
        };
        assert!(can(Root, Root) && can(Root, Admin) && can(Root, User));
        assert!(!can(Admin, Root) && can(Admin, Admin) && can(Admin, User));
        assert!(!can(User, Root) && !can(User, Admin) && !can(User, User));
    }
}
