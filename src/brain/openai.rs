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

pub struct OpenAi {
    server: Server,
    model: String,
    tools: Vec<Value>,
    messages: Vec<Value>,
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

impl OpenAi {
    pub fn new(server: Server, model: &str, system: &str, tools: &Value, goal: &str) -> Self {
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
            tools,
            messages: vec![
                json!({ "role": "system", "content": system }),
                json!({ "role": "user", "content": goal }),
            ],
        }
    }
}

impl Model for OpenAi {
    fn next(&mut self, results: &[ToolResult], stop: &AtomicBool) -> Result<Reply> {
        for r in results {
            // This format has no flag for failures.
            let content = match r.failed {
                true => format!("This failed. {}", r.text),
                false => r.text.clone(),
            };
            self.messages
                .push(json!({ "role": "tool", "tool_call_id": r.id, "content": content }));
        }
        trim(&mut self.messages);
        let request = json!({
            "model": self.model,
            "messages": self.messages,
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
        let mut said = json!({ "role": "assistant", "content": text });
        if !sent_back.is_empty() {
            said["tool_calls"] = sent_back.into();
        }
        self.messages.push(said);
        Ok(Reply {
            text: text.into(),
            calls,
            end,
        })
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
fn trim(messages: &mut [Value]) {
    let size = |m: &Value| m["content"].as_str().map_or(0, |c| c.chars().count());
    let results: Vec<usize> = (0..messages.len())
        .filter(|i| messages[*i]["role"] == "tool")
        .collect();
    let total: usize = results.iter().map(|i| size(&messages[*i])).sum();
    if total > MAX_RESULT_CHARS {
        for i in &results[..results.len().saturating_sub(KEEP_RESULTS)] {
            messages[*i]["content"] = REMOVED.into();
        }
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
    fn forgets_only_old_results() {
        let result = json!({ "role": "tool", "content": "x".repeat(8_000) });
        let mut messages = vec![json!({ "role": "user", "content": "goal" })];
        messages.extend(vec![result.clone(); 3]);
        trim(&mut messages);
        assert_eq!(messages[1], result);

        messages.push(result.clone());
        trim(&mut messages);
        assert_eq!(messages[0]["content"], "goal");
        assert_eq!(messages[1]["content"], REMOVED);
        assert_eq!(messages[2..], [result.clone(), result.clone(), result]);
    }
}
