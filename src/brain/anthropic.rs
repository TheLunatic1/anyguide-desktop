//! The Anthropic Messages API.

use std::sync::atomic::AtomicBool;

use anyhow::{Result, bail};
use serde_json::{Value, json};

use super::http::Server;
use super::trouble::{Failure, Kind};
use super::{Call, End, History, Reply, ToolResult, Wire};

pub const URL: &str = "https://api.anthropic.com/v1";
const VERSION: &str = "2026-10-21";
const CONTEXT_EDITING: &str = "context-management-2025-06-27";
/// Room for thinking as well as the answer.
const MAX_TOKENS: u32 = 16_000;

pub struct Anthropic {
    server: Server,
    /// Everything except the conversation. It never changes during a run, so
    /// the provider can reuse its cached copy.
    request: Value,
}

pub fn server(base: &str, key: Option<String>) -> Result<Server> {
    if key.is_none() {
        let text = "add your Anthropic API key in the settings first, or use a free local model";
        bail!(Failure::new(Kind::NeedsKey, text));
    }
    let server = Server::new(base, key, |key| ("x-api-key", key.into()))?;
    Ok(server.with_header("anthropic-version", VERSION))
}

/// Removes the model's signed thinking. Needed when the model, the rules or
/// the tools change; taking out all of it keeps the rest valid.
pub fn forget_thinking(messages: &mut [Value]) {
    for message in messages {
        if let Some(blocks) = message["content"].as_array_mut() {
            blocks.retain(|b| b["type"] != "thinking" && b["type"] != "redacted_thinking");
        }
    }
}

impl Anthropic {
    pub fn new(server: Server, model: &str, system: &str, tools: &Value) -> Self {
        let tools: Vec<Value> = tools
            .as_array()
            .into_iter()
            .flatten()
            .map(|tool| {
                json!({
                    "name": tool["name"],
                    "description": tool["description"],
                    "input_schema": tool["inputSchema"],
                })
            })
            .collect();
        let cache = json!({ "type": "ephemeral" });
        let request = json!({
            "model": model,
            "max_tokens": MAX_TOKENS,
            "cache_control": cache,
            "system": [{ "type": "text", "text": system, "cache_control": cache }],
            "tools": tools,
            // The screen changes after every step, so later calls would be guesses.
            "tool_choice": { "type": "auto", "disable_parallel_tool_use": true },
            // Old results are dropped by the server. Editing them here would
            // invalidate the model's signed thinking.
            "context_management": { "edits": [{
                "type": "clear_tool_uses_20250919",
                "trigger": { "type": "input_tokens", "value": 30_000 },
                "keep": { "type": "tool_uses", "value": 3 },
                "clear_at_least": { "type": "input_tokens", "value": 10_000 },
            }] },
        });
        Self {
            server: server.with_header("anthropic-beta", CONTEXT_EDITING),
            request,
        }
    }
}

impl Wire for Anthropic {
    fn add(&self, history: &mut History, results: &[ToolResult]) {
        let blocks: Vec<Value> = results
            .iter()
            .map(|r| {
                let content = match &r.picture {
                    None => json!(r.text),
                    Some(picture) => json!([
                        { "type": "text", "text": r.text },
                        { "type": "image", "source": {
                            "type": "base64", "media_type": "image/jpeg", "data": picture,
                        }},
                    ]),
                };
                json!({
                    "type": "tool_result",
                    "tool_use_id": r.id,
                    "content": content,
                    "is_error": r.failed,
                })
            })
            .collect();
        let results = json!({ "role": "user", "content": blocks });
        history.messages.push(results);
    }

    fn ask(&mut self, history: &mut History, stop: &AtomicBool) -> Result<Reply> {
        self.request["messages"] = history.messages.clone().into();
        let answer = self.server.post("/messages", &self.request, stop)?;

        let blocks = answer["content"].as_array().cloned().unwrap_or_default();
        let mut reply = Reply::default();
        for block in &blocks {
            match block["type"].as_str() {
                Some("text") => reply.text += block["text"].as_str().unwrap_or_default(),
                Some("tool_use") => reply.calls.push(Call {
                    id: block["id"].as_str().unwrap_or_default().into(),
                    name: block["name"].as_str().unwrap_or_default().into(),
                    args: match &block["input"] {
                        input if input.is_object() => Ok(input.clone()),
                        input => Err(input.to_string()),
                    },
                }),
                _ => {}
            }
        }
        reply.end = match answer["stop_reason"].as_str() {
            Some("refusal") => End::Refused,
            Some("max_tokens" | "model_context_window_exceeded") => End::CutOff,
            _ => End::Finished,
        };
        if reply.is_usable() {
            // Sent back exactly as received: thinking blocks are signed.
            let said = json!({ "role": "assistant", "content": blocks });
            history.messages.push(said);
        }
        Ok(reply)
    }
}
