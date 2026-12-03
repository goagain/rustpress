//! Permission checks for plugins

use crate::plugin::PluginHostState;
use crate::plugin::rustpress::plugin::permissions::Host;

impl Host for PluginHostState {
    async fn granted(&mut self, permission: String) -> wasmtime::Result<bool> {
        Ok(self.granted_permissions.contains(&permission))
    }
}
