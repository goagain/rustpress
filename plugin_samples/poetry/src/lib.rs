wit_bindgen::generate!({
    path: "wit",
    // Export only the hooks this plugin handles
    inline: r#"
        package example:poetry;

        world plugin {
            include rustpress:plugin/imports@1.0.0;
            export rustpress:plugin/filter-post-published@1.0.0;
        }
    "#,
    world: "example:poetry/plugin",
    generate_all,
});

mod logger;

use crate::exports::rustpress::plugin::filter_post_published::{Guest, PostDraft};
use rand::seq::IndexedRandom;

struct Poetry;

/// Starts every new blog post with a line of a sonnet
impl Guest for Poetry {
    fn handle(post: &PostDraft) -> Result<(), String> {
        logger::init();
        if post.content_type() != "post" {
            return Ok(());
        }
        let line = SONNET_LINES
            .choose(&mut rand::rng())
            .ok_or("There are no lines to choose from")?;
        post.set_content(&format!("***{line}***<br><br>\n\n{}", post.content()));
        Ok(())
    }
}

static SONNET_LINES: &[&str] = &[
    "Shall I compare thee to a summer's day?",
    "Thou art more lovely and more temperate:",
    "Rough winds do shake the darling buds of May,",
    "And summer's lease hath all too short a date;",
    "Sometimes too hot the eye of heaven shines,",
    "And often is his gold complexion dimmed;",
    "And every fair from fair sometime declines,",
    "By chance or nature's changing course untrimmed;",
    "But thy eternal summer shall not fade,",
    "Nor lose possession of that fair thou ow'st;",
    "Nor shall death brag thou wander'st in his shade,",
    "When in eternal lines to time thou grow'st:",
    "So long as men can breathe or eyes can see,",
    "So long lives this, and this gives life to thee.",
];

export!(Poetry);
