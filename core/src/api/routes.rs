use crate::api::admin_api;
use crate::api::content_type_controller::get_content_types;
use crate::api::login_controller::{
    connect_account, delete_identity, get_identities, get_providers, login_callback, start_login,
    take_login_result,
};
use crate::api::mcp_controller::mcp;
use crate::api::oauth_controller::{
    authorization_server_metadata, authorize_page, exchange_code, protected_resource_metadata,
    revoke_token,
};
use crate::api::page_controller::*;
use crate::api::post_controller::{ApiDoc, *};
use crate::api::upload_controller::*;
use crate::api::user_controller::*;
use crate::auth::api_token::{Scope, require_scope};
use crate::auth::middleware::{admin_middleware, auth_middleware};
use crate::media::MAX_FILE_BYTES;
use crate::repository::{PostRepository, UserRepository};
use crate::storage::StorageBackend;
#[allow(unused_imports)] // post, put, delete, patch are used via method chaining
use axum::{
    Router,
    extract::DefaultBodyLimit,
    middleware,
    routing::{delete, get, patch, post, put},
};
use std::sync::Arc;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::services::ServeDir;
use tower_http::trace::TraceLayer;
use utoipa::OpenApi;
use utoipa_swagger_ui::SwaggerUi;

/// Create and configure all routes
/// RESTful API route design
pub fn create_router<
    PR: PostRepository + 'static,
    UR: UserRepository + 'static,
    SB: StorageBackend + 'static,
>(
    app_state: Arc<AppState<PR, UR>>,
    storage: Arc<SB>,
    db: sea_orm::DatabaseConnection,
    plugin_registry: Arc<crate::plugin::registry::PluginRegistry>,
) -> Router {
    // Create extended state that includes storage, database, and plugin system
    let state = Arc::new(ExtendedAppState::new(
        app_state,
        storage,
        db,
        plugin_registry,
    ));

    // Public routes (no authentication required)
    let public_routes = Router::new()
        // Health check
        .route("/api/health", get(health_check))
        // Auth API (not RESTful, but follows common practices)
        // POST /api/auth/login   - User login
        // POST /api/auth/refresh - Refresh access token
        .route("/api/auth/login", post(login::<PR, UR, SB>))
        .route("/api/auth/refresh", post(refresh_token::<PR, UR, SB>))
        // Sign in with an account on another site
        // GET  /api/auth/providers                   - Sites to sign in with
        // GET  /api/auth/external/:provider/start    - Go to the other site
        // GET  /api/auth/external/:provider/callback - Come back from it
        // POST /api/auth/external/result             - Collect the tokens
        .route("/api/auth/providers", get(get_providers::<PR, UR, SB>))
        .route(
            "/api/auth/external/{provider}/start",
            get(start_login::<PR, UR, SB>),
        )
        .route(
            "/api/auth/external/{provider}/callback",
            get(login_callback::<PR, UR, SB>),
        )
        .route(
            "/api/auth/external/result",
            post(take_login_result::<PR, UR, SB>),
        )
        // Public posts endpoints
        .route("/api/posts", get(get_posts::<PR, UR, SB>))
        .route("/api/posts/{id}", get(get_post::<PR, UR, SB>))
        // OAuth for other apps
        // GET  /oauth/authorize - Ask the user for access
        // POST /oauth/token     - Exchange the code for a token
        // POST /oauth/revoke    - Delete a token
        .route("/oauth/authorize", get(authorize_page))
        .route("/oauth/token", post(exchange_code::<PR, UR, SB>))
        .route("/oauth/revoke", post(revoke_token::<PR, UR, SB>))
        .route(
            "/.well-known/oauth-authorization-server",
            get(authorization_server_metadata::<PR, UR, SB>),
        )
        .route(
            "/.well-known/oauth-protected-resource",
            get(protected_resource_metadata::<PR, UR, SB>),
        )
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(protected_resource_metadata::<PR, UR, SB>),
        )
        // PUT /api/upload/once/:ticket - Upload to an address from the MCP server
        .route(
            "/api/upload/once/{ticket}",
            put(upload_with_ticket::<PR, UR, SB>),
        )
        // MCP server for AI assistants, which checks the token itself
        .route("/mcp", post(mcp::<PR, UR, SB>));

    // Routes that also accept API tokens with the given scope
    let scope =
        |scope: Scope| middleware::from_fn_with_state((state.db.clone(), scope), require_scope);
    let api_routes = Router::new()
        // POST /api/posts         - Create new post
        // PUT  /api/posts/:id     - Update post
        // GET  /api/content-types - Types and their fields
        .route("/api/posts", post(create_post::<PR, UR, SB>))
        .route("/api/posts/{id}", put(update_post::<PR, UR, SB>))
        .route("/api/content-types", get(get_content_types::<PR, UR, SB>))
        .route_layer(scope(Scope::PostsWrite))
        .merge(
            // DELETE /api/posts/:id - Delete post
            Router::new()
                .route("/api/posts/{id}", delete(delete_post::<PR, UR, SB>))
                .route_layer(scope(Scope::PostsDelete)),
        )
        .merge(
            // POST /api/upload/image        - Upload image
            // POST /api/upload/file         - Upload image or other file
            // POST /api/upload/direct       - Prepare an upload to the external storage
            // POST /api/upload/direct/:name - Publish it when it is complete
            Router::new()
                .route("/api/upload/image", post(upload_image::<PR, UR, SB>))
                .route("/api/upload/file", post(upload_file::<PR, UR, SB>))
                .route(
                    "/api/upload/direct",
                    post(start_direct_upload::<PR, UR, SB>),
                )
                .route(
                    "/api/upload/direct/{name}",
                    post(finish_direct_upload::<PR, UR, SB>),
                )
                // The form around the file also needs some space
                .layer(DefaultBodyLimit::max(MAX_FILE_BYTES + 64 * 1024))
                .route_layer(scope(Scope::MediaWrite)),
        );

    // Protected routes (login required)
    let protected_routes = Router::new()
        // Post version management
        .route(
            "/api/posts/{id}/versions",
            get(get_post_versions::<PR, UR, SB>),
        )
        .route(
            "/api/posts/{post_id}/versions/{version_id}",
            get(get_post_version::<PR, UR, SB>),
        )
        .route(
            "/api/posts/{post_id}/versions/{version_id}/restore",
            post(restore_post_from_version::<PR, UR, SB>),
        )
        // Draft management
        .route(
            "/api/drafts",
            post(save_draft::<PR, UR, SB>)
                .get(get_draft::<PR, UR, SB>)
                .delete(delete_draft::<PR, UR, SB>),
        )
        .route("/api/drafts/all", get(get_all_drafts::<PR, UR, SB>))
        // Accounts on other sites that the user signs in with
        // POST   /api/auth/external/:provider/connect - Add one
        // GET    /api/auth/identities                 - List them
        // DELETE /api/auth/identities/:provider       - Remove one
        .route(
            "/api/auth/external/{provider}/connect",
            post(connect_account::<PR, UR, SB>),
        )
        .route("/api/auth/identities", get(get_identities::<PR, UR, SB>))
        .route(
            "/api/auth/identities/{provider}",
            delete(delete_identity::<PR, UR, SB>),
        )
        // Users RESTful API
        // GET    /api/users      - Get all users
        // POST   /api/users      - Create new user
        // GET    /api/users/:id  - Get single user
        // PUT    /api/users/:id  - Full update user
        // DELETE /api/users/:id  - Delete user
        .route(
            "/api/users",
            get(get_users::<PR, UR, SB>).post(create_user::<PR, UR, SB>),
        )
        .route(
            "/api/users/{id}",
            get(get_user::<PR, UR, SB>)
                .put(update_user::<PR, UR, SB>)
                .delete(delete_user::<PR, UR, SB>),
        )
        .layer(middleware::from_fn_with_state(
            state.db.clone(),
            auth_middleware,
        ));

    // Admin API router (all routes under /api/admin/*)
    // Create admin router with nested routes and middleware
    let admin_router = admin_api::create_admin_router::<PR, UR, SB>(state.db.clone());

    // Metrics endpoint with Basic Auth (for Prometheus scraping)
    let metrics_router = Router::new().route(
        "/metrics",
        axum::routing::get(crate::api::admin_api::get_metrics),
    );

    // Apply Basic Auth to metrics router if configured
    let metrics_router =
        if let Some(basic_auth_config) = crate::auth::basic_auth::BasicAuthConfig::from_env() {
            metrics_router.layer(axum::middleware::from_fn(move |req, next| {
                crate::auth::basic_auth::basic_auth_middleware(
                    std::sync::Arc::new(basic_auth_config.clone()),
                    req,
                    next,
                )
            }))
        } else {
            // If no Basic Auth config, fall back to JWT auth
            metrics_router
                .layer(middleware::from_fn(admin_middleware))
                .layer(middleware::from_fn_with_state(
                    state.db.clone(),
                    auth_middleware,
                ))
        };

    Router::new()
        .merge(public_routes)
        .merge(api_routes)
        .merge(protected_routes)
        // Nest admin router under /api/admin
        .nest("/api/admin", admin_router)
        // Nest metrics router under /api/admin (with Basic Auth or JWT fallback)
        .nest("/api/admin", metrics_router)
        // Admin frontend routes (must be before main frontend and fallback)
        .nest_service("/admin/assets", ServeDir::new("admin-frontend/dist/assets"))
        .route("/admin", get(serve_admin_spa))
        .route("/admin/", get(serve_admin_spa))
        .route("/admin/{*path}", get(serve_admin_spa))
        // Serve uploaded files
        // GET /uploads/* - Serve uploaded files
        .nest_service(
            "/uploads",
            tower::ServiceBuilder::new()
                .layer(middleware::from_fn(upload_security_headers))
                .layer(middleware::from_fn_with_state(
                    state.db.clone(),
                    redirect_external_files,
                ))
                .service(ServeDir::new("uploads")),
        )
        // Swagger UI
        .merge(SwaggerUi::new("/swagger-ui").url("/api-doc/openapi.json", ApiDoc::openapi()))
        // Serve main frontend static files (only assets directory)
        // This ensures static assets (JS, CSS) are served, but SPA routes fall through to fallback
        .nest_service("/assets", ServeDir::new("frontend/dist/assets"))
        // Writing app (React)
        .route("/login", get(serve_spa))
        .route("/write", get(serve_spa))
        .route("/write/{*path}", get(serve_spa))
        // Public pages, rendered by the active theme
        .route("/", get(home_page::<PR, UR, SB>))
        .route("/category/{slug}", get(category_page::<PR, UR, SB>))
        .route("/{type}", get(archive_page::<PR, UR, SB>))
        .route("/{type}/{id}", get(entry_page::<PR, UR, SB>))
        .route("/feed.xml", get(feed::<PR, UR, SB>))
        .route("/sitemap.xml", get(sitemap::<PR, UR, SB>))
        .route("/theme/variables.css", get(theme_variables::<PR, UR, SB>))
        .route("/theme/assets/{*path}", get(theme_asset::<PR, UR, SB>))
        .fallback(not_found_page::<PR, UR, SB>)
        .layer(
            CorsLayer::new()
                .allow_origin(AllowOrigin::any())
                .allow_methods([
                    axum::http::Method::GET,
                    axum::http::Method::POST,
                    axum::http::Method::PUT,
                    axum::http::Method::PATCH,
                    axum::http::Method::DELETE,
                ])
                .allow_headers([
                    axum::http::header::CONTENT_TYPE,
                    axum::http::header::AUTHORIZATION,
                ]),
        )
        .layer(TraceLayer::new_for_http())
        .layer(middleware::from_fn(
            crate::metrics_middleware::metrics_middleware,
        ))
        .with_state(state)
}
