//! Plugin Registry - Manages loaded plugins and their hook mappings

use crate::ai::AiService;
use crate::dto::CreatePostRequest;
use crate::plugin::engine::{CALL_TIMEOUT, CompiledPlugin, PluginEngine};
use crate::plugin::exports::rustpress::plugin::{action_ai_token_used, filter_post_published};
use crate::plugin::hook_registry::HookRegistry;
use crate::plugin::loaded_plugin::LoadedPlugin;
use crate::plugin::{PluginHostState, TokenUsage};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::sync::RwLock;
use wasmtime::component::Resource;

/// Permissions an administrator has granted, if any were stored
fn stored_permissions(plugin: &crate::entity::plugins::Model) -> Option<HashSet<String>> {
    serde_json::from_value(plugin.granted_permissions.clone()?).ok()
}

/// Permissions to grant: everything required, plus the optional ones that were
/// both declared in the manifest and approved.
fn resolve_permissions(
    declared: &crate::dto::plugin::ManifestPermissions,
    approved: &HashMap<String, bool>,
) -> HashSet<String> {
    let optional = declared
        .optional
        .iter()
        .filter(|p| approved.get(*p).copied().unwrap_or(false));
    declared.required.iter().chain(optional).cloned().collect()
}

/// A plugin decided that a post must not be published. Unlike a crash, this is
/// meant for the author to read.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct PostRejected(pub String);

/// Plugin registry that manages loaded plugins and their hook mappings
#[derive(Clone)]
pub struct PluginRegistry {
    plugins: Arc<RwLock<HashMap<(String, String), LoadedPlugin>>>,
    hook_to_plugins: Arc<RwLock<HashMap<String, Vec<(String, String)>>>>,
    engine: Arc<PluginEngine>,
    db: Arc<sea_orm::DatabaseConnection>,
    rpk_processor: Arc<crate::rpk::RpkProcessor>,
    ai_service: Option<Arc<AiService>>,
}

impl PluginRegistry {
    /// Create a new plugin registry
    pub fn new(
        engine: Arc<PluginEngine>,
        db: Arc<sea_orm::DatabaseConnection>,
        rpk_processor: Arc<crate::rpk::RpkProcessor>,
        ai_service: Option<Arc<AiService>>,
    ) -> Self {
        Self {
            engine,
            db,
            plugins: Arc::new(RwLock::new(HashMap::new())),
            hook_to_plugins: Arc::new(RwLock::new(HashMap::new())),
            rpk_processor,
            ai_service,
        }
    }

    /// Load a plugin from RPK data
    pub async fn load_plugin_from_rpk_data(
        &self,
        rpk_data: &[u8],
        plugin_model: &crate::entity::plugins::Model,
    ) -> Result<LoadedPlugin, Box<dyn std::error::Error + Send + Sync>> {
        let package = crate::rpk::parse_rpk(rpk_data)?;
        let manifest = package.manifest;

        // The file on disk must be the plugin that was reviewed and enabled
        if manifest.package.id != plugin_model.plugin_id
            || manifest.package.version != plugin_model.version
        {
            return Err("RPK manifest does not match the installed plugin".into());
        }

        let component = self.compile(manifest.clone(), package.wasm).await?;

        // Get registered hooks
        let registered_hooks = manifest.plugin.hooks.clone();

        let granted_permissions = stored_permissions(plugin_model)
            .unwrap_or_else(|| manifest.permissions.required.iter().cloned().collect());

        // Create LoadedPlugin
        let loaded_plugin = LoadedPlugin {
            plugin_id: manifest.package.id.clone(),
            version: manifest.package.version.clone(),
            registered_hooks: registered_hooks.clone(),
            component,
            granted_permissions,
        };

        Ok(loaded_plugin)
    }

    /// Compile on a blocking thread, since it takes a lot of CPU time
    async fn compile(
        &self,
        manifest: crate::dto::plugin::PluginManifest,
        wasm: Vec<u8>,
    ) -> anyhow::Result<CompiledPlugin> {
        let engine = self.engine.clone();
        tokio::task::spawn_blocking(move || engine.compile(&manifest, &wasm)).await?
    }

    /// Check that a package can run on this server, without installing it
    pub async fn check_package(&self, rpk_data: &[u8]) -> anyhow::Result<()> {
        let package = crate::rpk::parse_rpk(rpk_data).map_err(|e| anyhow::anyhow!(e))?;
        self.compile(package.manifest, package.wasm).await?;
        Ok(())
    }

    /// Check that an installed plugin can run on this server
    pub async fn check_installed(&self, plugin_id: &str, version: &str) -> anyhow::Result<()> {
        let path = self
            .rpk_processor
            .install_dir()
            .join(format!("{plugin_id}-{version}.rpk"));
        let data = std::fs::read(&path)
            .map_err(|_| anyhow::anyhow!("The plugin file is missing. Install it again"))?;
        self.check_package(&data).await
    }

    /// Register a plugin with the registry
    pub async fn register_plugin(
        &self,
        plugin: &LoadedPlugin,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let plugin_id = plugin.plugin_id.clone();

        // Add plugin to registry
        {
            let mut plugins = self.plugins.write().await;
            plugins.insert(
                (plugin.plugin_id.clone(), plugin.version.clone()),
                plugin.clone(),
            );
        }

        // Register hooks
        {
            let mut hook_to_plugins = self.hook_to_plugins.write().await;
            for hook_name in &plugin.registered_hooks {
                hook_to_plugins
                    .entry(hook_name.clone())
                    .or_insert_with(Vec::new)
                    .push((plugin.plugin_id.clone(), plugin.version.clone()));
            }
        }

        tracing::info!(
            "✅ Registered plugin '{}' with hooks: {:?}",
            format!("{}-{}", plugin_id, plugin.version),
            plugin.registered_hooks
        );
        Ok(())
    }

    pub async fn unregister_plugin(
        &self,
        plugin_id: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let plugins_to_unregister: Vec<_> = self
            .plugins
            .write()
            .await
            .iter()
            .filter(|(id, _)| id.0 == plugin_id)
            .map(|(_, plugin)| (plugin.plugin_id.clone(), plugin.version.clone()))
            .collect();

        for (plugin_id, version) in plugins_to_unregister {
            self.unregister_plugin_with_version(&plugin_id, &version)
                .await?;
        }
        Ok(())
    }
    /// Unregister a plugin from the registry
    pub async fn unregister_plugin_with_version(
        &self,
        plugin_id: &str,
        version: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // Remove from plugins
        let plugin = {
            let mut plugins = self.plugins.write().await;
            plugins.remove(&(plugin_id.to_string(), version.to_string()))
        };

        if let Some(plugin) = plugin {
            // Remove from hook mappings
            let mut hook_to_plugins = self.hook_to_plugins.write().await;
            for hook_name in &plugin.registered_hooks {
                if let Some(plugins) = hook_to_plugins.get_mut(hook_name) {
                    plugins.retain(|id_with_version| {
                        id_with_version != &(plugin_id.to_string(), version.to_string())
                    });
                    // Remove empty hook entries
                    if plugins.is_empty() {
                        hook_to_plugins.remove(hook_name);
                    }
                }
            }

            tracing::info!("✅ Unregistered plugin '{}'", plugin_id);
            Ok(())
        } else {
            Err(format!("Plugin '{}' not found", plugin_id).into())
        }
    }

    /// Get all plugins registered for a specific hook
    pub async fn get_plugins_for_hook(&self, hook_name: &str) -> Vec<LoadedPlugin> {
        let hook_to_plugins = self.hook_to_plugins.read().await;
        let plugins: tokio::sync::RwLockReadGuard<'_, HashMap<(String, String), LoadedPlugin>> =
            self.plugins.read().await;

        let required = HookRegistry::get_hook_permission(hook_name);

        if let Some(plugin_with_version) = hook_to_plugins.get(hook_name) {
            plugin_with_version
                .iter()
                .filter_map(|plugin_with_version| plugins.get(plugin_with_version))
                .filter(|plugin| {
                    let allowed = required
                        .as_ref()
                        .is_none_or(|p| plugin.granted_permissions.contains(p));
                    if !allowed {
                        tracing::warn!(
                            "Skipping plugin '{}' for hook '{}': permission {:?} not granted",
                            plugin.plugin_id,
                            hook_name,
                            required
                        );
                    }
                    allowed
                })
                .cloned()
                .collect()
        } else {
            Vec::new()
        }
    }

    /// Get all registered plugins
    pub async fn get_all_plugins(&self) -> HashMap<(String, String), LoadedPlugin> {
        self.plugins.read().await.clone()
    }

    /// Check if a plugin is registered
    pub async fn is_plugin_registered(&self, plugin_id: &str, version: &str) -> bool {
        self.plugins
            .read()
            .await
            .contains_key(&(plugin_id.to_string(), version.to_string()))
    }

    /// Get plugin by ID
    pub async fn get_plugin(&self, plugin_id: &str, version: &str) -> Option<LoadedPlugin> {
        self.plugins
            .read()
            .await
            .get(&(plugin_id.to_string(), version.to_string()))
            .cloned()
    }

    /// Load all enabled plugins from database
    pub async fn load_enabled_plugins(
        &self,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // Load all enabled plugins from database
        let enabled_plugins = crate::entity::plugins::Entity::find()
            .filter(crate::entity::plugins::Column::Enabled.eq(true))
            .filter(crate::entity::plugins::Column::Status.eq("enabled"))
            .all(&*self.db)
            .await?;

        tracing::info!(
            "Found {} enabled plugins in database",
            enabled_plugins.len()
        );

        for plugin_model in enabled_plugins {
            tracing::info!(
                "Loading plugin: {} v{}",
                plugin_model.name,
                plugin_model.version
            );
            if let Err(e) = self
                .load_plugin_from_database(&plugin_model.plugin_id, &plugin_model.version)
                .await
            {
                tracing::error!("Failed to load plugin {}: {}", plugin_model.plugin_id, e);

                // Disable the plugin if loading failed
                if let Err(disable_err) = self
                    .disable_plugin(&plugin_model.plugin_id, &plugin_model.version)
                    .await
                {
                    tracing::error!(
                        "Failed to disable broken plugin {}: {}",
                        plugin_model.plugin_id,
                        disable_err
                    );
                } else {
                    tracing::warn!(
                        "Disabled broken plugin: {} v{}",
                        plugin_model.plugin_id,
                        plugin_model.version
                    );
                }

                // Continue loading other plugins even if one fails
            }
        }

        Ok(())
    }

    /// Load a plugin from database into registry
    pub async fn load_plugin_from_database(
        &self,
        plugin_id: &str,
        version: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // Find plugin in database
        let plugin_model = crate::entity::plugins::Entity::find()
            .filter(crate::entity::plugins::Column::PluginId.eq(plugin_id))
            .filter(crate::entity::plugins::Column::Version.eq(version))
            .one(&*self.db)
            .await?
            .ok_or_else(|| format!("Plugin {}-{} not found in database", plugin_id, version))?;

        // Load plugin from installed directory
        let plugin_path = self
            .rpk_processor
            .install_dir()
            .join(format!("{}-{}.rpk", plugin_id, version));
        if !plugin_path.exists() {
            return Err(format!("Plugin file not found: {:?}", plugin_path).into());
        }

        // Load and instantiate the plugin
        let plugin_data = std::fs::read(&plugin_path)?;
        let loaded_plugin = self
            .load_plugin_from_rpk_data(&plugin_data, &plugin_model)
            .await?;

        // Register the plugin
        self.register_plugin(&loaded_plugin).await?;

        Ok(())
    }

    /// Disable a plugin in the database
    pub async fn disable_plugin(
        &self,
        plugin_id: &str,
        version: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // Find and update the plugin
        let mut plugin: crate::entity::plugins::ActiveModel =
            crate::entity::plugins::Entity::find()
                .filter(crate::entity::plugins::Column::PluginId.eq(plugin_id))
                .filter(crate::entity::plugins::Column::Version.eq(version))
                .one(&*self.db)
                .await?
                .ok_or_else(|| format!("Plugin {}-{} not found", plugin_id, version))?
                .into();

        plugin.enabled = sea_orm::Set(false);
        plugin.status = sea_orm::Set("disabled".to_string());
        plugin.updated_at = sea_orm::Set(chrono::Utc::now().into());

        plugin.update(&*self.db).await?;

        // Unload from registry if it's currently loaded
        if let Err(e) = self.unload_plugin(plugin_id, version).await {
            tracing::warn!("Failed to unload plugin {} from registry: {}", plugin_id, e);
        }

        Ok(())
    }

    /// Unload a plugin from registry
    pub async fn unload_plugin(
        &self,
        plugin_name: &str,
        version: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.unregister_plugin_with_version(plugin_name, version)
            .await
    }

    /// Install a plugin from RPK data
    pub async fn install_plugin(
        &self,
        rpk_data: &[u8],
    ) -> Result<
        (serde_json::Value, crate::dto::plugin::PluginUpdateAnalysis),
        Box<dyn std::error::Error + Send + Sync>,
    > {
        use sea_orm::{ActiveModelTrait, Set};

        // Read the RPK archive and extract the plugin manifest
        let package = crate::rpk::parse_rpk(rpk_data)?;

        // Extract plugin_id and version from the package manifest
        let plugin_id = package.manifest.package.id.clone();
        let version = package.manifest.package.version.clone();
        let manifest_plugin_id = package.manifest.package.id.clone();

        // Check if plugin already exists
        let existing_plugin = crate::entity::plugins::Entity::find()
            .filter(crate::entity::plugins::Column::PluginId.eq(&plugin_id))
            .one(&*self.db)
            .await?;

        if existing_plugin.is_some() {
            return Err("Plugin already exists".into());
        }

        // Save RPK file
        self.rpk_processor
            .install_rpk(&plugin_id, &version, rpk_data)
            .await?;

        // Create plugin record in database
        let manifest_json = serde_json::to_value(&package.manifest)?;
        let version = package.manifest.package.version.clone();
        let plugin_model = crate::entity::plugins::ActiveModel {
            name: Set(plugin_id.to_string()),
            plugin_id: Set(manifest_plugin_id),
            description: Set(package.manifest.package.description.clone()),
            version: Set(version.clone()),
            enabled: Set(false),
            status: Set("disabled".to_string()),
            config: Set(None),
            manifest: Set(Some(manifest_json.clone())),
            created_at: Set(chrono::Utc::now().into()),
            updated_at: Set(chrono::Utc::now().into()),
            ..Default::default()
        };

        plugin_model.insert(&*self.db).await?;

        // Analyze update (new installation)
        let analysis = crate::dto::plugin::PluginUpdateAnalysis {
            plugin_id: plugin_id.to_string(),
            current_version: "0.0.0".to_string(),
            new_version: version,
            status: crate::dto::plugin::PluginUpdateStatus::NeedsReview,
            new_required_permissions: package.manifest.permissions.required.clone(),
            new_optional_permissions: Vec::new(), // Optional permissions not used in new format
            message: "New plugin installation requires permission review".to_string(),
        };

        Ok((manifest_json, analysis))
    }

    /// Uninstall a plugin
    pub async fn uninstall_plugin(
        &self,
        plugin_id: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // Remove from registry first
        self.unregister_plugin(plugin_id).await?;

        // Remove from database
        crate::entity::plugins::Entity::delete_many()
            .filter(crate::entity::plugins::Column::Name.eq(plugin_id))
            .exec(&*self.db)
            .await?;

        Ok(())
    }

    /// Get current permissions for a plugin
    pub async fn get_plugin_permissions(
        &self,
        plugin_id: &str,
    ) -> Result<std::collections::HashMap<String, bool>, Box<dyn std::error::Error + Send + Sync>>
    {
        let plugin = crate::entity::plugins::Entity::find()
            .filter(crate::entity::plugins::Column::Name.eq(plugin_id))
            .one(&*self.db)
            .await?
            .ok_or_else(|| format!("Plugin '{}' not found", plugin_id))?;

        Ok(stored_permissions(&plugin)
            .unwrap_or_default()
            .into_iter()
            .map(|permission| (permission, true))
            .collect())
    }

    /// Update plugin permissions
    pub async fn update_plugin_permissions(
        &self,
        plugin_id: &str,
        permissions: &std::collections::HashMap<String, bool>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        // Find the plugin
        let plugin = crate::entity::plugins::Entity::find()
            .filter(crate::entity::plugins::Column::Name.eq(plugin_id))
            .one(&*self.db)
            .await?
            .ok_or_else(|| format!("Plugin '{}' not found", plugin_id))?;

        let manifest: crate::dto::plugin::PluginManifest = serde_json::from_value(
            plugin
                .manifest
                .clone()
                .ok_or_else(|| format!("Plugin '{}' has no manifest", plugin_id))?,
        )?;
        let granted_permissions = resolve_permissions(&manifest.permissions, permissions);

        // Update the plugin's granted_permissions field
        let mut plugin_model: crate::entity::plugins::ActiveModel = plugin.into();
        plugin_model.granted_permissions =
            sea_orm::Set(Some(serde_json::json!(granted_permissions)));
        plugin_model.updated_at = sea_orm::Set(chrono::Utc::now().into());

        plugin_model.update(&*self.db).await?;

        // Apply to the running plugin too, so revoking takes effect immediately
        for loaded in self.plugins.write().await.values_mut() {
            if loaded.plugin_id == manifest.package.id {
                loaded.granted_permissions = granted_permissions.clone();
            }
        }

        tracing::info!(
            "Updated permissions for plugin {}: {:?}",
            plugin_id,
            granted_permissions
        );
        Ok(())
    }

    /// Analyze permissions when enabling a plugin
    pub async fn analyze_enable_permissions(
        &self,
        plugin_name: &str,
    ) -> Result<std::collections::HashMap<String, String>, Box<dyn std::error::Error + Send + Sync>>
    {
        // Get plugin from database
        let plugin = crate::entity::plugins::Entity::find()
            .filter(crate::entity::plugins::Column::Name.eq(plugin_name))
            .one(&*self.db)
            .await?
            .ok_or("Plugin not found")?;

        let mut new_permissions = std::collections::HashMap::new();

        if let Some(manifest_value) = plugin.manifest {
            // Extract required permissions
            if let Some(required_perms) = manifest_value
                .get("permissions")
                .and_then(|p| p.get("required"))
                .and_then(|r| r.as_array())
            {
                for perm in required_perms {
                    if let Some(perm_str) = perm.as_str() {
                        new_permissions.insert(perm_str.to_string(), "required".to_string());
                    }
                }
            }
        }

        Ok(new_permissions)
    }

    /// Create an isolated instance of a plugin to handle one hook call
    async fn instantiate(
        &self,
        plugin: &LoadedPlugin,
        hook: &str,
    ) -> anyhow::Result<(
        wasmtime::Store<PluginHostState>,
        wasmtime::component::Instance,
    )> {
        let mut store = self.engine.new_store(PluginHostState::new(
            plugin.plugin_id.clone(),
            hook.to_string(),
            plugin.granted_permissions.clone(),
            self.db.clone(),
            self,
            self.ai_service.clone(),
        ))?;
        let instance = plugin.component.instantiate_async(&mut store).await?;
        Ok((store, instance))
    }

    /// Let plugins change a post before it is saved. An error from any plugin
    /// stops the post from being published.
    pub async fn filter_post_published(
        &self,
        mut post: CreatePostRequest,
    ) -> anyhow::Result<CreatePostRequest> {
        const HOOK: &str = "filter_post_published";
        for plugin in self.get_plugins_for_hook(HOOK).await {
            tracing::debug!("Calling {HOOK} in plugin {}", plugin.plugin_id);
            let call = async {
                let (mut store, instance) = self.instantiate(&plugin, HOOK).await?;
                let guest = filter_post_published::GuestIndices::new(&plugin.component)?
                    .load(&mut store, &instance)?;
                let draft = store.data_mut().table.push(post)?;
                let borrowed = Resource::new_borrow(draft.rep());
                guest
                    .call_handle(&mut store, borrowed)
                    .await?
                    .map_err(PostRejected)?;
                anyhow::Ok(store.data_mut().table.delete(draft)?)
            };
            post = with_timeout(call)
                .await
                .map_err(|e| e.context(format!("Plugin {} failed in {HOOK}", plugin.plugin_id)))?;
        }
        Ok(post)
    }

    /// Tell plugins about a completed AI call. Failures are only logged.
    pub async fn action_ai_token_used(&self, usage: TokenUsage) {
        const HOOK: &str = "action_ai_token_used";
        for plugin in self.get_plugins_for_hook(HOOK).await {
            tracing::debug!("Calling {HOOK} in plugin {}", plugin.plugin_id);
            let usage = usage.clone();
            let call = async {
                let (mut store, instance) = self.instantiate(&plugin, HOOK).await?;
                let guest = action_ai_token_used::GuestIndices::new(&plugin.component)?
                    .load(&mut store, &instance)?;
                let usage = store.data_mut().table.push(usage)?;
                guest
                    .call_handle(&mut store, Resource::new_borrow(usage.rep()))
                    .await
            };
            if let Err(e) = with_timeout(call).await {
                tracing::error!("Plugin {} failed in {HOOK}: {e:#}", plugin.plugin_id);
            }
        }
    }
}

async fn with_timeout<T>(call: impl Future<Output = anyhow::Result<T>>) -> anyhow::Result<T> {
    tokio::time::timeout(CALL_TIMEOUT, call)
        .await
        .unwrap_or_else(|_| Err(anyhow::anyhow!("timed out after {CALL_TIMEOUT:?}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_declared_permissions_can_be_granted() {
        let declared = crate::dto::plugin::ManifestPermissions {
            required: vec!["post:write".into()],
            optional: vec!["ai:chat".into(), "ai:usage".into()],
        };
        let approved = HashMap::from([
            ("post:write".to_string(), false),
            ("ai:chat".to_string(), true),
            ("ai:usage".to_string(), false),
            ("user:write".to_string(), true),
        ]);
        assert_eq!(
            resolve_permissions(&declared, &approved),
            HashSet::from(["post:write".to_string(), "ai:chat".to_string()])
        );
    }

    /// Plugins compiled against past versions of the plugin API. Every one of
    /// them must keep working: see core/plugin-api-tests/README.md.
    const FIXTURES: &[(&str, &[u8])] = &[(
        "1.0",
        include_bytes!("../../plugin-api-tests/1.0.wasm"),
    )];

    fn manifest(id: &str, api: &str, hooks: &str) -> crate::dto::plugin::PluginManifest {
        toml::from_str(&format!(
            "[package]\nid = {id:?}\nname = \"t\"\nversion = \"1.0.0\"\n\
             [plugin]\napi = {api:?}\nhooks = [{hooks}]\n"
        ))
        .unwrap()
    }

    const ALL_HOOKS: &str = "\"filter_post_published\", \"action_ai_token_used\"";

    async fn registry_with(id: &str, api: &str, wasm: &[u8]) -> PluginRegistry {
        let registry = PluginRegistry::new(
            Arc::new(PluginEngine::new().unwrap()),
            Arc::new(sea_orm::DatabaseConnection::Disconnected),
            Arc::new(crate::rpk::RpkProcessor::new("".into(), "".into())),
            None,
        );
        let manifest = manifest(id, api, ALL_HOOKS);
        let component = registry.engine.compile(&manifest, wasm).unwrap();
        registry
            .register_plugin(&LoadedPlugin {
                plugin_id: id.to_string(),
                version: "1.0.0".to_string(),
                registered_hooks: manifest.plugin.hooks,
                component,
                granted_permissions: ["post:write", "ai:usage", "ai:chat"]
                    .map(String::from)
                    .into(),
            })
            .await
            .unwrap();
        registry
    }

    fn post(title: &str) -> CreatePostRequest {
        CreatePostRequest {
            title: title.to_string(),
            content: "body".to_string(),
            category: None,
            author_id: 7,
            description: Some("about".to_string()),
            content_type: "project".to_string(),
            fields: serde_json::json!({ "stars": 5, "old": true }),
        }
    }

    #[tokio::test]
    async fn past_plugins_can_still_filter_posts() {
        for (api, wasm) in FIXTURES {
            let registry = registry_with("fixture.filter", api, wasm).await;
            let result = registry.filter_post_published(post("Hi")).await.unwrap();
            assert_eq!(result.title, "Hi!", "API {api}");
            assert_eq!(result.category.as_deref(), Some("none"));
            assert_eq!(result.description.as_deref(), Some("ABOUT"));
            assert_eq!(result.author_id, 7);
            assert_eq!(
                result.content,
                "body\nauthor=7 write=true chat=true categories=permission-denied \
                 models=permission-denied send=unavailable type=project"
            );
            assert_eq!(result.fields, serde_json::json!({ "stars": 5, "copy": 5 }));

            let error = registry.filter_post_published(post("reject")).await;
            let error = error.unwrap_err();
            let rejected = error.downcast_ref::<PostRejected>().unwrap();
            assert_eq!(rejected.0, "rejected by fixture");
        }
    }

    #[tokio::test]
    async fn past_plugins_still_receive_token_usage() {
        for (api, wasm) in FIXTURES {
            let id = format!("fixture.usage{}", api.replace('.', "_"));
            let registry = registry_with(&id, api, wasm).await;
            for _ in 0..2 {
                registry
                    .action_ai_token_used(TokenUsage {
                        plugin_id: "p".into(),
                        model: "m".into(),
                        operation: "o".into(),
                        prompt_tokens: 3,
                        completion_tokens: 4,
                        total_tokens: 7,
                    })
                    .await;
            }
            let name = format!("plugin_{}_tokens_total", id.replace('.', "_"));
            let families = prometheus::gather();
            let family = families.iter().find(|f| f.get_name() == name);
            let value = family.unwrap().get_metric()[0].get_counter().get_value();
            assert_eq!(value, 14.0, "API {api}");
        }
    }

    #[test]
    fn hooks_are_optional_unless_declared() {
        let engine = PluginEngine::new().unwrap();
        // Header of a component without imports or exports
        let empty = b"\0asm\x0d\0\x01\0";
        assert!(engine.compile(&manifest("a", "1.0", ""), empty).is_ok());
        let error = engine
            .compile(&manifest("a", "1.0", "\"filter_post_published\""), empty)
            .err()
            .unwrap();
        assert!(error.to_string().contains("does not export"), "{error}");
    }

    #[test]
    fn every_past_api_version_has_a_fixture() {
        let (major, minor) = crate::plugin::API_VERSION;
        for n in 0..=minor {
            let version = format!("{major}.{n}");
            assert!(
                FIXTURES.iter().any(|(api, _)| *api == version),
                "add a fixture for plugin API {version}"
            );
        }
    }
}
