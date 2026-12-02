//! Plugin system implementation

pub mod engine;
pub mod hook_registry;
pub mod host;
pub mod loaded_plugin;
pub mod registry;
pub mod types;

use std::sync::Arc;

use wasmtime::{StoreLimits, StoreLimitsBuilder};
use wasmtime_wasi::{ResourceTable, WasiCtx};

use crate::{ai::AiService, plugin::registry::PluginRegistry};

wasmtime::component::bindgen!({
    world: "plugin-world",
    path: "../wit",
    imports: { default: async | trappable },
    exports: { default: async },
});

/// Maximum size of a plugin's linear memory.
const MAX_MEMORY_BYTES: usize = 64 * 1024 * 1024;

pub struct PluginHostState {
    limits: StoreLimits,
    /// Hook this invocation is handling
    hook: String,
    ctx: WasiCtx,
    table: ResourceTable,
    plugin_id: String,
    granted_permissions: std::collections::HashSet<String>,
    db: Arc<sea_orm::DatabaseConnection>,
    plugin_registry: Arc<PluginRegistry>,
    ai_service: Option<Arc<AiService>>,
}

impl PluginHostState {
    /// Create a new plugin host state
    pub fn new(
        plugin_id: String,
        hook: String,
        granted_permissions: std::collections::HashSet<String>,
        db: Arc<sea_orm::DatabaseConnection>,
        plugin_registry: &PluginRegistry,
        ai_service: Option<Arc<AiService>>,
    ) -> Self {
        let ctx = wasmtime_wasi::WasiCtxBuilder::new()
            .inherit_stderr()
            .inherit_stdout()
            .build();
        let table = ResourceTable::new();

        Self {
            limits: plugin_limits(),
            hook,
            ctx,
            table,
            plugin_id,
            granted_permissions,
            db,
            plugin_registry: Arc::new(plugin_registry.clone()),
            ai_service,
        }
    }

    pub fn get_plugin_registry(&self) -> Arc<crate::plugin::registry::PluginRegistry> {
        self.plugin_registry.clone()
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

/// Check that every hook exists and that the manifest declares the permission
/// it needs, so a plugin cannot receive data it never asked for.
pub fn validate_plugin_hooks(
    manifest: &crate::dto::plugin::PluginManifest,
) -> Result<(), hook_registry::HookValidationError> {
    use hook_registry::{HookRegistry, HookValidationError};

    let declared = &manifest.permissions;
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
