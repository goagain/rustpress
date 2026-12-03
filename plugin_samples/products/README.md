# products

Adds a "Product" content type for a small catalog that sells through payment links, and checks products before they are published.

## Build

```bash
rustup target add wasm32-wasip2
cargo rustpress plugin pack --release
```

Then upload `products.rpk` under **Admin > Plugins** and enable it.

## Plugin API

The interface is in `wit/`. A plugin keeps working on every later 1.x release of the plugin API.

To use functions from a newer API version, run `cargo rustpress plugin update` and change the version numbers in `src/lib.rs`. The plugin then needs a server with at least that version.
