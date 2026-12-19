//! Ollama's own chat format. Unlike the OpenAI one, it lets AnyGuide choose how
//! much a model can remember, so nothing has to be set up first.

use std::sync::atomic::AtomicBool;

use anyhow::Result;
use serde_json::{Value, json};

use super::http::Server;
use super::trouble::{Failure, Kind};
use super::{Call, End, History, Reply, ToolResult, Wire, history, openai, rescue};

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
    let answered = |error: &anyhow::Error| {
        let failure = error.downcast_ref::<Failure>();
        failure.is_some_and(|f| f.status.is_some())
    };
    match server.get("/api/ps", stop) {
        Ok(running) if running.get("models").is_some() => Ok(Some(Found { server, running })),
        // Nobody is there, or stop was pressed.
        Err(error) if !answered(&error) => Err(error),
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
/// FreeLLMAPI can pretend to be Ollama, and everything it offers runs online.
pub fn runs_online(details: &Value) -> bool {
    let host = details["remote_host"].as_str().unwrap_or_default();
    let about = &details["details"];
    !host.is_empty() || about["format"] == "freellmapi" || about["parameter_size"] == "remote"
}

/// Older versions do not say, and then it is worth trying.
pub fn can_use_tools(details: &Value) -> bool {
    let list = details["capabilities"].as_array();
    list.is_none_or(|list| list.iter().any(|c| c == "tools"))
}

/// Older versions do not say. A model that cannot see would make something up,
/// so then it gets no pictures.
pub fn can_see(details: &Value) -> bool {
    let list = details["capabilities"].as_array();
    list.is_some_and(|list| list.iter().any(|c| c == "vision"))
}

pub struct Ollama {
    server: Server,
    /// Everything except the conversation and the context size.
    request: Value,
    system: Value,
    /// The names of the tools.
    known: Vec<String>,
    /// The model answered, so it can be loaded with this size.
    loaded: bool,
}

impl Ollama {
    pub fn new(server: Server, model: &str, system: &str, tools: &Value) -> Self {
        Self {
            server,
            request: json!({ "model": model, "tools": openai::tools(tools), "stream": false }),
            system: json!({ "role": "system", "content": system }),
            known: openai::names(tools),
            loaded: false,
        }
    }

    fn post(&self, history: &mut History, stop: &AtomicBool) -> Result<Value> {
        // Kept for the whole conversation, because a change reloads the model.
        let context = *history.context.get_or_insert(CONTEXT);
        // A token is about 3 bytes, in English and in other scripts. Half the
        // space goes to results; the rest is for everything else and thinking.
        history::drop_pictures(&mut history.messages, 1, history::OLD_PICTURE);
        history::trim(&mut history.messages, context as usize * 3 / 2);
        let mut body = self.request.clone();
        body["messages"] = history::with_system(&self.system, &history.messages);
        body["options"] = json!({ "num_ctx": context });
        self.server.post("/api/chat", &body, stop)
    }

    /// Returns the answer, and advice if the model had to be given less space.
    fn chat(
        &self,
        history: &mut History,
        stop: &AtomicBool,
    ) -> Result<(Value, Option<&'static str>)> {
        let error = match self.post(history, stop) {
            Err(error) if !self.loaded && cannot_load(&error) => error,
            answer => return Ok((answer?, None)),
        };
        if history.context <= Some(SMALL_CONTEXT) {
            return Err(no_memory(error));
        }
        history.context = Some(SMALL_CONTEXT);
        let hint = "This PC does not have enough free memory to run this AI model fully, so it \
                    may forget earlier steps in a long task. Closing other apps or choosing a \
                    smaller model can help.";
        match self.post(history, stop) {
            Err(error) if cannot_load(&error) => Err(no_memory(error)),
            answer => Ok((answer?, Some(hint))),
        }
    }
}

/// Asking again would not help here, but another AI can.
fn no_memory(error: anyhow::Error) -> anyhow::Error {
    let message = format!(
        "this PC does not have enough free memory for this AI model; close other apps, or \
         choose a smaller model in the settings ({error})"
    );
    Failure::new(Kind::NoMemory, message).into()
}

/// Ollama has no error code for this, only different sentences.
fn cannot_load(error: &anyhow::Error) -> bool {
    let text = error.to_string().to_lowercase();
    let signs = ["memory", "alloc", "load", "terminated"];
    let failure = error.downcast_ref::<Failure>();
    failure.is_some_and(|f| f.status == Some(500)) && signs.iter().any(|sign| text.contains(sign))
}

impl Wire for Ollama {
    fn add(&self, history: &mut History, results: &[ToolResult]) {
        history.messages.extend(results.iter().map(|r| {
            let mut message = history::tool_message(r);
            message["tool_name"] = r.name.clone().into();
            message
        }));
        let pictures = results.iter().filter_map(|r| r.picture.as_ref());
        history.messages.extend(pictures.map(|picture| {
            let message = json!({ "content": history::PICTURE, "images": [picture] });
            history::picture_message(message)
        }));
    }

    fn ask(&mut self, history: &mut History, stop: &AtomicBool) -> Result<Reply> {
        let (mut answer, hint) = self.chat(history, stop)?;
        self.loaded = true;
        let mut message = answer["message"].take();
        let mut text = rescue::without_thinking(history::text(&message)).to_owned();
        if message["tool_calls"].as_array().is_none_or(Vec::is_empty) {
            let written = openai::written_calls(&mut text, &self.known, &history.messages);
            if !written.is_empty() {
                message["content"] = text.clone().into();
                message["tool_calls"] = written.into();
            }
        }
        let mut calls = Vec::new();
        for call in message["tool_calls"].as_array_mut().into_iter().flatten() {
            // Not every version sends an id.
            if call["id"].as_str().is_none_or(str::is_empty) {
                call["id"] = format!("call_{}_{}", history.messages.len(), calls.len()).into();
            }
            let function = &call["function"];
            calls.push(Call {
                id: call["id"].as_str().unwrap_or_default().into(),
                name: function["name"].as_str().unwrap_or_default().into(),
                args: openai::arguments(&function["arguments"]),
            });
        }
        let reply = Reply {
            text,
            calls,
            end: match answer["done_reason"].as_str() {
                Some("length") => End::CutOff,
                _ => End::Finished,
            },
            hint: hint.map(str::to_owned),
        };
        if reply.is_usable() {
            history.messages.push(message);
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
