//! Uses every function of plugin API 1.3. See ../README.md before changing this.

wit_bindgen::generate!({
    path: "wit",
    // Export only the hooks this plugin handles
    inline: r#"
        package example:fixture;

        world plugin {
            include rustpress:plugin/imports@1.3.0;
            export rustpress:plugin/filter-post-published@1.3.0;
            export rustpress:plugin/action-ai-token-used@1.3.0;
            export rustpress:plugin/store-media@1.3.0;
            export rustpress:plugin/delete-media@1.3.0;
            export rustpress:plugin/start-login@1.3.0;
            export rustpress:plugin/finish-login@1.3.0;
        }
    "#,
    world: "example:fixture/plugin",
    generate_all,
});

use exports::rustpress::plugin::{
    action_ai_token_used, delete_media, filter_post_published, finish_login, start_login,
    store_media,
};
use rustpress::plugin::ai::{self, ChatRequest, ChatResponse, TokenUsage};
use rustpress::plugin::http::Request;
use rustpress::plugin::logger::{Level, log};
use rustpress::plugin::login::{LoginCallback, LoginStart};
use rustpress::plugin::posts::{self, PostDraft};
use rustpress::plugin::media::{MediaDeletion, MediaUpload};
use rustpress::plugin::{metrics, permissions, settings};

struct Fixture;

impl filter_post_published::Guest for Fixture {
    fn handle(post: &PostDraft) -> Result<(), String> {
        for level in [Level::Trace, Level::Debug, Level::Info, Level::Warn, Level::Error] {
            log(level, "fixture");
        }
        if post.title() == "reject" {
            return Err("rejected by fixture".to_string());
        }

        let categories = match posts::list_categories() {
            Ok(names) => names.join(","),
            Err(e) => e.code,
        };
        let models = match ai::list_models() {
            Ok(names) => names.join(","),
            Err(e) => e.code,
        };
        let request = ChatRequest::new();
        request.add_message("user", "hello");
        request.set_model("model");
        request.set_max_tokens(10);
        let chat = match request.send() {
            Ok(response) => describe(&response),
            Err(e) => e.code,
        };
        let report = format!(
            "author={} write={} chat={} categories={categories} models={models} send={chat} type={}",
            post.author_id(),
            permissions::granted("post:write"),
            permissions::granted("ai:chat"),
            post.content_type(),
        );

        post.set_title(&format!("{}!", post.title()));
        post.set_content(&format!("{}\n{report}", post.content()));
        post.set_category(Some(&post.category().unwrap_or("none".to_string())));
        if post.set_field("stars", Some("not json")).is_ok() {
            return Err("invalid JSON was accepted".to_string());
        }
        post.set_field("copy", post.get_field("stars").as_deref()).map_err(|e| e.message)?;
        post.set_field("old", None).map_err(|e| e.message)?;
        post.set_description(post.description().map(|d| d.to_uppercase()).as_deref());
        Ok(())
    }
}

fn describe(response: &ChatResponse) -> String {
    format!(
        "{} {} {} {} {} {}",
        response.content(),
        response.model(),
        response.finish_reason(),
        response.prompt_tokens(),
        response.completion_tokens(),
        response.total_tokens()
    )
}

impl action_ai_token_used::Guest for Fixture {
    fn handle(usage: &TokenUsage) {
        let labels = [
            ("plugin".to_string(), usage.plugin_id()),
            ("model".to_string(), usage.model()),
            ("operation".to_string(), usage.operation()),
        ];
        let tokens = usage.prompt_tokens() + usage.completion_tokens();
        metrics::counter_add("tokens_total", tokens as f64, &labels).unwrap();
        metrics::gauge_set("last_total", usage.total_tokens() as f64, &labels).unwrap();
        metrics::histogram_observe("tokens", tokens as f64, &labels).unwrap();
    }
}

impl store_media::Guest for Fixture {
    fn handle(upload: &MediaUpload) -> Result<(), String> {
        if settings::get("missing").is_some() {
            return Err("a missing setting has a value".to_string());
        }
        let server = settings::get("server").ok_or("no server")?;
        upload.set_url(&format!("{server}/put/{}?{}", upload.name(), upload.size()));
        upload.set_header("X-Type", &upload.content_type());
        upload.set_public_url(&format!("{server}/{}", upload.name()));
        Ok(())
    }
}

impl delete_media::Guest for Fixture {
    fn handle(deletion: &MediaDeletion) -> Result<(), String> {
        let server = settings::get("server").ok_or("no server")?;
        if deletion.name() == "keep.png" {
            return Err("this file is kept".to_string());
        }
        deletion.set_url(&format!("{server}/delete/{}", deletion.name()));
        deletion.set_header("X-Delete", "yes");
        Ok(())
    }
}

impl start_login::Guest for Fixture {
    fn handle(login: &LoginStart) -> Result<(), String> {
        let server = settings::get("server").ok_or("no server")?;
        login.set_url(&format!(
            "{server}/authorize?redirect_uri={}&state={}&nonce={}&code_challenge={}",
            login.redirect_uri(),
            login.state(),
            login.nonce(),
            login.code_challenge()
        ));
        Ok(())
    }
}

impl finish_login::Guest for Fixture {
    fn handle(login: &LoginCallback) -> Result<(), String> {
        let refused = Request::new("GET", "https://other.example/").send();
        if refused.err().map(|e| e.code).as_deref() != Some("permission-denied") {
            return Err("a request to another server was allowed".to_string());
        }

        let server = settings::get("server").ok_or("no server")?;
        let request = Request::new("POST", &format!("{server}/token"));
        request.set_header("X-Nonce", "replaced");
        request.set_header("x-nonce", &login.nonce());
        let body = [login.code(), login.redirect_uri(), login.code_verifier()].join("
");
        request.set_body(body.as_bytes());
        let response = request.send().map_err(|e| e.message)?;
        if response.status() != 200 || response.header("x-missing").is_some() {
            return Err(format!("status {}", response.status()));
        }
        login.set_subject(&response.header("X-Subject").ok_or("no subject")?);
        login.set_email("jane@example.com", true);
        login.set_name(&String::from_utf8(response.body()).map_err(|e| e.to_string())?);
        Ok(())
    }
}

export!(Fixture);
