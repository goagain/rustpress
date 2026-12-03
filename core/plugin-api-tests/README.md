# Plugin API compatibility tests

`<version>.wasm` is a plugin compiled against that version of the plugin API. `cargo test` loads every one of them on the current server and checks that it still works.

Sites with RustPress are running, so **never rebuild or delete a fixture of a released version.** If a test fails after a change in `/wit`, the change breaks existing plugins. See the rules in [`/wit/world.wit`](../../wit/world.wit).

When releasing a new minor version, for example 1.3:

1. Copy `1.2/` to `1.3/`, replace its `wit/` with the current files, and change the versions in `src/lib.rs`.
2. Use every new function, then build it:

   ```bash
   cd core/plugin-api-tests/1.3
   cargo build --release --target wasm32-wasip2
   cp target/wasm32-wasip2/release/fixture.wasm ../1.3.wasm
   ```

3. Add it to the tests in `core/src/plugin/registry.rs`.

After any change in `/wit`, also replace `rustpress-cli/wit` with a copy of it. `cargo test` checks this.
