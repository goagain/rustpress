# auto-summary

A RustPress plugin.

## Build

```bash
rustup target add wasm32-wasip2
cargo rustpress plugin pack --release
```

Then upload `auto-summary.rpk` under **Admin > Plugins** and enable it.

## Plugin API

The interface is in `wit/`. A plugin keeps working on every later 1.x release of the plugin API.

To use functions from a newer API version, run `cargo rustpress plugin update` and change the version numbers in `src/lib.rs`. The plugin then needs a server with at least that version.
