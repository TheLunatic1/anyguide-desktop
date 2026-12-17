//! Ollama's own chat format. Unlike the OpenAI one, it lets AnyGuide choose how
//! much a model can remember, so nothing has to be set up first.

use std::sync::atomic::AtomicBool;

use anyhow::Result;
use serde_json::{Value, json};

use super::http::{Failure, Server};
use super::{Call, End, Model, Reply, ToolResult, history, openai};

/// Tokens the model can remember. Ollama's own default is often 4096, which the
/// rules, the tools and one window nearly fill. Much more than this takes memory
/// that the model itself needs on the graphics card, and makes it very slow.
const CONTEXT: u64 = 16_000;
/// Tried once if the model cannot be loaded with the size above.
const SMALL_CONTEXT: u64 = 8_000;

/// An Ollama server that answered.
pub struct Found {
    server: Server,
    running: Value,
}

/// Checks whether this server is Ollama by asking something only Ollama knows.
pub fn find(server: &Server, stop: &AtomicBool) -> Result<Option<Found>> {
    // Paid services always need a key, and have no use for this question.
    if !server.is_local() && server.has_key() {
        return Ok(None);
    }
    let Some(server) = server.without_path("/v1") else {
        return Ok(None);
    };
    match server.try_get("/api/ps", stop)? {
        Ok(running) if running.get("models").is_some() => Ok(Some(Found { server, running })),
        Err(failure) if failure.status.is_none() => Err(failure.error),
        _ => Ok(None),
    }
}

impl Found {
    pub fn details(&self, model: &str, stop: &AtomicBool) -> Result<Value> {
        self.server
            .post("/api/show", &json!({ "model": model }), stop)
    }

    pub fn context(&self, model: &str, details: &Value) -> u64 {
        let info = &details["model_info"];
        let family = info["general.architecture"].as_str().unwrap_or_default();
        let most = info[format!("{family}.context_length")].as_u64();
        // If it is already loaded with more, the same value avoids a reload.
        let latest = format!("{model}:latest");
        let mut running = self.running["models"].as_array().into_iter().flatten();
        let running = running
            .find(|m| m["name"] == model || m["name"] == latest.as_str())
            .and_then(|m| m["context_length"].as_u64());
        CONTEXT
            .max(running.unwrap_or(0))
            .min(most.unwrap_or(u64::MAX))
    }

    pub fn into_server(self) -> Server {
        self.server
    }
}

/// Models that Ollama passes on to its own online service are named like this.
pub fn has_online_name(model: &str) -> bool {
    model.to_lowercase().ends_with("cloud")
}

/// A copy of an online model can have any name, but Ollama says where it runs.
pub fn runs_online(details: &Value) -> bool {
    details["remote_host"]
        .as_str()
        .is_some_and(|host| !host.is_empty())
}

/// Older versions do not say, and then it is worth trying.
pub fn can_use_tools(details: &Value) -> bool {
    let list = details["capabilities"].as_array();
    list.is_none_or(|list| list.iter().any(|c| c == "tools"))
}

pub struct Ollama<'a> {
    server: Server,
    /// Everything except the conversation and the context size.
    request: Value,
    system: Value,
    messages: &'a mut Vec<Value>,
    /// Kept for the whole conversation, because a change reloads the model.
    context: &'a mut u64,
    /// The model answered, so it can be loaded with this size.
    loaded: bool,
}

impl<'a> Ollama<'a> {
    pub fn new(
        server: Server,
        model: &str,
        system: &str,
        tools: &Value,
        messages: &'a mut Vec<Value>,
        context: &'a mut u64,
    ) -> Self {
        Self {
            server,
            request: json!({ "model": model, "tools": openai::tools(tools), "stream": false }),
            system: json!({ "role": "system", "content": system }),
            messages,
            context,
            loaded: false,
        }
    }

    fn body(&mut self) -> Value {
        // A token is about 3 bytes, in English and in other scripts. Half the
        // space goes to results; the rest is for everything else and thinking.
        history::trim(self.messages, *self.context as usize * 3 / 2);
        let mut body = self.request.clone();
        body["messages"] = history::with_system(&self.system, self.messages);
        body["options"] = json!({ "num_ctx": *self.context });
        body
    }

    /// Returns the answer, and advice if the model had to be given less space.
    fn chat(&mut self, stop: &AtomicBool) -> Result<(Value, Option<String>)> {
        let body = self.body();
        if self.loaded {
            return Ok((self.server.post("/api/chat", &body, stop)?, None));
        }
        let failure = match self.server.try_post("/api/chat", &body, stop)? {
            Ok(answer) => return Ok((answer, None)),
            Err(failure) => failure,
        };
        if cannot_load(&failure) && *self.context > SMALL_CONTEXT {
            *self.context = SMALL_CONTEXT;
            let body = self.body();
            let answer = self.server.try_post("/api/chat", &body, stop)?;
            let hint = "This PC does not have enough free memory to run this AI model fully, so \
                        it may forget earlier steps in a long task. Closing other apps or \
                        choosing a smaller model can help.";
            return Ok((answer.map_err(|f| f.error)?, Some(hint.into())));
        }
        match failure.retry {
            Some(_) => Ok((self.server.post("/api/chat", &body, stop)?, None)),
            None => Err(failure.error),
        }
    }
}

/// Ollama has no error code for this, only different sentences.
fn cannot_load(failure: &Failure) -> bool {
    let text = failure.error.to_string().to_lowercase();
    let signs = ["memory", "alloc", "load", "terminated"];
    failure.status == Some(500) && signs.iter().any(|sign| text.contains(sign))
}

impl Model for Ollama<'_> {
    fn add(&mut self, results: &[ToolResult]) {
        self.messages.extend(results.iter().map(|r| {
            let mut message = history::tool_message(r);
            message["tool_name"] = r.name.clone().into();
            message
        }));
    }

    fn ask(&mut self, stop: &AtomicBool) -> Result<Reply> {
        let (mut answer, hint) = self.chat(stop)?;
        self.loaded = true;
        let mut message = answer["message"].take();
        let mut calls = Vec::new();
        for call in message["tool_calls"].as_array_mut().into_iter().flatten() {
            // Not every version sends an id.
            if call["id"].as_str().is_none_or(str::is_empty) {
                call["id"] = format!("call_{}_{}", self.messages.len(), calls.len()).into();
            }
            let function = &call["function"];
            calls.push(Call {
                id: call["id"].as_str().unwrap_or_default().into(),
                name: function["name"].as_str().unwrap_or_default().into(),
                args: openai::arguments(&function["arguments"]),
            });
        }
        let reply = Reply {
            text: message["content"].as_str().unwrap_or_default().into(),
            calls,
            end: match answer["done_reason"].as_str() {
                Some("length") => End::CutOff,
                _ => End::Finished,
            },
            hint,
        };
        if reply.is_usable() {
            self.messages.push(message);
        }
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_a_size_the_model_supports() {
        let server = Server::new("http://127.0.0.1:1", None, |_| unreachable!()).unwrap();
        let found = |running: Value| Found {
            server: server.clone(),
            running: json!({ "models": running }),
        };
        let details = |most: u64| {
            json!({ "model_info": {
                "general.architecture": "demo",
                "demo.context_length": most,
                "demo.vision.context_length": 77,
            }})
        };
        let idle = found(json!([]));
        assert_eq!(idle.context("demo", &details(128_000)), CONTEXT);
        assert_eq!(idle.context("demo", &details(4_096)), 4_096);
        assert_eq!(idle.context("demo", &json!({})), CONTEXT);

        let with = |size: u64| found(json!([{ "name": "demo:latest", "context_length": size }]));
        assert_eq!(with(32_000).context("demo", &details(128_000)), 32_000);
        assert_eq!(with(4_096).context("demo", &details(128_000)), CONTEXT);
        assert_eq!(with(32_000).context("other", &details(128_000)), CONTEXT);
    }

    #[test]
    fn knows_which_models_can_use_tools() {
        assert!(can_use_tools(
            &json!({ "capabilities": ["completion", "tools"] })
        ));
        assert!(!can_use_tools(&json!({ "capabilities": ["completion"] })));
        assert!(can_use_tools(&json!({})));
    }
}
