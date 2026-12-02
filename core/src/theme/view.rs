//! Data that themes receive

use super::markdown;
use crate::dto::Post;
use minijinja::Value;
use minijinja::value::Kwargs;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Debug, Clone, Serialize)]
pub struct Site {
    pub title: String,
    pub description: String,
    /// Absolute URL without a trailing slash, empty if not configured
    pub url: String,
    pub language: String,
}

impl Site {
    pub fn from_settings(settings: &HashMap<String, String>) -> Self {
        let get = |key: &str, default: &str| {
            settings
                .get(key)
                .map(|v| v.trim())
                .filter(|v| !v.is_empty())
                .unwrap_or(default)
                .to_string()
        };
        let url = get("site_url", "");
        Self {
            title: get("site_title", "RustPress"),
            description: get("site_description", ""),
            url: if url.starts_with("https://") || url.starts_with("http://") {
                url.trim_end_matches('/').to_string()
            } else {
                String::new()
            },
            language: get("site_language", "en"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Category {
    pub name: String,
    pub slug: String,
    pub url: String,
    pub count: usize,
}

impl Category {
    fn new(name: &str) -> Self {
        let slug = slugify(name);
        Self {
            name: name.to_string(),
            url: format!(
                "/category/{}",
                percent_encoding::utf8_percent_encode(&slug, percent_encoding::NON_ALPHANUMERIC)
            ),
            slug,
            count: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PostView {
    pub id: i64,
    pub title: String,
    pub url: String,
    pub excerpt: String,
    pub category: Option<Category>,
    /// RFC 3339, for use with the `date` filter
    pub date: String,
    pub updated: String,
    pub reading_minutes: usize,
    /// Rendered body, only present on the post's own page
    pub html: Option<Value>,
}

impl PostView {
    pub fn summary(post: &Post) -> Self {
        let text = markdown::plain_text(&post.content);
        Self {
            id: post.id,
            title: post.title.clone(),
            url: format!("/posts/{}", post.id),
            excerpt: match post.description.as_deref().map(str::trim) {
                Some(d) if !d.is_empty() => markdown::plain_text(d),
                _ => markdown::excerpt(&text, 160),
            },
            category: category_name(post).map(Category::new),
            date: post.created_at.to_rfc3339(),
            updated: post.updated_at.to_rfc3339(),
            reading_minutes: markdown::reading_minutes(&text),
            html: None,
        }
    }

    pub fn full(post: &Post) -> Self {
        Self {
            html: Some(Value::from_safe_string(markdown::render(
                &post.content,
                &post.title,
            ))),
            ..Self::summary(post)
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Page {
    /// "home", "category", "single" or "404"
    pub kind: &'static str,
    pub title: String,
    pub description: String,
    pub path: String,
    pub number: usize,
    pub total: usize,
    pub previous_url: Option<String>,
    pub next_url: Option<String>,
}

fn category_name(post: &Post) -> Option<&str> {
    post.category
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
}

/// Lowercase letters and digits of any script, separated by single hyphens
pub fn slugify(name: &str) -> String {
    name.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

pub fn in_category(post: &Post, slug: &str) -> bool {
    category_name(post).is_some_and(|name| slugify(name) == slug)
}

/// All categories, most used first
pub fn categories(posts: &[Post]) -> Vec<Category> {
    let mut result: Vec<Category> = Vec::new();
    for name in posts.iter().filter_map(category_name) {
        let slug = slugify(name);
        match result.iter_mut().find(|c| c.slug == slug) {
            Some(category) => category.count += 1,
            None if !slug.is_empty() => result.push(Category {
                count: 1,
                ..Category::new(name)
            }),
            None => {}
        }
    }
    result.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
    result
}

/// `get_posts(category="Projects", exclude="Notes", limit=4)` for templates
pub fn get_posts_function(posts: Arc<Vec<Post>>) -> Value {
    Value::from_function(move |args: Kwargs| -> Result<Value, minijinja::Error> {
        let category: Option<String> = args.get("category")?;
        let exclude: Option<String> = args.get("exclude")?;
        let limit: Option<usize> = args.get("limit")?;
        args.assert_all_used()?;
        let category = category.map(|c| slugify(&c));
        let exclude = exclude.map(|c| slugify(&c)).filter(|c| !c.is_empty());
        let views: Vec<PostView> = posts
            .iter()
            .filter(|p| category.as_ref().is_none_or(|c| in_category(p, c)))
            .filter(|p| !exclude.as_ref().is_some_and(|c| in_category(p, c)))
            .take(limit.unwrap_or(10).min(100))
            .map(PostView::summary)
            .collect();
        Ok(Value::from_serialize(views))
    })
}

/// Select one page of items and fill in the pagination links
pub fn paginate(posts: &[&Post], page: &mut Page, per_page: usize) -> Vec<PostView> {
    let per_page = per_page.clamp(1, 100);
    page.total = posts.len().div_ceil(per_page).max(1);
    page.number = page.number.clamp(1, page.total);
    let link = |n: usize| match n {
        1 => page.path.clone(),
        n => format!("{}?page={n}", page.path),
    };
    page.previous_url = (page.number > 1).then(|| link(page.number - 1));
    page.next_url = (page.number < page.total).then(|| link(page.number + 1));
    posts
        .iter()
        .skip((page.number - 1) * per_page)
        .take(per_page)
        .map(|p| PostView::summary(p))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(id: i64, category: Option<&str>) -> Post {
        Post {
            id,
            category: category.map(Into::into),
            ..Default::default()
        }
    }

    #[test]
    fn categories_are_merged_by_slug() {
        let posts = [
            post(1, Some("Side Projects")),
            post(2, Some("side projects ")),
            post(3, Some("随笔")),
            post(4, Some("")),
            post(5, None),
        ];
        let found = categories(&posts);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].slug.as_str(), found[0].count), ("side-projects", 2));
        assert_eq!(found[1].url, "/category/%E9%9A%8F%E7%AC%94");
        assert!(in_category(&posts[1], "side-projects"));
    }

    #[test]
    fn pagination_stays_in_range() {
        let posts: Vec<Post> = (0..5).map(|i| post(i, None)).collect();
        let refs: Vec<&Post> = posts.iter().collect();
        let mut page = Page {
            path: "/".into(),
            number: 2,
            ..Default::default()
        };
        assert_eq!(paginate(&refs, &mut page, 2).len(), 2);
        assert_eq!(page.previous_url.as_deref(), Some("/"));
        assert_eq!(page.next_url.as_deref(), Some("/?page=3"));
        page.number = 99;
        assert_eq!(paginate(&refs, &mut page, 2).len(), 1);
        assert_eq!((page.number, page.next_url), (3, None));
    }
}
