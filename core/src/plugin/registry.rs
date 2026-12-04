//! Plugin Registry - Manages loaded plugins and their hook mappings

use crate::ai::AiService;
use crate::dto::CreatePostRequest;
use crate::plugin::engine::{CALL_TIMEOUT, CompiledPlugin, PluginEngine};
use crate::login::{LoginCallback, LoginStart};
use crate::media::{MediaDeletion, MediaUpload};
use crate::plugin::exports::rustpress::plugin::{
    action_ai_token_used, delete_media, filter_post_published, finish_login, start_login,
    store_media,
};
use crate::plugin::hook_registry::HookRegistry;
use crate::plugin::loaded_plugin::LoadedPlugin;
use crate::plugin::settings::PluginSettings;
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

/// Status and permissions of an installed plugin after an update. An update
/// never receives permissions that were not approved before.
fn plan_update(
    status: &str,
    granted: &HashSet<String>,
    declared: &crate::dto::plugin::ManifestPermissions,
) -> (&'static str, HashSet<String>) {
    let kept = declared
        .required
        .iter()
        .chain(&declared.optional)
        .filter(|p| granted.contains(*p))
        .cloned()
        .collect();
    let status = if !matches!(status, "enabled" | "pending_review") {
        "disabled"
    } else if declared.required.iter().all(|p| granted.contains(p)) {
        "enabled"
    } else {
        "pending_review"
    };
    (status, kept)
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallOutcome {
    Installed,
    Updated,
    /// Updated, but stopped until new permissions are approved
    NeedsReview,
}

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    /// The reason is meant for the administrator
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Internal(String),
}

fn refused(e: impl std::fmt::Display) -> InstallError {
    InstallError::Refused(e.to_string())
}

fn internal(e: impl std::fmt::Display) -> InstallError {
    InstallError::Internal(e.to_string())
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
    /// Only one plugin is installed, updated or removed at a time
    install_lock: Arc<tokio::sync::Mutex<()>>,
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
            install_lock: Arc::default(),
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
            settings: Arc::new(PluginSettings::new(
                &manifest.settings,
                plugin_model.config.as_ref(),
            )),
            login_label: manifest.login.map(|login| login.label),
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

    /// Install a plugin, or update it if an older version is installed.
    ///
    /// New plugins are disabled. An update keeps running with the permissions
    /// it already has; if it needs more, it stops until they are approved.
    pub async fn install_plugin(&self, rpk_data: &[u8]) -> Result<InstallOutcome, InstallError> {
        use sea_orm::{ActiveModelTrait, Set};

        let _guard = self.install_lock.lock().await;
        let package = crate::rpk::parse_rpk(rpk_data).map_err(refused)?;
        let manifest = package.manifest;
        self.compile(manifest.clone(), package.wasm)
            .await
            .map_err(|e| InstallError::Refused(format!("{e:#}")))?;
        let manifest_json = serde_json::to_value(&manifest).map_err(internal)?;
        let id = &manifest.package.id;
        let version = &manifest.package.version;

        let existing = crate::entity::plugins::Entity::find()
            .filter(crate::entity::plugins::Column::PluginId.eq(id))
            .one(&*self.db)
            .await
            .map_err(internal)?;

        let Some(old) = existing else {
            self.rpk_processor
                .install_rpk(id, version, rpk_data)
                .await
                .map_err(internal)?;
            crate::entity::plugins::ActiveModel {
                name: Set(id.clone()),
                plugin_id: Set(id.clone()),
                description: Set(manifest.package.description.clone()),
                version: Set(version.clone()),
                enabled: Set(false),
                status: Set("disabled".to_string()),
                config: Set(None),
                manifest: Set(Some(manifest_json)),
                created_at: Set(chrono::Utc::now().into()),
                updated_at: Set(chrono::Utc::now().into()),
                ..Default::default()
            }
            .insert(&*self.db)
            .await
            .map_err(internal)?;
            return Ok(InstallOutcome::Installed);
        };

        let parse = |v: &str| semver::Version::parse(v).ok();
        if parse(&old.version).is_some_and(|old| parse(version).is_some_and(|new| new <= old)) {
            return Err(InstallError::Refused(format!(
                "Version {} is already installed",
                old.version
            )));
        }

        let granted = stored_permissions(&old).unwrap_or_default();
        let (status, permissions) = plan_update(&old.status, &granted, &manifest.permissions);
        let mut updated = old.clone();
        updated.manifest = Some(manifest_json.clone());
        if status == "enabled" {
            self.check_content_types(&updated).await?;
        }

        self.rpk_processor
            .install_rpk(id, version, rpk_data)
            .await
            .map_err(internal)?;
        let mut model: crate::entity::plugins::ActiveModel = old.clone().into();
        model.description = Set(manifest.package.description.clone());
        model.version = Set(version.clone());
        model.manifest = Set(Some(manifest_json));
        model.enabled = Set(status == "enabled");
        model.status = Set(status.to_string());
        model.granted_permissions = Set(Some(serde_json::json!(permissions)));
        model.updated_at = Set(chrono::Utc::now().into());
        let updated = model.update(&*self.db).await.map_err(internal)?;

        // Prepare the new version first, so that the switch is quick
        let loaded = if updated.enabled {
            let loaded = self.load_plugin_from_rpk_data(rpk_data, &updated).await;
            Some(loaded.map_err(internal)?)
        } else {
            None
        };
        self.unregister_plugin(id).await.map_err(internal)?;
        if let Some(loaded) = loaded {
            self.register_plugin(&loaded).await.map_err(internal)?;
        }
        if let Err(e) = self.rpk_processor.uninstall_rpk(id, &old.version).await {
            tracing::warn!("Could not delete {id} {}: {e}", old.version);
        }
        Ok(if status == "pending_review" {
            InstallOutcome::NeedsReview
        } else {
            InstallOutcome::Updated
        })
    }

    /// Check that the content types a plugin declares are not used by others
    pub async fn check_content_types(
        &self,
        plugin: &crate::entity::plugins::Model,
    ) -> Result<(), InstallError> {
        let mut types = crate::content::load(&self.db).await.map_err(internal)?;
        types.retain(|t| t.plugin.as_ref() != Some(&plugin.plugin_id));
        for content_type in crate::content::declared_by(plugin) {
            if let Some(problem) = crate::content::conflict(&types, &content_type) {
                return Err(InstallError::Refused(problem));
            }
            types.push(content_type);
        }
        Ok(())
    }

    /// Uninstall a plugin
    pub async fn uninstall_plugin(
        &self,
        plugin_id: &str,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let _guard = self.install_lock.lock().await;
        self.unregister_plugin(plugin_id).await?;

        let installed = crate::entity::plugins::Entity::find()
            .filter(crate::entity::plugins::Column::PluginId.eq(plugin_id))
            .all(&*self.db)
            .await?;
        crate::entity::plugins::Entity::delete_many()
            .filter(crate::entity::plugins::Column::PluginId.eq(plugin_id))
            .exec(&*self.db)
            .await?;
        for plugin in installed {
            let version = &plugin.version;
            if let Err(e) = self.rpk_processor.uninstall_rpk(plugin_id, version).await {
                tracing::warn!("Could not delete {plugin_id} {version}: {e}");
            }
        }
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
            plugin.settings.clone(),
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

    /// The plugin that stores uploaded files, if one is enabled
    pub async fn media_store(&self) -> Option<LoadedPlugin> {
        let plugins = self.get_plugins_for_hook("store_media").await;
        // Always the same one, also after a restart
        plugins
            .into_iter()
            .min_by(|a, b| a.plugin_id.cmp(&b.plugin_id))
    }

    /// The plugin that stores uploaded files, if its settings are complete
    pub async fn ready_media_store(&self) -> Option<LoadedPlugin> {
        let plugin = self.media_store().await;
        plugin.filter(|p| p.settings.missing().is_empty())
    }

    /// Ask a plugin where to store a file
    pub async fn store_media(
        &self,
        plugin: &LoadedPlugin,
        upload: MediaUpload,
    ) -> anyhow::Result<MediaUpload> {
        const HOOK: &str = "store_media";
        let call = async {
            let (mut store, instance) = self.instantiate(plugin, HOOK).await?;
            let guest =
                store_media::GuestIndices::new(&plugin.component)?.load(&mut store, &instance)?;
            let upload = store.data_mut().table.push(upload)?;
            let result = guest
                .call_handle(&mut store, Resource::new_borrow(upload.rep()))
                .await?;
            anyhow::Ok(result.map(|()| store.data_mut().table.delete(upload)))
        };
        match with_timeout(call).await {
            Ok(Ok(upload)) => Ok(upload?),
            Ok(Err(reason)) => Err(anyhow::Error::msg(reason)),
            Err(e) => {
                tracing::error!("Plugin {} failed in {HOOK}: {e:#}", plugin.plugin_id);
                anyhow::bail!("The plugin {} crashed", plugin.plugin_id)
            }
        }
    }

    /// Ask a plugin how to delete a file that it stored
    pub async fn delete_media(
        &self,
        plugin: &LoadedPlugin,
        deletion: MediaDeletion,
    ) -> anyhow::Result<MediaDeletion> {
        const HOOK: &str = "delete_media";
        let call = async {
            let (mut store, instance) = self.instantiate(plugin, HOOK).await?;
            let guest =
                delete_media::GuestIndices::new(&plugin.component)?.load(&mut store, &instance)?;
            let deletion = store.data_mut().table.push(deletion)?;
            let result = guest
                .call_handle(&mut store, Resource::new_borrow(deletion.rep()))
                .await?;
            anyhow::Ok(result.map(|()| store.data_mut().table.delete(deletion)))
        };
        match with_timeout(call).await {
            Ok(Ok(deletion)) => Ok(deletion?),
            Ok(Err(reason)) => Err(anyhow::Error::msg(reason)),
            Err(e) => {
                tracing::error!("Plugin {} failed in {HOOK}: {e:#}", plugin.plugin_id);
                anyhow::bail!("The plugin {} crashed", plugin.plugin_id)
            }
        }
    }

    /// Plugins that people can sign in with, if their settings are complete
    pub async fn login_providers(&self) -> Vec<LoadedPlugin> {
        let mut plugins = self.get_plugins_for_hook("start_login").await;
        plugins.retain(|p| p.login_label.is_some() && p.settings.missing().is_empty());
        plugins.sort_by(|a, b| a.plugin_id.cmp(&b.plugin_id));
        plugins
    }

    /// Ask a plugin where to send someone who wants to sign in
    pub async fn start_login(
        &self,
        plugin: &LoadedPlugin,
        login: LoginStart,
    ) -> anyhow::Result<LoginStart> {
        const HOOK: &str = "start_login";
        let call = async {
            let (mut store, instance) = self.instantiate(plugin, HOOK).await?;
            let guest =
                start_login::GuestIndices::new(&plugin.component)?.load(&mut store, &instance)?;
            let login = store.data_mut().table.push(login)?;
            let result = guest
                .call_handle(&mut store, Resource::new_borrow(login.rep()))
                .await?;
            anyhow::Ok(result.map(|()| store.data_mut().table.delete(login)))
        };
        match with_timeout(call).await {
            Ok(Ok(login)) => Ok(login?),
            Ok(Err(reason)) => Err(anyhow::Error::msg(reason)),
            Err(e) => {
                tracing::error!("Plugin {} failed in {HOOK}: {e:#}", plugin.plugin_id);
                anyhow::bail!("The plugin {} crashed", plugin.plugin_id)
            }
        }
    }

    /// Ask a plugin whose account was used to sign in
    pub async fn finish_login(
        &self,
        plugin: &LoadedPlugin,
        login: LoginCallback,
    ) -> anyhow::Result<LoginCallback> {
        const HOOK: &str = "finish_login";
        let call = async {
            let (mut store, instance) = self.instantiate(plugin, HOOK).await?;
            let guest =
                finish_login::GuestIndices::new(&plugin.component)?.load(&mut store, &instance)?;
            let login = store.data_mut().table.push(login)?;
            let result = guest
                .call_handle(&mut store, Resource::new_borrow(login.rep()))
                .await?;
            anyhow::Ok(result.map(|()| store.data_mut().table.delete(login)))
        };
        match with_timeout(call).await {
            Ok(Ok(login)) => Ok(login?),
            Ok(Err(reason)) => Err(anyhow::Error::msg(reason)),
            Err(e) => {
                tracing::error!("Plugin {} failed in {HOOK}: {e:#}", plugin.plugin_id);
                anyhow::bail!("The plugin {} crashed", plugin.plugin_id)
            }
        }
    }

    /// Use changed settings from now on
    pub async fn apply_settings(&self, plugin_id: &str, settings: PluginSettings) {
        let settings = Arc::new(settings);
        for loaded in self.plugins.write().await.values_mut() {
            if loaded.plugin_id == plugin_id {
                loaded.settings = settings.clone();
            }
        }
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
                    .await?;
                Ok(())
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

    #[test]
    fn updates_never_gain_permissions_silently() {
        let set = |p: &[&str]| p.iter().map(|p| p.to_string()).collect::<HashSet<_>>();
        let declared = crate::dto::plugin::ManifestPermissions {
            required: vec!["post:write".into()],
            optional: vec!["ai:chat".into()],
        };
        let plan = |status: &str, granted: &[&str]| plan_update(status, &set(granted), &declared);
        assert_eq!(plan("enabled", &["post:write"]), ("enabled", set(&["post:write"])));
        assert_eq!(
            plan("enabled", &["post:write", "ai:chat", "ai:usage"]),
            ("enabled", set(&["post:write", "ai:chat"]))
        );
        assert_eq!(plan("enabled", &["ai:chat"]), ("pending_review", set(&["ai:chat"])));
        assert_eq!(plan("pending_review", &[]).0, "pending_review");
        assert_eq!(plan("disabled", &["post:write"]).0, "disabled");
    }

    /// Plugins compiled against past versions of the plugin API. Every one of
    /// them must keep working: see core/plugin-api-tests/README.md.
    const FIXTURES: &[(&str, &[u8])] = &[
        ("1.0", include_bytes!("../../plugin-api-tests/1.0.wasm")),
        ("1.1", include_bytes!("../../plugin-api-tests/1.1.wasm")),
        ("1.2", include_bytes!("../../plugin-api-tests/1.2.wasm")),
        ("1.3", include_bytes!("../../plugin-api-tests/1.3.wasm")),
    ];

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
            Arc::new(sea_orm::DatabaseConnection::default()),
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
                settings: Arc::default(),
                login_label: None,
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
            let family = families.iter().find(|f| f.name() == name);
            let value = family.unwrap().get_metric()[0].get_counter().value();
            assert_eq!(value, 14.0, "API {api}");
        }
    }

    #[tokio::test]
    async fn plugins_can_store_media() {
        use crate::plugin::settings::{PluginSettings, SettingDefinition};

        let definitions: Vec<SettingDefinition> = serde_json::from_value(serde_json::json!([
            { "name": "server", "label": "Server", "type": "url", "required": true },
        ]))
        .unwrap();
        for (api, wasm) in FIXTURES.iter().filter(|(api, _)| *api != "1.0") {
            let registry = registry_with("fixture.media", api, wasm).await;
            let hook = "store_media".to_string();
            let mut plugin = registry.get_plugin("fixture.media", "1.0.0").await.unwrap();
            plugin.registered_hooks = vec![hook];
            registry.unregister_plugin("fixture.media").await.unwrap();
            registry.register_plugin(&plugin).await.unwrap();
            assert!(registry.media_store().await.is_none(), "permission is needed");

            registry.unregister_plugin("fixture.media").await.unwrap();
            plugin.granted_permissions.insert("media:store".to_string());
            plugin.settings = Arc::new(PluginSettings::new(&definitions, None));
            registry.register_plugin(&plugin).await.unwrap();
            assert!(registry.media_store().await.is_some());
            assert!(registry.ready_media_store().await.is_none(), "no server yet");

            let values = serde_json::json!({ "server": "https://s3.example" });
            registry
                .apply_settings("fixture.media", PluginSettings::new(&definitions, Some(&values)))
                .await;
            let plugin = registry.ready_media_store().await.unwrap();
            let upload = MediaUpload {
                name: "a.png".to_string(),
                content_type: "image/png".to_string(),
                size: 7,
                ..Default::default()
            };
            let upload = registry.store_media(&plugin, upload).await.unwrap();
            assert_eq!(upload.url, "https://s3.example/put/a.png?7", "API {api}");
            assert_eq!(upload.headers["X-Type"], "image/png");
            assert_eq!(upload.public_url, "https://s3.example/a.png");

            if *api == "1.1" {
                continue;
            }
            let delete = async |name: &str| {
                let deletion = MediaDeletion { name: name.to_string(), ..Default::default() };
                registry.delete_media(&plugin, deletion).await
            };
            let deletion = delete("a.png").await.unwrap();
            assert_eq!(deletion.url, "https://s3.example/delete/a.png", "API {api}");
            assert_eq!(deletion.headers["X-Delete"], "yes");
            let refused = delete("keep.png").await.unwrap_err();
            assert_eq!(refused.to_string(), "this file is kept");
        }
    }

    #[tokio::test]
    async fn people_can_sign_in_with_plugins() {
        use crate::plugin::settings::{PluginSettings, SettingDefinition};
        use axum::{http::HeaderMap, routing::post};

        // Takes the place of the other site
        let token = async |headers: HeaderMap, body: String| {
            assert_eq!(headers["x-nonce"], "nonce");
            assert_eq!(headers.get_all("x-nonce").iter().count(), 1);
            assert_eq!(body, "code
https://blog.example/callback
verifier");
            ([("x-subject", "42")], "Jane Doe")
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        let app = axum::Router::new().route("/token", post(token));
        tokio::spawn(async move { axum::serve(listener, app).await });

        let definitions: Vec<SettingDefinition> = serde_json::from_value(serde_json::json!([
            { "name": "server", "label": "Server", "type": "url", "required": true },
        ]))
        .unwrap();
        let values = serde_json::json!({ "server": server });
        let old = ["1.0", "1.1", "1.2"];
        for (api, wasm) in FIXTURES.iter().filter(|(api, _)| !old.contains(api)) {
            let registry = registry_with("fixture.login", api, wasm).await;
            let mut plugin = registry.get_plugin("fixture.login", "1.0.0").await.unwrap();
            registry.unregister_plugin("fixture.login").await.unwrap();
            plugin.registered_hooks = ["start_login", "finish_login"].map(String::from).into();
            plugin.login_label = Some("Fixture".to_string());
            plugin.settings = Arc::new(PluginSettings::new(&definitions, Some(&values)));
            registry.register_plugin(&plugin).await.unwrap();
            assert!(registry.login_providers().await.is_empty(), "permission is needed");

            registry.unregister_plugin("fixture.login").await.unwrap();
            plugin.granted_permissions.insert("user:login".to_string());
            registry.register_plugin(&plugin).await.unwrap();
            assert_eq!(registry.login_providers().await.len(), 1);
            registry
                .apply_settings("fixture.login", PluginSettings::new(&definitions, None))
                .await;
            assert!(registry.login_providers().await.is_empty(), "no server yet");

            let start = LoginStart {
                redirect_uri: "https://blog.example/callback".to_string(),
                state: "state".to_string(),
                nonce: "nonce".to_string(),
                code_challenge: "challenge".to_string(),
                ..Default::default()
            };
            let start = registry.start_login(&plugin, start).await.unwrap();
            assert_eq!(
                start.url,
                server.clone()
                    + "/authorize?redirect_uri=https://blog.example/callback"
                    + "&state=state&nonce=nonce&code_challenge=challenge"
            );

            let finish = async |plugin: &LoadedPlugin| {
                let callback = LoginCallback {
                    code: "code".to_string(),
                    redirect_uri: "https://blog.example/callback".to_string(),
                    nonce: "nonce".to_string(),
                    code_verifier: "verifier".to_string(),
                    ..Default::default()
                };
                registry.finish_login(plugin, callback).await
            };
            let error = finish(&plugin).await.unwrap_err().to_string();
            assert!(error.contains("may not send requests"), "{error}");

            plugin.granted_permissions.insert("http:settings".to_string());
            let account = finish(&plugin).await.unwrap().account;
            assert_eq!(account.subject, "42", "API {api}");
            assert_eq!(account.email, "jane@example.com");
            assert!(account.email_verified);
            assert_eq!(account.name, "Jane Doe");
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
