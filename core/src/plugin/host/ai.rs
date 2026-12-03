//! AI functions for plugins

use super::error;
use crate::dto::{ChatCompletionRequest, ChatCompletionResponse, ChatMessage};
use crate::plugin::rustpress::plugin::ai::*;
use crate::plugin::rustpress::plugin::types::Error;
use crate::plugin::{PluginHostState, TokenUsage};
use wasmtime::Result;
use wasmtime::component::Resource;

/// Requests are held by the server, outside the plugin's memory limit
const MAX_REQUEST_BYTES: usize = 1024 * 1024;

impl Host for PluginHostState {
    async fn list_models(&mut self) -> Result<Result<Vec<String>, Error>> {
        if let Err(e) = self.require("ai:list_models") {
            return Ok(Err(e));
        }
        let Some(ai_service) = self.ai_service.clone() else {
            return Ok(Err(error("unavailable", "AI is not available")));
        };
        Ok(ai_service
            .list_models(&self.plugin_id)
            .await
            .map(|response| response.models.into_iter().map(|m| m.id).collect())
            .map_err(|e| error("failed", e)))
    }
}

impl HostChatRequest for PluginHostState {
    async fn new(&mut self) -> Result<Resource<ChatCompletionRequest>> {
        Ok(self.table.push(ChatCompletionRequest {
            model: None,
            messages: Vec::new(),
            max_tokens: None,
        })?)
    }

    async fn add_message(
        &mut self,
        this: Resource<ChatCompletionRequest>,
        role: String,
        content: String,
    ) -> Result<()> {
        let request = self.table.get_mut(&this)?;
        // Count each message too, so that many empty ones are also limited
        let size: usize = request
            .messages
            .iter()
            .map(|m| m.role.len() + m.content.len() + 64)
            .sum();
        wasmtime::ensure!(
            size + role.len() + content.len() <= MAX_REQUEST_BYTES,
            "AI request exceeds {MAX_REQUEST_BYTES} bytes"
        );
        request.messages.push(ChatMessage { role, content });
        Ok(())
    }

    async fn set_model(
        &mut self,
        this: Resource<ChatCompletionRequest>,
        model: String,
    ) -> Result<()> {
        wasmtime::ensure!(model.len() <= 256, "model name is too long");
        self.table.get_mut(&this)?.model = Some(model);
        Ok(())
    }

    async fn set_max_tokens(
        &mut self,
        this: Resource<ChatCompletionRequest>,
        value: u32,
    ) -> Result<()> {
        self.table.get_mut(&this)?.max_tokens = Some(value.into());
        Ok(())
    }

    async fn send(
        &mut self,
        this: Resource<ChatCompletionRequest>,
    ) -> Result<Result<Resource<ChatCompletionResponse>, Error>> {
        if let Err(e) = self.require("ai:chat") {
            return Ok(Err(e));
        }
        // Every AI call fires this hook, so allowing one here would recurse forever
        if self.hook == "action_ai_token_used" {
            return Ok(Err(error(
                "unavailable",
                "AI cannot be used while handling action_ai_token_used",
            )));
        }
        let Some(ai_service) = self.ai_service.clone() else {
            return Ok(Err(error("unavailable", "AI is not available")));
        };

        let request = self.table.get(&this)?.clone();
        match ai_service
            .chat_completion(&self.plugin_registry, &self.plugin_id, request)
            .await
        {
            Ok(response) => Ok(Ok(self.table.push(response)?)),
            Err(e) => Ok(Err(error("failed", e))),
        }
    }

    async fn drop(&mut self, this: Resource<ChatCompletionRequest>) -> Result<()> {
        self.table.delete(this)?;
        Ok(())
    }
}

/// Token counts come from the AI provider and should not be negative
fn count(tokens: i32) -> u64 {
    tokens.try_into().unwrap_or(0)
}

impl HostChatResponse for PluginHostState {
    async fn content(&mut self, this: Resource<ChatCompletionResponse>) -> Result<String> {
        let response = self.table.get(&this)?;
        Ok(response
            .choices
            .first()
            .map(|choice| choice.message.content.clone())
            .unwrap_or_default())
    }

    async fn model(&mut self, this: Resource<ChatCompletionResponse>) -> Result<String> {
        Ok(self.table.get(&this)?.model.clone())
    }

    async fn finish_reason(&mut self, this: Resource<ChatCompletionResponse>) -> Result<String> {
        let response = self.table.get(&this)?;
        Ok(response
            .choices
            .first()
            .and_then(|choice| choice.finish_reason.clone())
            .unwrap_or_else(|| "unknown".to_string()))
    }

    async fn prompt_tokens(&mut self, this: Resource<ChatCompletionResponse>) -> Result<u64> {
        Ok(count(self.table.get(&this)?.usage.prompt_tokens))
    }

    async fn completion_tokens(&mut self, this: Resource<ChatCompletionResponse>) -> Result<u64> {
        Ok(count(self.table.get(&this)?.usage.completion_tokens))
    }

    async fn total_tokens(&mut self, this: Resource<ChatCompletionResponse>) -> Result<u64> {
        Ok(count(self.table.get(&this)?.usage.total_tokens))
    }

    async fn drop(&mut self, this: Resource<ChatCompletionResponse>) -> Result<()> {
        self.table.delete(this)?;
        Ok(())
    }
}

impl HostTokenUsage for PluginHostState {
    async fn plugin_id(&mut self, this: Resource<TokenUsage>) -> Result<String> {
        Ok(self.table.get(&this)?.plugin_id.clone())
    }

    async fn model(&mut self, this: Resource<TokenUsage>) -> Result<String> {
        Ok(self.table.get(&this)?.model.clone())
    }

    async fn operation(&mut self, this: Resource<TokenUsage>) -> Result<String> {
        Ok(self.table.get(&this)?.operation.clone())
    }

    async fn prompt_tokens(&mut self, this: Resource<TokenUsage>) -> Result<u64> {
        Ok(self.table.get(&this)?.prompt_tokens)
    }

    async fn completion_tokens(&mut self, this: Resource<TokenUsage>) -> Result<u64> {
        Ok(self.table.get(&this)?.completion_tokens)
    }

    async fn total_tokens(&mut self, this: Resource<TokenUsage>) -> Result<u64> {
        Ok(self.table.get(&this)?.total_tokens)
    }

    async fn drop(&mut self, this: Resource<TokenUsage>) -> Result<()> {
        self.table.delete(this)?;
        Ok(())
    }
}
