//! Public pages rendered by the active theme, and the React apps for writing
//! and administration.

use crate::api::admin_api::settings_helper::get_all_settings;
use crate::api::post_controller::ExtendedAppState;
use crate::content::{self, ContentType};
use crate::dto::Post;
use crate::repository::{PostRepository, UserRepository};
use crate::storage::StorageBackend;
use crate::theme::Theme;
use crate::theme::view::{self, Page, PostView, Site};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use minijinja::{Value, context};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;

/// Themes and post content cannot run scripts or load code from elsewhere.
const PAGE_POLICY: &str = "default-src 'none'; style-src 'self'; style-src-attr 'unsafe-inline'; \
    img-src 'self' https: data:; media-src 'self' https:; font-src 'self'; \
    form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

#[derive(Deserialize)]
pub struct PageQuery {
    page: Option<String>,
}

/// Everything needed to render one request
struct Request {
    settings: HashMap<String, String>,
    posts: Arc<Vec<Post>>,
    types: Arc<Vec<ContentType>>,
    site: Site,
    theme: Arc<Theme>,
    default_theme: Arc<Theme>,
}

impl Request {
    async fn load<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
        state: &ExtendedAppState<PR, UR, SB>,
    ) -> Result<Self, Response> {
        let error = |e: String| {
            tracing::error!("Failed to load page data: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "Internal server error").into_response()
        };
        let settings = get_all_settings(&state.db)
            .await
            .map_err(|e| error(e.to_string()))?;
        let types = content::load(&state.db)
            .await
            .map_err(|e| error(e.to_string()))?;
        let mut posts = state
            .app_state
            .post_repository
            .find_all()
            .await
            .map_err(|e| error(e.to_string()))?;
        // Entries of a disabled plugin's types are not public
        posts.retain(|post| types.iter().any(|t| t.id == post.content_type));
        Ok(Self {
            site: Site::from_settings(&settings),
            theme: state.themes.active(&settings),
            default_theme: state.themes.default_theme(),
            posts: Arc::new(posts),
            types: Arc::new(types),
            settings,
        })
    }

    fn render(
        &self,
        status: StatusCode,
        templates: &[String],
        page: Page,
        posts: Vec<PostView>,
        post: Option<PostView>,
    ) -> Response {
        let categories = view::categories(&self.posts);
        let content_types = view::types_with_entries(&self.posts, &self.types);
        let get_posts = view::get_posts_function(self.posts.clone(), self.types.clone());
        let render = |theme: &Theme| {
            let variables = theme.css_variables(&self.settings);
            let context: Value = context! {
                site => self.site,
                theme => theme.settings(&self.settings),
                // The value is in the URL so that caches notice a change
                variables_url => format!(
                    "/theme/variables.css?v={}",
                    percent_encoding::utf8_percent_encode(
                        &variables,
                        percent_encoding::NON_ALPHANUMERIC
                    )
                ),
                page => page,
                posts => posts,
                post => post,
                categories => categories,
                content_types => content_types,
                get_posts => get_posts,
            };
            theme.render(templates, &context)
        };

        let html = render(&self.theme).or_else(|e| {
            tracing::error!("Theme {:?} failed to render: {e:#}", self.theme.id);
            render(&self.default_theme)
        });
        match html {
            Ok(html) => {
                let mut response = (status, Html(html)).into_response();
                let headers = response.headers_mut();
                for (name, value) in [
                    (header::CONTENT_SECURITY_POLICY, PAGE_POLICY),
                    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                    (header::REFERRER_POLICY, "strict-origin-when-cross-origin"),
                    (header::CACHE_CONTROL, "no-cache"),
                ] {
                    headers.insert(name, HeaderValue::from_static(value));
                }
                response
            }
            Err(e) => {
                tracing::error!("Default theme failed to render: {e:#}");
                (StatusCode::INTERNAL_SERVER_ERROR, "Internal server error").into_response()
            }
        }
    }

    fn list(&self, page: Page, posts: Vec<&Post>, templates: &[String]) -> Response {
        let per_page = self
            .settings
            .get("posts_per_page")
            .and_then(|v| v.parse().ok())
            .unwrap_or(10);
        let mut page = page;
        let posts = view::paginate(&posts, &self.types, &mut page, per_page);
        self.render(StatusCode::OK, templates, page, posts, None)
    }

    fn of_type(&self, id: &str) -> Vec<&Post> {
        self.posts.iter().filter(|p| p.content_type == id).collect()
    }

    fn not_found(&self) -> Response {
        let page = Page {
            kind: "404",
            title: "Page not found".to_string(),
            ..Default::default()
        };
        let templates = ["404.html".to_string()];
        self.render(StatusCode::NOT_FOUND, &templates, page, vec![], None)
    }
}

fn page_number(query: PageQuery) -> usize {
    query.page.and_then(|p| p.parse().ok()).unwrap_or(1)
}

type AppStateOf<PR, UR, SB> = State<Arc<ExtendedAppState<PR, UR, SB>>>;

/// GET /
pub async fn home_page<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppStateOf<PR, UR, SB>,
    Query(query): Query<PageQuery>,
) -> Response {
    let request = match Request::load(&state).await {
        Ok(request) => request,
        Err(response) => return response,
    };
    let page = Page {
        kind: "home",
        description: request.site.description.clone(),
        path: "/".to_string(),
        number: page_number(query),
        ..Default::default()
    };
    request.list(
        page,
        request.of_type(content::POST),
        &["home.html".to_string()],
    )
}

/// GET /category/:slug
pub async fn category_page<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppStateOf<PR, UR, SB>,
    Path(slug): Path<String>,
    Query(query): Query<PageQuery>,
) -> Response {
    let request = match Request::load(&state).await {
        Ok(request) => request,
        Err(response) => return response,
    };
    let Some(category) = view::categories(&request.posts)
        .into_iter()
        .find(|c| c.slug == slug)
    else {
        return request.not_found();
    };
    let page = Page {
        kind: "category",
        title: category.name,
        path: category.url,
        number: page_number(query),
        ..Default::default()
    };
    let posts = request
        .posts
        .iter()
        .filter(|p| view::in_category(p, &slug))
        .collect();
    request.list(
        page,
        posts,
        &[format!("category-{slug}.html"), "category.html".to_string()],
    )
}

/// GET /:type, such as /projects
pub async fn archive_page<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppStateOf<PR, UR, SB>,
    Path(slug): Path<String>,
    Query(query): Query<PageQuery>,
) -> Response {
    let request = match Request::load(&state).await {
        Ok(request) => request,
        Err(response) => return response,
    };
    let Some(content_type) = request.types.iter().find(|t| t.slug == slug) else {
        return request.not_found();
    };
    let page = Page {
        kind: "archive",
        title: content_type.plural_label.clone(),
        path: format!("/{slug}"),
        number: page_number(query),
        ..Default::default()
    };
    request.list(
        page,
        request.of_type(&content_type.id),
        &[
            format!("archive-{}.html", content_type.id),
            "archive.html".to_string(),
        ],
    )
}

/// GET /:type/:id, such as /projects/3
pub async fn entry_page<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppStateOf<PR, UR, SB>,
    Path((slug, id)): Path<(String, String)>,
) -> Response {
    let request = match Request::load(&state).await {
        Ok(request) => request,
        Err(response) => return response,
    };
    let path = format!("/{slug}/{id}");
    let Some(post) = request
        .posts
        .iter()
        .find(|p| view::entry_url(p, &request.types) == path)
    else {
        return request.not_found();
    };
    let post = PostView::full(post, &request.types);
    let templates = [
        format!("single-{}.html", post.content_type.id),
        "single.html".to_string(),
    ];
    let page = Page {
        kind: "single",
        title: post.title.clone(),
        description: post.excerpt.clone(),
        path,
        ..Default::default()
    };
    request.render(StatusCode::OK, &templates, page, vec![], Some(post))
}

/// Any other path
pub async fn not_found_page<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppStateOf<PR, UR, SB>,
) -> Response {
    match Request::load(&state).await {
        Ok(request) => request.not_found(),
        Err(response) => response,
    }
}

/// GET /theme/assets/*path
pub async fn theme_asset<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppStateOf<PR, UR, SB>,
    Path(path): Path<String>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let Ok(settings) = get_all_settings(&state.db).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    // A page may have been rendered by the default theme as a fallback
    let active = state.themes.active(&settings);
    let default = state.themes.default_theme();
    let version = query.get("v").map(String::as_str);
    let theme = if version == Some(default.asset_version()) {
        default
    } else {
        active
    };
    let Some(content) = theme.asset(&path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let content_type = match path.rsplit('.').next().unwrap_or("") {
        "css" => "text/css; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        _ => "application/octet-stream",
    };
    let cache = if version == Some(theme.asset_version()) {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, cache),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox"),
        ],
        content.to_vec(),
    )
        .into_response()
}

/// GET /theme/variables.css
pub async fn theme_variables<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppStateOf<PR, UR, SB>,
) -> Response {
    let Ok(settings) = get_all_settings(&state.db).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        state.themes.active(&settings).css_variables(&settings),
    )
        .into_response()
}

fn xml_escape(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn feed_xml(request: &Request) -> String {
    let site = &request.site;
    let base = xml_escape(&site.url);
    let items: String = request
        .of_type(content::POST)
        .into_iter()
        .take(20)
        .map(|post| {
            let view = PostView::summary(post, &request.types);
            let link = format!("{base}{}", view.url);
            format!(
                "<item><title>{}</title><link>{link}</link><guid>{link}</guid>\
                 <pubDate>{}</pubDate><description>{}</description></item>",
                xml_escape(&view.title),
                post.created_at.to_rfc2822(),
                xml_escape(&view.excerpt),
            )
        })
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<rss version=\"2.0\"><channel>\
         <title>{}</title><link>{base}/</link><description>{}</description>{items}</channel></rss>",
        xml_escape(&site.title),
        xml_escape(&site.description),
    )
}

fn sitemap_xml(request: &Request) -> String {
    let base = xml_escape(&request.site.url);
    let archives: String = view::types_with_entries(&request.posts, &request.types)
        .iter()
        .map(|t| format!("<url><loc>{base}{}</loc></url>", t.url))
        .collect();
    let entries: String = request
        .posts
        .iter()
        .map(|post| {
            format!(
                "<url><loc>{base}{}</loc><lastmod>{}</lastmod></url>",
                view::entry_url(post, &request.types),
                post.updated_at.to_rfc3339()
            )
        })
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\
         <url><loc>{base}/</loc></url>{archives}{entries}</urlset>"
    )
}

async fn xml_page<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    state: &ExtendedAppState<PR, UR, SB>,
    content_type: &'static str,
    build: fn(&Request) -> String,
) -> Response {
    let request = match Request::load(state).await {
        Ok(request) => request,
        Err(response) => return response,
    };
    // Both formats need absolute URLs
    if request.site.url.is_empty() {
        return request.not_found();
    }
    (
        [(header::CONTENT_TYPE, content_type)],
        build(&request),
    )
        .into_response()
}

/// GET /feed.xml
pub async fn feed<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppStateOf<PR, UR, SB>,
) -> Response {
    xml_page(&state, "application/rss+xml; charset=utf-8", feed_xml).await
}

/// GET /sitemap.xml
pub async fn sitemap<PR: PostRepository, UR: UserRepository, SB: StorageBackend>(
    State(state): AppStateOf<PR, UR, SB>,
) -> Response {
    xml_page(&state, "application/xml; charset=utf-8", sitemap_xml).await
}

/// The writing app: sign-in, post list and editor
pub async fn serve_spa() -> impl IntoResponse {
    serve_index("frontend/dist/index.html").await
}

/// Serve admin panel index.html for /admin/* routes
pub async fn serve_admin_spa() -> impl IntoResponse {
    serve_index("admin-frontend/dist/index.html").await
}

async fn serve_index(path: &str) -> Response {
    match tokio::fs::read_to_string(path).await {
        // Other sites must not embed pages where the user approves something
        Ok(html) => (
            [(header::CONTENT_SECURITY_POLICY, "frame-ancestors 'none'")],
            Html(html),
        )
            .into_response(),
        Err(e) => {
            tracing::error!("Failed to read {path}: {e}");
            (StatusCode::NOT_FOUND, format!("{path} not found")).into_response()
        }
    }
}
