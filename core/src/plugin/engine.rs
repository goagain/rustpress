use std::time::Duration;

use wasmtime::component::Linker;
use wasmtime::{Config, Engine, Store};

/// CPU budget for one hook call, in wasm instructions (roughly seconds).
const CALL_FUEL: u64 = 5_000_000_000;

/// How often a running plugin yields to the async runtime.
const FUEL_YIELD_INTERVAL: u64 = 10_000_000;

/// Wall-clock limit for one hook call, including AI requests.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(120);

pub struct PluginEngine {
    engine: Engine,
    linker: Linker<super::PluginHostState>,
}

impl PluginEngine {
    pub fn new() -> anyhow::Result<Self> {
        // 1. initialize Engine (very expensive operation)
        let mut config = Config::new();
        config.wasm_component_model(true); // enable component model
        config.async_support(true); // enable async support
        config.consume_fuel(true); // bound CPU time per call
        let engine = Engine::new(&config)?;

        // 2. initialize Linker (define which functions the Host provides)
        let mut linker = Linker::<super::PluginHostState>::new(&engine);

        // 🔥 critical: add WASI standard interface
        // 🔥 critical: add your own Host interface (logger, db, etc.)
        // so that WASM can import them
        wasmtime_wasi::p2::add_to_linker_async(&mut linker)?;
        super::PluginWorld::add_to_linker::<_, wasmtime::component::HasSelf<_>>(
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

    pub fn get_engine(&self) -> &Engine {
        &self.engine
    }

    pub fn get_linker(&self) -> Linker<super::PluginHostState> {
        self.linker.clone()
    }
}

fn limit_cpu<T>(store: &mut Store<T>, fuel: u64) -> anyhow::Result<()> {
    store.set_fuel(fuel)?;
    store.fuel_async_yield_interval(Some(FUEL_YIELD_INTERVAL))
}

#[cfg(test)]
mod tests {
    use super::*;
    use wasmtime::{Instance, Module};

    async fn call(wat: &str, fuel: u64) -> anyhow::Result<i32> {
        let plugin_engine = PluginEngine::new()?;
        let engine = plugin_engine.get_engine();
        let mut store = Store::new(engine, super::super::plugin_limits());
        store.limiter(|limits| limits);
        limit_cpu(&mut store, fuel)?;
        let module = Module::new(engine, wat)?;
        let instance = Instance::new_async(&mut store, &module, &[]).await?;
        let run = instance.get_typed_func::<(), i32>(&mut store, "run")?;
        run.call_async(&mut store, ()).await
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
