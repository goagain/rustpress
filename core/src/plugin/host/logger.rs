//! Logging for plugins

use crate::plugin::PluginHostState;
use crate::plugin::rustpress::plugin::logger::{Host, Level};
use tracing::{debug, error, info, trace, warn};

impl Host for PluginHostState {
    async fn log(&mut self, level: Level, message: String) -> wasmtime::Result<()> {
        let id = &self.plugin_id;
        match level {
            Level::Trace => trace!(plugin_id = %id, "[{id}] {message}"),
            Level::Debug => debug!(plugin_id = %id, "[{id}] {message}"),
            Level::Info => info!(plugin_id = %id, "[{id}] {message}"),
            Level::Warn => warn!(plugin_id = %id, "[{id}] {message}"),
            Level::Error => error!(plugin_id = %id, "[{id}] {message}"),
        }
        Ok(())
    }
}
