//! Post functions for plugins

use super::error;
use crate::dto::CreatePostRequest;
use crate::plugin::PluginHostState;
use crate::plugin::rustpress::plugin::posts::{Host, HostPostDraft};
use crate::plugin::rustpress::plugin::types::Error;
use crate::repository::{PostRepository, PostgresPostRepository};
use wasmtime::Result;
use wasmtime::component::Resource;

impl Host for PluginHostState {
    async fn list_categories(&mut self) -> Result<Result<Vec<String>, Error>> {
        if let Err(e) = self.require("post:list_category") {
            return Ok(Err(e));
        }
        let repository = PostgresPostRepository::new(self.db.as_ref().clone());
        match repository.get_category_stats().await {
            Ok(mut categories) => {
                categories.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
                Ok(Ok(categories.into_iter().map(|(name, _)| name).collect()))
            }
            Err(e) => {
                tracing::error!("Failed to list categories for a plugin: {e}");
                Ok(Err(error("failed", "Could not load categories")))
            }
        }
    }
}

type Draft = Resource<CreatePostRequest>;

impl HostPostDraft for PluginHostState {
    async fn title(&mut self, this: Draft) -> Result<String> {
        Ok(self.table.get(&this)?.title.clone())
    }

    async fn set_title(&mut self, this: Draft, value: String) -> Result<()> {
        self.table.get_mut(&this)?.title = value;
        Ok(())
    }

    async fn content(&mut self, this: Draft) -> Result<String> {
        Ok(self.table.get(&this)?.content.clone())
    }

    async fn set_content(&mut self, this: Draft, value: String) -> Result<()> {
        self.table.get_mut(&this)?.content = value;
        Ok(())
    }

    async fn category(&mut self, this: Draft) -> Result<Option<String>> {
        Ok(self.table.get(&this)?.category.clone())
    }

    async fn set_category(&mut self, this: Draft, value: Option<String>) -> Result<()> {
        self.table.get_mut(&this)?.category = value;
        Ok(())
    }

    async fn description(&mut self, this: Draft) -> Result<Option<String>> {
        Ok(self.table.get(&this)?.description.clone())
    }

    async fn set_description(&mut self, this: Draft, value: Option<String>) -> Result<()> {
        self.table.get_mut(&this)?.description = value;
        Ok(())
    }

    async fn author_id(&mut self, this: Draft) -> Result<i64> {
        Ok(self.table.get(&this)?.author_id)
    }

    async fn content_type(&mut self, this: Draft) -> Result<String> {
        Ok(self.table.get(&this)?.content_type.clone())
    }

    async fn get_field(&mut self, this: Draft, name: String) -> Result<Option<String>> {
        Ok(self.table.get(&this)?.fields.get(name).map(|v| v.to_string()))
    }

    async fn set_field(
        &mut self,
        this: Draft,
        name: String,
        value: Option<String>,
    ) -> Result<Result<(), Error>> {
        let value = match value.map(|v| serde_json::from_str(&v)).transpose() {
            Ok(value) => value,
            Err(e) => return Ok(Err(error("invalid-argument", format!("Invalid JSON: {e}")))),
        };
        let fields = &mut self.table.get_mut(&this)?.fields;
        if !fields.is_object() {
            *fields = serde_json::json!({});
        }
        if let Some(fields) = fields.as_object_mut() {
            match value {
                Some(value) => fields.insert(name, value),
                None => fields.remove(&name),
            };
        }
        Ok(Ok(()))
    }

    async fn drop(&mut self, this: Draft) -> Result<()> {
        self.table.delete(this)?;
        Ok(())
    }
}
