//! Content types
//!
//! Every entry in the `posts` table has a content type that defines its extra
//! fields and its public address. `post` is built in. Others are defined by an
//! administrator or by an enabled plugin. If a plugin is disabled, its entries
//! stay in the database but are no longer public.

use crate::entity::{content_types, plugins};
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseConnection, DbErr, EntityTrait, QueryFilter, Set};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;

pub const POST: &str = "post";

/// First path segments that are used by the server itself
const RESERVED_SLUGS: &[&str] = &[
    "admin", "api", "api-doc", "assets", "category", "login", "mcp", "oauth", "posts", "swagger-ui", "theme",
    "uploads", "write",
];

const MAX_FIELDS: usize = 50;
const MAX_LIST_ITEMS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum FieldType {
    Text,
    Textarea,
    Url,
    Image,
    Number,
    Boolean,
    Date,
    Select,
    List,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Field {
    pub name: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: FieldType,
    #[serde(default)]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Choices for "select" fields
    #[serde(default)]
    pub options: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct ContentType {
    /// Identifier used by themes and plugins, such as "project"
    pub id: String,
    /// Singular name, such as "Project"
    pub label: String,
    /// Plural name, such as "Projects"
    pub plural_label: String,
    /// First part of public addresses, such as "projects"
    pub slug: String,
    #[serde(default)]
    pub fields: Vec<Field>,
    /// Plugin that defines this type, if any
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
}

fn valid_id(id: &str, separators: &[char]) -> bool {
    id.len() <= 40
        && id.starts_with(|c: char| c.is_ascii_lowercase())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || separators.contains(&c))
}

impl ContentType {
    /// The built-in type for blog posts
    pub fn post() -> Self {
        Self {
            id: POST.to_string(),
            label: "Post".to_string(),
            plural_label: "Posts".to_string(),
            slug: "posts".to_string(),
            fields: vec![],
            plugin: None,
        }
    }

    /// Check a definition from an administrator or a plugin
    pub fn validate(&self) -> Result<(), String> {
        if !valid_id(&self.id, &['-', '_']) || self.id == POST {
            return Err(format!("Invalid content type ID {:?}", self.id));
        }
        if !valid_id(&self.slug, &['-']) {
            return Err(format!("Invalid address {:?}", self.slug));
        }
        if RESERVED_SLUGS.contains(&self.slug.as_str()) {
            return Err(format!("The address {:?} is already used", self.slug));
        }
        if self.label.trim().is_empty() || self.plural_label.trim().is_empty() {
            return Err("A content type needs a singular and a plural name".to_string());
        }
        if self.fields.len() > MAX_FIELDS {
            return Err(format!("A content type can have at most {MAX_FIELDS} fields"));
        }
        for (i, field) in self.fields.iter().enumerate() {
            if !valid_id(&field.name, &['_']) {
                return Err(format!("Invalid field name {:?}", field.name));
            }
            if self.fields[..i].iter().any(|f| f.name == field.name) {
                return Err(format!("The field {:?} exists twice", field.name));
            }
            if field.label.trim().is_empty() {
                return Err(format!("The field {:?} needs a label", field.name));
            }
            if field.kind == FieldType::Select && field.options.is_empty() {
                return Err(format!("The field {:?} needs options", field.name));
            }
        }
        Ok(())
    }

    /// Check and clean field values. Empty values and values of fields that no
    /// longer exist are dropped.
    pub fn clean_values(&self, values: &Value) -> Result<Value, String> {
        let empty = Map::new();
        let values = match values {
            Value::Object(values) => values,
            Value::Null => &empty,
            _ => return Err("Fields must be an object".to_string()),
        };
        let mut cleaned = Map::new();
        for field in &self.fields {
            match field.clean(values.get(&field.name).unwrap_or(&Value::Null)) {
                Ok(Some(value)) => {
                    cleaned.insert(field.name.clone(), value);
                }
                Ok(None) if field.required => return Err(format!("{} is required", field.label)),
                Ok(None) => {}
                Err(problem) => return Err(format!("{} {problem}", field.label)),
            }
        }
        Ok(Value::Object(cleaned))
    }
}

impl Field {
    fn clean(&self, value: &Value) -> Result<Option<Value>, String> {
        if value.is_null() {
            return Ok(None);
        }
        match self.kind {
            FieldType::Number => match value {
                Value::Number(_) => Ok(Some(value.clone())),
                _ => Err("must be a number".to_string()),
            },
            FieldType::Boolean => match value {
                Value::Bool(_) => Ok(Some(value.clone())),
                _ => Err("must be true or false".to_string()),
            },
            FieldType::List => {
                let items = value
                    .as_array()
                    .and_then(|items| items.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
                    .ok_or("must be a list of texts")?;
                let items: Vec<&str> = items
                    .into_iter()
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .collect();
                if items.len() > MAX_LIST_ITEMS || items.iter().any(|item| item.len() > 1000) {
                    return Err("is too long".to_string());
                }
                Ok((!items.is_empty()).then(|| items.into()))
            }
            _ => {
                let text = value.as_str().ok_or("must be a text")?.trim();
                if text.is_empty() {
                    return Ok(None);
                }
                self.check_text(text)?;
                Ok(Some(text.into()))
            }
        }
    }

    fn check_text(&self, text: &str) -> Result<(), String> {
        let max = if self.kind == FieldType::Textarea { 50_000 } else { 2_000 };
        if text.len() > max {
            return Err("is too long".to_string());
        }
        // Themes use these values in links, so the scheme must be harmless
        let web_url = || {
            url::Url::parse(text).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
        };
        let problem = match self.kind {
            FieldType::Url if !web_url() => "must be a web address starting with https://",
            FieldType::Image if !web_url() && !text.starts_with("/uploads/") => {
                "must be an uploaded image or a web address"
            }
            FieldType::Date if chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").is_err() => {
                "must be a date such as 2026-01-31"
            }
            FieldType::Select if !self.options.iter().any(|option| option == text) => {
                "must be one of the options"
            }
            _ => return Ok(()),
        };
        Err(problem.to_string())
    }
}

/// All available content types, with the built-in one first
pub async fn load(db: &DatabaseConnection) -> Result<Vec<ContentType>, DbErr> {
    let mut types = vec![ContentType::post()];
    for row in content_types::Entity::find().all(db).await? {
        match serde_json::from_value::<ContentType>(row.definition) {
            Ok(content_type) => types.push(content_type),
            Err(e) => tracing::error!("Ignoring invalid content type {:?}: {e}", row.id),
        }
    }
    let enabled = plugins::Entity::find()
        .filter(plugins::Column::Enabled.eq(true))
        .all(db)
        .await?;
    for plugin in enabled {
        for content_type in declared_by(&plugin) {
            if conflict(&types, &content_type).is_none() {
                types.push(content_type);
            }
        }
    }
    types[1..].sort_by(|a, b| a.plural_label.cmp(&b.plural_label));
    Ok(types)
}

/// Content types in a plugin's manifest
pub fn declared_by(plugin: &plugins::Model) -> Vec<ContentType> {
    plugin
        .manifest
        .clone()
        .and_then(|m| serde_json::from_value::<crate::dto::plugin::PluginManifest>(m).ok())
        .map(|manifest| manifest.content_types)
        .unwrap_or_default()
        .into_iter()
        .map(|content_type| ContentType {
            plugin: Some(plugin.plugin_id.clone()),
            ..content_type
        })
        .collect()
}

/// Why a type cannot be added next to the existing ones
pub fn conflict(existing: &[ContentType], new: &ContentType) -> Option<String> {
    existing
        .iter()
        .find(|other| other.id == new.id || other.slug == new.slug)
        .map(|other| {
            format!(
                "The content type {:?} uses the same ID or address as {:?}",
                new.id, other.id
            )
        })
}

/// Create or replace a type defined by an administrator
pub async fn save(db: &DatabaseConnection, content_type: &ContentType) -> Result<(), DbErr> {
    let definition = serde_json::to_value(content_type).map_err(|e| DbErr::Json(e.to_string()))?;
    let model = content_types::ActiveModel {
        id: Set(content_type.id.clone()),
        definition: Set(definition),
    };
    let exists = content_types::Entity::find_by_id(&content_type.id)
        .one(db)
        .await?
        .is_some();
    if exists {
        model.update(db).await?;
    } else {
        model.insert(db).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn field(name: &str, kind: &str) -> Value {
        json!({ "name": name, "label": name, "type": kind })
    }

    fn content_type(fields: Value) -> ContentType {
        serde_json::from_value(json!({
            "id": "product", "label": "Product", "plural_label": "Products",
            "slug": "products", "fields": fields,
        }))
        .unwrap()
    }

    #[test]
    fn definitions_are_checked() {
        assert!(content_type(json!([field("price", "number")])).validate().is_ok());
        assert!(content_type(json!([field("Price!", "number")])).validate().is_err());
        assert!(content_type(json!([field("a", "text"), field("a", "url")])).validate().is_err());
        assert!(content_type(json!([field("size", "select")])).validate().is_err());
        for (id, slug) in [("post", "x"), ("a", "admin"), ("a", "posts"), ("../a", "a"), ("a", "a/b")] {
            let bad = ContentType {
                id: id.into(),
                slug: slug.into(),
                ..content_type(json!([]))
            };
            assert!(bad.validate().is_err(), "{id} {slug}");
        }
    }

    #[test]
    fn values_are_cleaned() {
        let t = content_type(json!([
            field("name", "text"), field("link", "url"), field("cover", "image"),
            field("tags", "list"), field("price", "number"), field("sold", "boolean"),
        ]));
        let cleaned = t.clean_values(&json!({
            "name": " Lamp ", "link": "", "cover": "/uploads/a.png", "tags": ["a", " ", "b"],
            "price": 9.5, "sold": false, "removed_field": 1,
        }));
        assert_eq!(
            cleaned.unwrap(),
            json!({ "name": "Lamp", "cover": "/uploads/a.png", "tags": ["a", "b"], "price": 9.5, "sold": false })
        );
        assert_eq!(t.clean_values(&Value::Null).unwrap(), json!({}));
    }

    #[test]
    fn invalid_values_are_rejected() {
        let check = |kind: &str, value: Value| {
            content_type(json!([{ "name": "x", "label": "X", "type": kind, "options": ["a"] }]))
                .clean_values(&json!({ "x": value }))
        };
        for (kind, value) in [
            ("url", json!("javascript:alert(1)")),
            ("url", json!("/relative")),
            ("image", json!("data:text/html,x")),
            ("image", json!("//evil.example/x.png")),
            ("date", json!("2026-02-30")),
            ("select", json!("b")),
            ("number", json!("5")),
            ("list", json!([1])),
            ("text", json!(5)),
        ] {
            assert!(check(kind, value.clone()).is_err(), "{kind} {value}");
        }
        assert!(check("date", json!("2026-02-28")).is_ok());
        assert!(check("select", json!("a")).is_ok());
    }

    #[test]
    fn required_fields_must_have_a_value() {
        let t = content_type(json!([
            { "name": "price", "label": "Price", "type": "number", "required": true }
        ]));
        assert_eq!(t.clean_values(&json!({})).unwrap_err(), "Price is required");
        assert!(t.clean_values(&json!({ "price": 0 })).is_ok());
    }
}
