//! The chat completions format that LM Studio and many others speak.

use std::sync::atomic::AtomicBool;

use anyhow::{Result, bail};
use serde_json::{Map, Value, json};

use super::http::Server;
use super::{Call, End, Model, Reply, ToolResult, history};

/// Local models often have small memories, so old results go early.
const MAX_RESULTS: usize = 24_000;

pub struct OpenAi<'a> {
    server: Server,
    model: String,
    system: Value,
    tools: Value,
    messages: &'a mut Vec<Value>,
    hinted: &'a mut bool,
    /// Size of the last request: tokens as the server counted them, and bytes.
    last: Option<(u64, u64)>,
}

pub fn server(base: &str, key: Option<String>) -> Result<Server> {
    Server::new(&with_path(base), key, |key| {
        ("authorization", format!("Bearer {key}"))
    })
}

/// People often leave out the "/v1" that these servers expect.
fn with_path(base: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    match base.split_once("://") {
        Some((_, rest)) if !rest.contains('/') => format!("{base}/v1"),
        _ => base.into(),
    }
}

/// The tool list in the form that Ollama's own format uses as well.
pub fn tools(tools: &Value) -> Value {
    let tools = tools.as_array().into_iter().flatten();
    tools
        .map(|tool| {
            json!({ "type": "function", "function": {
                "name": tool["name"],
                "description": tool["description"],
                "parameters": tool["inputSchema"],
            }})
        })
        .collect()
}

impl<'a> OpenAi<'a> {
    pub fn new(
        server: Server,
        model: &str,
        system: &str,
        tools: &Value,
        messages: &'a mut Vec<Value>,
        hinted: &'a mut bool,
    ) -> Self {
        Self {
            server,
            model: model.into(),
            system: json!({ "role": "system", "content": system }),
            tools: self::tools(tools),
            messages,
            hinted,
            last: None,
        }
    }

    /// The context size cannot be set in this format, and some servers drop the
    /// oldest messages without saying so when it is too small. Returns advice,
    /// once, if that seems to have happened.
    fn context_hint(&mut self, tokens: Option<u64>) -> Option<String> {
        let now = (
            tokens.unwrap_or(0),
            self.messages.iter().map(history::size).sum::<usize>() as u64,
        );
        let last = self.last.replace(now)?;
        if *self.hinted || !lost_messages(last, now) {
            return None;
        }
        *self.hinted = true;
        let hint = "The AI server seems to have forgotten the start of this task. Raise the \
                    context length in its settings, or start a new task.";
        Some(hint.into())
    }
}

/// Nothing is ever taken out of a conversation between two requests, so the
/// token count must grow. Generous, because tokens can be long and some models
/// format older messages more briefly.
fn lost_messages(last: (u64, u64), now: (u64, u64)) -> bool {
    let expected = last.0 + now.1.saturating_sub(last.1) / 10;
    now.0 > 0 && now.0 * 4 < expected * 3
}

impl Model for OpenAi<'_> {
    fn add(&mut self, results: &[ToolResult]) {
        let results = results.iter().map(history::tool_message);
        self.messages.extend(results);
    }

    fn ask(&mut self, stop: &AtomicBool) -> Result<Reply> {
        if history::trim(self.messages, MAX_RESULTS) {
            self.last = None;
        }
        let request = json!({
            "model": self.model,
            "messages": history::with_system(&self.system, self.messages),
            "tools": self.tools,
            "stream": false,
        });
        let answer = self.server.post("/chat/completions", &request, stop)?;

        let choice = &answer["choices"][0];
        let message = &choice["message"];
        if !message.is_object() {
            bail!("the AI server sent an answer AnyGuide does not understand");
        }
        let text = message["content"].as_str().unwrap_or_default();
        let mut calls = Vec::new();
        let mut sent_back = Vec::new();
        for tool_call in message["tool_calls"].as_array().into_iter().flatten() {
            let function = &tool_call["function"];
            let name = function["name"].as_str().unwrap_or_default();
            let args = arguments(&function["arguments"]);
            let id = match tool_call["id"].as_str() {
                Some(id) if !id.is_empty() => id.to_owned(),
                _ => format!("call_{}_{}", self.messages.len(), calls.len()),
            };
            // Kept mostly as it came, since some servers add fields they need
            // again. Broken arguments would make them reject everything.
            if function.is_object() {
                let mut tool_call = tool_call.clone();
                tool_call["id"] = id.clone().into();
                let valid = args.as_ref().map_or("{}".into(), Value::to_string);
                tool_call["function"]["arguments"] = valid.into();
                sent_back.push(tool_call);
                calls.push(Call {
                    id,
                    name: name.into(),
                    args,
                });
            }
        }

        let refused = message["refusal"].as_str().is_some_and(|r| !r.is_empty());
        let end = match choice["finish_reason"].as_str() {
            _ if refused => End::Refused,
            Some("content_filter") => End::Refused,
            Some("length") => End::CutOff,
            _ => End::Finished,
        };
        let hint = self.context_hint(answer["usage"]["prompt_tokens"].as_u64());
        let reply = Reply {
            text: text.into(),
            calls,
            end,
            hint,
        };
        if reply.is_usable() {
            let mut said = json!({ "role": "assistant", "content": text });
            if !sent_back.is_empty() {
                said["tool_calls"] = sent_back.into();
            }
            self.messages.push(said);
        }
        Ok(reply)
    }
}

/// Usually JSON inside a string, but some servers send the object itself.
/// The error is the raw text.
pub fn arguments(raw: &Value) -> Result<Value, String> {
    let parsed = match raw {
        Value::Null => Value::Object(Map::new()),
        Value::String(text) if text.trim().is_empty() => Value::Object(Map::new()),
        Value::String(text) => serde_json::from_str(text).map_err(|_| text.clone())?,
        other => other.clone(),
    };
    match parsed.is_object() {
        true => Ok(parsed),
        false => Err(raw.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_the_usual_path() {
        assert_eq!(
            with_path("http://localhost:1234/"),
            "http://localhost:1234/v1"
        );
        assert_eq!(
            with_path("https://example.com/api/v1/"),
            "https://example.com/api/v1"
        );
    }

    #[test]
    fn reads_arguments_in_every_form() {
        let expected = json!({ "a": 1 });
        assert_eq!(arguments(&json!("{\"a\":1}")), Ok(expected.clone()));
        assert_eq!(arguments(&expected), Ok(expected));
        assert_eq!(arguments(&json!("")), Ok(json!({})));
        assert!(arguments(&json!("{\"a\":")).is_err());
        assert!(arguments(&json!("[1]")).is_err());
    }

    #[test]
    fn notices_when_a_server_drops_messages() {
        assert!(!lost_messages((1_000, 2_000), (3_000, 10_000)));
        assert!(!lost_messages((3_000, 10_000), (2_900, 10_100)));
        assert!(lost_messages((3_500, 10_000), (2_500, 18_000)));
        // Not every server counts tokens.
        assert!(!lost_messages((0, 0), (0, 10_000)));
    }
}
