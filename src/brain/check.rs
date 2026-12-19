//! Finds out whether a key and an AI work. A key is checked without using up
//! credit. Only `test` asks an AI something, and only when the person says so.
//!
//! What counts as proof follows FreeLLMAPI (health.ts; MIT licence, see
//! THIRD-PARTY-NOTICES.md).

use std::sync::atomic::AtomicBool;

use anyhow::Result;
use serde_json::json;

use super::http::Server;
use super::relay::{Plan, Relay, Route};
use super::trouble::{Failure, Kind};
use super::{Conversation, Model, models};
use crate::act::Mode;
use crate::config::{self, Config, Settings};
use crate::keys::{self, Verdict};
use crate::services::KeyCheck;

/// Asks the service whether it knows this key. Can be slow.
pub fn check_key(config: &Config, key: &str) -> Verdict {
    let verdict = Route::new(config).and_then(|route| ask_about(&route, key));
    verdict.unwrap_or_else(|error| match error.downcast_ref::<Failure>() {
        // The key was refused for what it may do, not for what it is.
        Some(failure) if failure.kind == Kind::NotAllowed => Verdict::Unsure(format!(
            "{} knows this key, but does not let AnyGuide check it",
            Route::new(config).map(|r| r.name()).unwrap_or_default()
        )),
        Some(failure) => failure.verdict(),
        None => Verdict::Unsure(super::trouble::redact(&format!("{error:#}"))),
    })
}

fn ask_about(route: &Route, key: &str) -> Result<Verdict> {
    let stop = AtomicBool::new(false);
    let server = route.connect_with(Some(key.into()))?;
    let list = |server: &Server| models(server, &stop).map(|_| ());
    match route.service.check {
        KeyCheck::Never => return Ok(Verdict::CannotCheck),
        KeyCheck::Models => list(&server)?,
        KeyCheck::Path(path) => server.get(path, &stop).map(|_| ())?,
        KeyCheck::Compare => {
            list(&server)?;
            if list(&route.connect_with(None)?).is_ok() {
                // It answers everyone, so that says nothing about the key.
                return Ok(Verdict::CannotCheck);
            }
        }
    }
    Ok(Verdict::Accepted)
}

/// Checks a saved key and remembers the result. Returns whether the key was
/// switched off because of it.
pub fn check_saved_key(config: &Config, id: u32) -> Result<bool> {
    let place = config.place()?;
    let Some(key) = config::read_key(&place, id)? else {
        return Ok(false);
    };
    Ok(keys::note(&place, id, check_key(config, &key)))
}

/// Asks the AI one very short question, the way a task would ask. No backup
/// steps in, because the person wants to know about this AI.
pub fn test(config: &Config) -> Result<String> {
    let settings = Settings {
        ai: config.clone(),
        ..Settings::default()
    };
    test_with(Plan::new(&settings)?)
}

pub fn test_with(plan: Plan) -> Result<String> {
    let name = plan.routes[0].name();
    let mut talk = Conversation::default();
    let question = "This is a test. Answer with the word OK.";
    let asked = json!({ "role": "user", "content": question });
    talk.history.messages.push(asked);
    // With a tool, because some models cannot be used with any.
    let tools = json!([{
        "name": "wait",
        "description": "Waits a moment. Not needed for a test.",
        "inputSchema": { "type": "object", "properties": {} },
    }]);
    let mut relay = Relay::new(
        &mut talk,
        plan,
        "Answer briefly.".into(),
        tools,
        Mode::Teach,
    );
    let reply = relay.ask(&AtomicBool::new(false), &mut |_| {})?;
    if reply.is_empty() {
        let message = format!("{name} sent an empty answer; try again, or choose another model");
        return Err(Failure::new(Kind::Busy, message).into());
    }
    let model = talk.ai.map(|ai| ai.model).unwrap_or_default();
    Ok(format!("It works. {name} answered with the model {model}."))
}
