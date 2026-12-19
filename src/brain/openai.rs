//! The chat completions format that LM Studio and many others speak.

use std::sync::atomic::AtomicBool;

use anyhow::{Result, bail};
use serde_json::{Map, Value, json};

use super::http::Server;
use super::trouble::{Failure, Kind};
use super::{Call, End, History, Reply, ToolResult, Wire, history, rescue};

/// Local models often have small memories, so old results go early.
const MAX_RESULTS: usize = 24_000;

/// Where services that share the model's thoughts put them.
const THOUGHTS: &str = "reasoning_content";

pub struct OpenAi {
    server: Server,
    /// Everything except the conversation.
    request: Value,
    system: Value,
    /// The names of the tools.
    known: Vec<String>,
    /// Some services want the model's thoughts back, and some refuse them.
    with_thoughts: bool,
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

pub fn names(tools: &Value) -> Vec<String> {
    let names = tools.as_array().into_iter().flatten();
    let names = names.filter_map(|tool| tool["name"].as_str());
    names.map(str::to_owned).collect()
}

impl OpenAi {
    /// With `one_call`, the service is told not to call several tools at once.
    pub fn new(server: Server, model: &str, system: &str, tools: &Value, one_call: bool) -> Self {
        let mut request = json!({ "model": model, "tools": self::tools(tools), "stream": false });
        if one_call {
            request["parallel_tool_calls"] = false.into();
        }
        Self {
            server,
            request,
            system: json!({ "role": "system", "content": system }),
            known: names(tools),
            with_thoughts: true,
            last: None,
        }
    }

    fn post(&mut self, history: &mut History, stop: &AtomicBool) -> Result<Value> {
        let mut request = self.request.clone();
        request["messages"] = history::with_system(&self.system, &history.messages);
        let path = "/chat/completions";
        let error = match self.server.post(path, &request, stop) {
            Err(error) if self.with_thoughts => error,
            answer => return answer,
        };
        let failure = error.downcast_ref::<Failure>();
        let refused = |f: &Failure| f.kind == Kind::Refused && f.message.contains(THOUGHTS);
        if !failure.is_some_and(refused) {
            return Err(error);
        }
        self.with_thoughts = false;
        forget_thoughts(&mut history.messages);
        request["messages"] = history::with_system(&self.system, &history.messages);
        self.server.post(path, &request, stop)
    }

    /// The context size cannot be set in this format, and some servers drop the
    /// oldest messages without saying so when it is too small. Returns advice,
    /// once, if that seems to have happened.
    fn context_hint(&mut self, tokens: Option<u64>, history: &mut History) -> Option<String> {
        let now = (
            tokens.unwrap_or(0),
            history.messages.iter().map(history::size).sum::<usize>() as u64,
        );
        let last = self.last.replace(now)?;
        if history.hinted || !lost_messages(last, now) {
            return None;
        }
        history.hinted = true;
        let hint = "The AI server seems to have forgotten the start of this task. Raise the \
                    context length in its settings, or start a new task.";
        Some(hint.into())
    }
}

/// Thoughts belong to the model that had them.
pub fn forget_thoughts(messages: &mut [Value]) {
    for message in messages {
        if let Some(message) = message.as_object_mut() {
            message.remove(THOUGHTS);
        }
    }
}

/// Usually a string, but some services send a list of parts.
fn words(content: &Value) -> String {
    let part = |part: &Value| part["text"].as_str().unwrap_or_default().to_owned();
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().map(part).collect(),
        _ => String::new(),
    }
}

/// Nothing is ever taken out of a conversation between two requests, so the
/// token count must grow. Generous, because tokens can be long and some models
/// format older messages more briefly.
fn lost_messages(last: (u64, u64), now: (u64, u64)) -> bool {
    let expected = last.0 + now.1.saturating_sub(last.1) / 10;
    now.0 > 0 && now.0 * 4 < expected * 3
}

impl Wire for OpenAi {
    fn add(&self, history: &mut History, results: &[ToolResult]) {
        let words = results.iter().map(history::tool_message);
        history.messages.extend(words);
        // After all results, because these must stay together.
        for picture in results.iter().filter_map(|r| r.picture.as_ref()) {
            let url = format!("data:image/jpeg;base64,{picture}");
            let message = history::picture_message(json!({ "content": [
                { "type": "text", "text": history::PICTURE },
                { "type": "image_url", "image_url": { "url": url } },
            ]}));
            // Some services refuse words from the person right after a tool.
            let turn = json!({ "role": "assistant", "content": "I will look at the picture." });
            history.messages.extend([turn, message]);
        }
    }

    fn ask(&mut self, history: &mut History, stop: &AtomicBool) -> Result<Reply> {
        let messages = &mut history.messages;
        let smaller = history::drop_pictures(messages, 1, history::OLD_PICTURE);
        if history::trim(messages, MAX_RESULTS) || smaller {
            self.last = None;
        }
        let answer = self.post(history, stop)?;

        let choice = &answer["choices"][0];
        let message = &choice["message"];
        if !message.is_object() {
            let text = "the AI server sent an answer AnyGuide does not understand; check its \
                        address, or choose another AI in the settings";
            bail!(Failure::new(Kind::NotAnAi, text));
        }
        let mut text = rescue::without_thinking(&words(&message["content"])).to_owned();
        let mut calls = Vec::new();
        let mut sent_back = Vec::new();
        let sent = message["tool_calls"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let sent = match sent.is_empty() {
            true => written_calls(&mut text, &self.known, &history.messages),
            false => sent,
        };
        for mut tool_call in sent {
            let function = &tool_call["function"];
            let name = function["name"].as_str().unwrap_or_default().to_owned();
            let args = arguments(&function["arguments"]);
            let id = match tool_call["id"].as_str() {
                Some(id) if !id.is_empty() => id.to_owned(),
                _ => format!("call_{}_{}", history.messages.len(), calls.len()),
            };
            // Kept mostly as it came, since some servers add fields they need
            // again. Broken arguments would make them reject everything.
            if function.is_object() {
                tool_call["id"] = id.clone().into();
                let valid = args.as_ref().map_or("{}".into(), Value::to_string);
                tool_call["function"]["arguments"] = valid.into();
                sent_back.push(tool_call);
                calls.push(Call { id, name, args });
            }
        }

        let refused = message["refusal"].as_str().is_some_and(|r| !r.is_empty());
        let end = match choice["finish_reason"].as_str() {
            _ if refused => End::Refused,
            Some("content_filter") => End::Refused,
            Some("length") => End::CutOff,
            _ => End::Finished,
        };
        let hint = self.context_hint(answer["usage"]["prompt_tokens"].as_u64(), history);
        let reply = Reply {
            text,
            calls,
            end,
            hint,
        };
        if reply.is_usable() {
            let mut said = json!({ "role": "assistant", "content": reply.text });
            if !sent_back.is_empty() {
                said["tool_calls"] = sent_back.into();
                if self.with_thoughts && message[THOUGHTS].is_string() {
                    said[THOUGHTS] = message[THOUGHTS].clone();
                }
            }
            history.messages.push(said);
        }
        Ok(reply)
    }
}

/// Moves calls that the model wrote into its words to where they belong.
pub fn written_calls(text: &mut String, known: &[String], messages: &[Value]) -> Vec<Value> {
    match rescue::find(text, known, messages) {
        rescue::Found::Nothing => Vec::new(),
        rescue::Found::Broken => {
            text.clear();
            Vec::new()
        }
        rescue::Found::Calls(calls, words) => {
            *text = words;
            let call = |(name, args): (String, Value)| json!({ "type": "function", "function": { "name": name, "arguments": args } });
            calls.into_iter().map(call).collect()
        }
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
    // Some models wrap the object in a string once more.
    let parsed = match &parsed {
        Value::String(text) => serde_json::from_str(text).unwrap_or(parsed),
        _ => parsed,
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
        let twice = json!({ "a": 1 }).to_string();
        let twice = json!(json!(twice).to_string());
        assert_eq!(arguments(&twice), Ok(json!({ "a": 1 })));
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
