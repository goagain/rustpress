use std::time::Duration;

use super::PluginHostState;
use super::exports::rustpress::plugin::{
    action_ai_token_used, delete_media, filter_post_published, finish_login, start_login,
    store_media,
};
use crate::dto::plugin::PluginManifest;
use anyhow::Context;
use wasmtime::component::{Component, InstancePre, Linker};
use wasmtime::{Config, Engine, Store};

/// CPU budget for one hook call, in wasm instructions (roughly seconds).
const CALL_FUEL: u64 = 5_000_000_000;

/// How often a running plugin yields to the async runtime.
const FUEL_YIELD_INTERVAL: u64 = 10_000_000;

/// Wall-clock limit for one hook call, including AI requests.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(120);

/// A plugin that is linked to the host functions and ready to instantiate
pub type CompiledPlugin = InstancePre<PluginHostState>;

/// Interface that implements a hook, without its version:
/// `filter_post_published` is `rustpress:plugin/filter-post-published`
fn hook_interface(hook: &str) -> String {
    format!("rustpress:plugin/{}", hook.replace('_', "-"))
}

pub struct PluginEngine {
    engine: Engine,
    linker: Linker<super::PluginHostState>,
}

impl PluginEngine {
    pub fn new() -> anyhow::Result<Self> {
        // 1. initialize Engine (very expensive operation)
        let mut config = Config::new();
        config.wasm_component_model(true); // enable component model
        config.consume_fuel(true); // bound CPU time per call
        let engine = Engine::new(&config)?;

        // 2. initialize Linker (define which functions the Host provides)
        let mut linker = Linker::<super::PluginHostState>::new(&engine);

        // 🔥 critical: add WASI standard interface
        // 🔥 critical: add your own Host interface (logger, db, etc.)
        // so that WASM can import them
        wasmtime_wasi::p2::add_to_linker_async(&mut linker)?;
        super::PluginHost::add_to_linker::<_, wasmtime::component::HasSelf<_>>(
            &mut linker,
            |state: &mut super::PluginHostState| state,
        )?;
        Ok(Self { engine, linker })
    }

    /// Create a store that enforces the CPU and memory limits
    pub fn new_store(
        &self,
        state: super::PluginHostState,
    ) -> anyhow::Result<Store<super::PluginHostState>> {
        let mut store = Store::new(&self.engine, state);
        store.limiter(|state| &mut state.limits);
        limit_cpu(&mut store, CALL_FUEL)?;
        Ok(store)
    }

    /// Compile a plugin and check it against the plugin API: everything it
    /// imports must exist, and it must implement the hooks it declares. Hooks
    /// it does not declare are optional. This is CPU-heavy.
    pub fn compile(&self, manifest: &PluginManifest, wasm: &[u8]) -> anyhow::Result<CompiledPlugin> {
        super::check_api_version(manifest).map_err(anyhow::Error::msg)?;
        let component = Component::from_binary(&self.engine, wasm)
            .map_err(anyhow::Error::from)
            .context("plugin.wasm is not a valid WebAssembly component")?;

        let component_type = component.component_type();
        for hook in &manifest.plugin.hooks {
            let interface = hook_interface(hook);
            anyhow::ensure!(
                component_type
                    .exports(&self.engine)
                    .any(|(name, _)| name.split('@').next() == Some(&interface)),
                "The manifest declares the hook '{hook}', but the plugin does not export {interface}"
            );
        }

        let plugin = self
            .linker
            .instantiate_pre(&component)
            .map_err(anyhow::Error::from)
            .context("The plugin does not match the plugin API of this server")?;
        for hook in &manifest.plugin.hooks {
            match hook.as_str() {
                "filter_post_published" => {
                    filter_post_published::GuestIndices::new(&plugin).map(drop)
                }
                "action_ai_token_used" => {
                    action_ai_token_used::GuestIndices::new(&plugin).map(drop)
                }
                "store_media" => store_media::GuestIndices::new(&plugin).map(drop),
                "delete_media" => delete_media::GuestIndices::new(&plugin).map(drop),
                "start_login" => start_login::GuestIndices::new(&plugin).map(drop),
                "finish_login" => finish_login::GuestIndices::new(&plugin).map(drop),
                other => anyhow::bail!("Unknown hook: {other}"),
            }
            .map_err(anyhow::Error::from)
            .with_context(|| format!("The plugin implements the hook '{hook}' incorrectly"))?;
        }
        Ok(plugin)
    }
}

fn limit_cpu<T>(store: &mut Store<T>, fuel: u64) -> anyhow::Result<()> {
    store.set_fuel(fuel)?;
    store.fuel_async_yield_interval(Some(FUEL_YIELD_INTERVAL))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wasmtime::{Instance, Module};

    async fn call(wat: &str, fuel: u64) -> anyhow::Result<i32> {
        let plugin_engine = PluginEngine::new()?;
        let engine = &plugin_engine.engine;
        let mut store = Store::new(engine, super::super::plugin_limits());
        store.limiter(|limits| limits);
        limit_cpu(&mut store, fuel)?;
        let module = Module::new(engine, wat)?;
        let instance = Instance::new_async(&mut store, &module, &[]).await?;
        let run = instance.get_typed_func::<(), i32>(&mut store, "run")?;
        Ok(run.call_async(&mut store, ()).await?)
    }

    #[tokio::test]
    async fn infinite_loop_is_stopped() {
        let wat = r#"(module (func (export "run") (result i32) (loop (br 0)) i32.const 0))"#;
        let err = call(wat, 50_000_000).await.unwrap_err();
        assert_eq!(
            err.downcast_ref::<wasmtime::Trap>(),
            Some(&wasmtime::Trap::OutOfFuel)
        );
    }

    #[tokio::test]
    async fn infinite_loop_does_not_block_the_runtime() {
        let wat = r#"(module (func (export "run") (result i32) (loop (br 0)) i32.const 0))"#;
        let result = tokio::time::timeout(Duration::from_millis(200), call(wat, u64::MAX)).await;
        assert!(result.is_err(), "timeout must be able to interrupt a plugin");
    }

    #[tokio::test]
    async fn memory_growth_is_limited() {
        // 2000 pages = 125 MiB, above the limit; memory.grow returns -1.
        let wat = r#"(module (memory 1)
            (func (export "run") (result i32) (memory.grow (i32.const 2000))))"#;
        assert_eq!(call(wat, 50_000_000).await.unwrap(), -1);
    }
}
