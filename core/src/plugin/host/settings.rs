//! Settings of the plugin

use crate::plugin::PluginHostState;
use crate::plugin::rustpress::plugin::settings::Host;

impl Host for PluginHostState {
    async fn get(&mut self, name: String) -> wasmtime::Result<Option<String>> {
        Ok(self.settings.get(&name).cloned())
    }
}
