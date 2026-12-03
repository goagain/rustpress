wit_bindgen::generate!({
    path: "wit",
    // Export only the hooks this plugin handles
    inline: r#"
        package example:ai-metrics;

        world plugin {
            include rustpress:plugin/imports@1.0.0;
            export rustpress:plugin/action-ai-token-used@1.0.0;
        }
    "#,
    world: "example:ai-metrics/plugin",
    generate_all,
});

mod logger;

use crate::exports::rustpress::plugin::action_ai_token_used::{Guest, TokenUsage};
use crate::rustpress::plugin::metrics::counter_add;

struct AiMetrics;

/// Publishes token usage as Prometheus counters
impl Guest for AiMetrics {
    fn handle(usage: &TokenUsage) {
        logger::init();
        let labels = [
            ("plugin_id".to_string(), usage.plugin_id()),
            ("model".to_string(), usage.model()),
            ("operation".to_string(), usage.operation()),
        ];
        for (name, tokens) in [
            ("ai_tokens_total", usage.total_tokens()),
            ("ai_prompt_tokens_total", usage.prompt_tokens()),
            ("ai_completion_tokens_total", usage.completion_tokens()),
        ] {
            if let Err(e) = counter_add(name, tokens as f64, &labels) {
                log::error!("{}", e.message);
            }
        }
    }
}

export!(AiMetrics);
