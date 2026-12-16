//! The chat completions format that Ollama, LM Studio and many others speak.

use std::sync::atomic::AtomicBool;

use anyhow::{Result, bail};
use serde_json::{Map, Value, json};

use super::http::Server;
use super::{Call, End, Model, Reply, ToolResult};

/// Local models often have small memories, so old results go early.
const MAX_RESULT_CHARS: usize = 30_000;
const KEEP_RESULTS: usize = 3;
const REMOVED: &str = "[old result removed; use the tool again if you need it]";
/// Room for the rules, the tools and a few windows.
const ENOUGH_CONTEXT: u64 = 16_000;

pub struct OpenAi<'a> {
    server: Server,
    model: String,
    system: Value,
    tools: Vec<Value>,
    messages: &'a mut Vec<Value>,
    hinted: &'a mut bool,
    /// Size of the last request: tokens as the server counted them, and letters.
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

impl<'a> OpenAi<'a> {
    pub fn new(
        server: Server,
        model: &str,
        system: &str,
        tools: &Value,
        messages: &'a mut Vec<Value>,
        hinted: &'a mut bool,
    ) -> Self {
        let tools = tools
            .as_array()
            .into_iter()
            .flatten()
            .map(|tool| {
                json!({ "type": "function", "function": {
                    "name": tool["name"],
                    "description": tool["description"],
                    "parameters": tool["inputSchema"],
                }})
            })
            .collect();
        Self {
            server,
            model: model.into(),
            system: json!({ "role": "system", "content": system }),
            tools,
            messages,
            hinted,
            last: None,
        }
    }

    /// The context size cannot be set in this format, and servers such as
    /// Ollama drop the oldest messages without saying so when it is too small.
    /// Returns advice, once, if that is happening or about to.
    fn context_hint(&mut self, tokens: Option<u64>, stop: &AtomicBool) -> Option<String> {
        if *self.hinted {
            return None;
        }
        let letters = self.messages.iter().map(size).sum::<usize>() as u64;
        let first = self.last.is_none();
        let shrank = match (self.last, tokens) {
            (Some(last), Some(tokens)) => lost_messages(last, (tokens, letters)),
            _ => false,
        };
        self.last = Some((tokens.unwrap_or(0), letters));
        // Only known once the model is loaded, so not before the first reply.
        let context = match first && self.server.is_local() {
            true => self.server.ollama_context(&self.model, stop),
            false => None,
        };
        let hint = match context {
            Some(context) if context < ENOUGH_CONTEXT => format!(
                "Ollama lets this model remember only {context} tokens, so it may forget what \
                 you asked. In Ollama's settings, raise the context length to at least \
                 {ENOUGH_CONTEXT}. It will use more memory."
            ),
            _ if shrank => "The AI server seems to have forgotten the start of this task. Raise \
                            the context length in its settings, or start a new task."
                .into(),
            _ => return None,
        };
        *self.hinted = true;
        Some(hint)
    }
}

/// Nothing is ever taken out of a conversation between two requests, so the
/// token count must grow. Generous, because a token is rarely over 8 letters
/// and some models format older messages more briefly.
fn lost_messages(last: (u64, u64), now: (u64, u64)) -> bool {
    let expected = last.0 + now.1.saturating_sub(last.1) / 8;
    now.0 > 0 && now.0 * 4 < expected * 3
}

impl Model for OpenAi<'_> {
    fn add(&mut self, results: &[ToolResult]) {
        for r in results {
            // This format has no flag for failures.
            let content = match r.failed {
                true => format!("This failed. {}", r.text),
                false => r.text.clone(),
            };
            self.messages
                .push(json!({ "role": "tool", "tool_call_id": r.id, "content": content }));
        }
    }

    fn ask(&mut self, stop: &AtomicBool) -> Result<Reply> {
        if trim(self.messages) {
            self.last = None;
        }
        let messages: Vec<&Value> = [&self.system].into_iter().chain(&*self.messages).collect();
        let request = json!({
            "model": self.model,
            "messages": messages,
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
        let hint = self.context_hint(answer["usage"]["prompt_tokens"].as_u64(), stop);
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
fn arguments(raw: &Value) -> Result<Value, String> {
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

/// Once results add up, removes all but the newest. Doing it rarely, in one go,
/// lets the server reuse its work on the unchanged start of the conversation.
/// Returns whether anything was removed.
fn trim(messages: &mut [Value]) -> bool {
    let results: Vec<usize> = (0..messages.len())
        .filter(|i| messages[*i]["role"] == "tool")
        .collect();
    let total: usize = results.iter().map(|i| size(&messages[*i])).sum();
    let old = &results[..results.len().saturating_sub(KEEP_RESULTS)];
    if total <= MAX_RESULT_CHARS || old.is_empty() {
        return false;
    }
    for i in old {
        messages[*i]["content"] = REMOVED.into();
    }
    true
}

fn size(message: &Value) -> usize {
    message["content"].as_str().map_or(0, |c| c.chars().count())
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

    #[test]
    fn forgets_only_old_results() {
        let result = json!({ "role": "tool", "content": "x".repeat(8_000) });
        let mut messages = vec![json!({ "role": "user", "content": "goal" })];
        messages.extend(vec![result.clone(); 3]);
        assert!(!trim(&mut messages));
        assert_eq!(messages[1], result);

        messages.push(result.clone());
        assert!(trim(&mut messages));
        assert_eq!(messages[0]["content"], "goal");
        assert_eq!(messages[1]["content"], REMOVED);
        assert_eq!(messages[2..], [result.clone(), result.clone(), result]);
    }
}
