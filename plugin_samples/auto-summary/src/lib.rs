wit_bindgen::generate!({
    path: "wit",
    // Export only the hooks this plugin handles
    inline: r#"
        package example:auto-summary;

        world plugin {
            include rustpress:plugin/imports@1.0.0;
            export rustpress:plugin/filter-post-published@1.0.0;
        }
    "#,
    world: "example:auto-summary/plugin",
    generate_all,
});

mod logger;

use crate::exports::rustpress::plugin::filter_post_published::{Guest, PostDraft};
use crate::rustpress::plugin::ai::ChatRequest;
use crate::rustpress::plugin::posts::list_categories;

const SUMMARY_PROMPT: &str = "You write summaries of blog posts. \
    Summarize the post in less than 50 words, in the language of the post. \
    Return only the summary.";

const CATEGORY_PROMPT: &str = "You choose categories for blog posts. \
    Answer with a single word or short phrase in the language of the post. \
    Prefer one of the existing categories if it fits. Return only the category.";

struct AutoSummary;

/// Fills in a missing description and category
impl Guest for AutoSummary {
    fn handle(post: &PostDraft) -> Result<(), String> {
        logger::init();
        let text = format!("Title: {}\n\nContent: {}", post.title(), post.content());

        if is_empty(post.description()) {
            post.set_description(Some(&ask(SUMMARY_PROMPT, &text)?));
        }
        if is_empty(post.category()) {
            // Existing categories only improve the answer
            let existing = list_categories().unwrap_or_else(|e| {
                log::warn!("Could not list categories: {}", e.message);
                Vec::new()
            });
            let prompt = format!(
                "{CATEGORY_PROMPT} Existing categories, most used first: {}",
                existing.join(", ")
            );
            post.set_category(Some(&ask(&prompt, &text)?));
        }
        Ok(())
    }
}

fn is_empty(value: Option<String>) -> bool {
    value.is_none_or(|v| v.trim().is_empty())
}

fn ask(system: &str, user: &str) -> Result<String, String> {
    let request = ChatRequest::new();
    request.add_message("system", system);
    request.add_message("user", user);
    let response = request
        .send()
        .map_err(|e| format!("AI request failed: {}", e.message))?;
    let answer = response.content().trim().to_string();
    if answer.is_empty() {
        return Err("The AI returned an empty answer".to_string());
    }
    Ok(answer)
}

export!(AutoSummary);
