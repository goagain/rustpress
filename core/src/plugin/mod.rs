//! Plugin system implementation
//!
//! The interface between the server and plugins is defined in `wit/`. Read the
//! compatibility rules in `wit/world.wit` before changing it.

pub mod engine;
pub mod hook_registry;
pub mod host;
pub mod loaded_plugin;
pub mod registry;
pub mod settings;

use std::collections::HashSet;
use std::sync::Arc;

use wasmtime::{StoreLimits, StoreLimitsBuilder};
use wasmtime_wasi::{ResourceTable, WasiCtx};

use crate::ai::AiService;
use crate::dto::plugin::PluginManifest;
use crate::plugin::registry::PluginRegistry;

wasmtime::component::bindgen!({
    world: "plugin-host",
    path: "../wit",
    imports: { default: async | trappable },
    exports: { default: async },
    with: {
        "rustpress:plugin/posts.post-draft": crate::dto::CreatePostRequest,
        "rustpress:plugin/ai.chat-request": crate::dto::ChatCompletionRequest,
        "rustpress:plugin/ai.chat-response": crate::dto::ChatCompletionResponse,
        "rustpress:plugin/ai.token-usage": TokenUsage,
        "rustpress:plugin/media.media-upload": crate::media::MediaUpload,
        "rustpress:plugin/media.media-deletion": crate::media::MediaDeletion,
        "rustpress:plugin/http.request": host::http::HttpRequest,
        "rustpress:plugin/http.response": host::http::HttpResponse,
        "rustpress:plugin/login.login-start": crate::login::LoginStart,
        "rustpress:plugin/login.login-callback": crate::login::LoginCallback,
    },
});

/// Plugin API provided by this server. Must match the version in `wit/world.wit`.
pub const API_VERSION: (u32, u32) = (1, 3);

/// Maximum size of a plugin's linear memory.
const MAX_MEMORY_BYTES: usize = 64 * 1024 * 1024;

/// Maximum number of host objects a plugin can hold at once.
const MAX_RESOURCES: usize = 100;

/// One completed AI call, passed to `action_ai_token_used`
#[derive(Debug, Clone)]
pub struct TokenUsage {
    pub plugin_id: String,
    pub model: String,
    pub operation: String,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
}

pub struct PluginHostState {
    limits: StoreLimits,
    /// Hook this invocation is handling
    hook: String,
    ctx: WasiCtx,
    table: ResourceTable,
    plugin_id: String,
    granted_permissions: HashSet<String>,
    settings: Arc<settings::PluginSettings>,
    db: Arc<sea_orm::DatabaseConnection>,
    plugin_registry: Arc<PluginRegistry>,
    ai_service: Option<Arc<AiService>>,
}

impl PluginHostState {
    /// Create a new plugin host state
    pub fn new(
        plugin_id: String,
        hook: String,
        granted_permissions: HashSet<String>,
        settings: Arc<settings::PluginSettings>,
        db: Arc<sea_orm::DatabaseConnection>,
        plugin_registry: &PluginRegistry,
        ai_service: Option<Arc<AiService>>,
    ) -> Self {
        let mut table = ResourceTable::new();
        table.set_max_capacity(MAX_RESOURCES);

        Self {
            limits: plugin_limits(),
            hook,
            ctx: wasmtime_wasi::WasiCtxBuilder::new()
                .inherit_stderr()
                .inherit_stdout()
                .build(),
            table,
            plugin_id,
            granted_permissions,
            settings,
            db,
            plugin_registry: Arc::new(plugin_registry.clone()),
            ai_service,
        }
    }

    /// Check a permission, describing the problem for the plugin if it is missing
    fn require(&self, permission: &str) -> Result<(), rustpress::plugin::types::Error> {
        if self.granted_permissions.contains(permission) {
            Ok(())
        } else {
            Err(host::error(
                "permission-denied",
                format!(
                    "Plugin '{}' does not have the '{permission}' permission",
                    self.plugin_id
                ),
            ))
        }
    }
}

impl wasmtime_wasi::WasiView for PluginHostState {
    fn ctx(&mut self) -> wasmtime_wasi::WasiCtxView<'_> {
        wasmtime_wasi::WasiCtxView {
            ctx: &mut self.ctx,
            table: &mut self.table,
        }
    }
}

fn plugin_limits() -> StoreLimits {
    StoreLimitsBuilder::new()
        .memory_size(MAX_MEMORY_BYTES)
        .memories(4)
        .instances(64)
        .tables(64)
        .table_elements(100_000)
        .build()
}

/// Check that this server provides the API version a plugin or theme was made
/// for. `what` is "plugin" or "theme".
pub fn check_api(what: &str, api: &str, provided: (u32, u32)) -> Result<(), String> {
    let (major, minor) = provided;
    let parsed = api
        .split_once('.')
        .and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)));
    match parsed {
        None => Err(format!("Invalid {what} API version {api:?}")),
        Some((m, n)) if m > major || (m == major && n > minor) => Err(format!(
            "This {what} needs {what} API {api}, but this server provides {major}.{minor}. \
             Update RustPress to use it"
        )),
        Some((m, _)) if m < major => Err(format!(
            "This {what} was made for {what} API {api}, which this server no longer supports"
        )),
        Some(_) => Ok(()),
    }
}

pub fn check_api_version(manifest: &PluginManifest) -> Result<(), String> {
    check_api("plugin", &manifest.plugin.api, API_VERSION)
}

/// Check that every hook exists and that the manifest declares the permission
/// it needs, so a plugin cannot receive data it never asked for.
pub fn validate_plugin_hooks(
    manifest: &PluginManifest,
) -> Result<(), hook_registry::HookValidationError> {
    use hook_registry::{HookRegistry, HookValidationError};

    let declared = &manifest.permissions;
    for permission in declared.required.iter().chain(&declared.optional) {
        host::http::check_permission(permission).map_err(HookValidationError::InvalidManifest)?;
    }
    crate::login::check_manifest(manifest).map_err(HookValidationError::InvalidManifest)?;
    for hook in &manifest.plugin.hooks {
        let def = HookRegistry::get_hook_def(hook)
            .ok_or_else(|| HookValidationError::UnknownHook(hook.clone()))?;
        if let Some(required) = def.required_perm
            && !declared.required.iter().any(|p| p == required)
            && !declared.optional.iter().any(|p| p == required)
        {
            return Err(HookValidationError::PluginSecurityViolation {
                plugin_id: manifest.package.id.clone(),
                hook: hook.clone(),
                required: required.to_string(),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(api: &str) -> Result<(), String> {
        check_api("plugin", api, API_VERSION)
    }

    #[test]
    fn api_version_matches_the_wit_package() {
        let (major, minor) = API_VERSION;
        let package = format!("package rustpress:plugin@{major}.{minor}.");
        assert!(include_str!("../../../wit/world.wit").contains(&package));
    }

    #[test]
    fn incompatible_api_versions_are_explained() {
        let (major, minor) = API_VERSION;
        assert!(check(&format!("{major}.0")).is_ok());
        assert!(check(&format!("{major}.{minor}")).is_ok());
        let newer = check(&format!("{major}.{}", minor + 1)).unwrap_err();
        assert!(newer.contains("Update RustPress"), "{newer}");
        assert!(check(&format!("{}.0", major + 1)).is_err());
        assert!(check("0.9").unwrap_err().contains("no longer"));
        assert!(check("latest").is_err());
    }
}
