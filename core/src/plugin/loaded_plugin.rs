use super::settings::PluginSettings;
use std::collections::HashSet;
use std::sync::Arc;

/// A compiled plugin that has been checked against the plugin API
#[derive(Clone)]
pub struct LoadedPlugin {
    pub plugin_id: String,
    pub version: String,
    pub registered_hooks: Vec<String>,
    pub component: super::engine::CompiledPlugin,
    pub granted_permissions: HashSet<String>,
    pub settings: Arc<PluginSettings>,
    /// Name of the other site, if people can sign in with this plugin
    pub login_label: Option<String>,
}
