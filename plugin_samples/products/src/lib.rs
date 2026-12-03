wit_bindgen::generate!({
    path: "wit",
    // Export only the hooks this plugin handles
    inline: r#"
        package example:products;

        world plugin {
            include rustpress:plugin/imports@1.0.0;
            export rustpress:plugin/filter-post-published@1.0.0;
        }
    "#,
    world: "example:products/plugin",
    generate_all,
});

mod logger;

use crate::exports::rustpress::plugin::filter_post_published::{Guest, PostDraft};
use serde_json::Value;

struct Products;

/// The server checks field types. This adds rules specific to products.
impl Guest for Products {
    fn handle(post: &PostDraft) -> Result<(), String> {
        logger::init();
        if post.content_type() != "product" {
            return Ok(());
        }

        let price = field(post, "price").as_f64().unwrap_or_default();
        if price <= 0.0 {
            return Err("The price must be greater than zero".to_string());
        }
        // Store whole cents
        let rounded = (price * 100.0).round() / 100.0;
        post.set_field("price", Some(&rounded.to_string()))
            .map_err(|e| e.message)?;

        let link = field(post, "payment_link");
        if link.as_str().is_some_and(|link| !link.starts_with("https://")) {
            return Err("The payment link must start with https://".to_string());
        }
        log::info!("Publishing product {:?}", post.title());
        Ok(())
    }
}

fn field(post: &PostDraft, name: &str) -> Value {
    post.get_field(name)
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

export!(Products);
