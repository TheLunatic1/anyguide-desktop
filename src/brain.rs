//! Turns a goal in plain words into steps, using an AI model and the same tools
//! that external agents get over MCP. The rules in `act` apply to both.

use std::sync::atomic::AtomicBool;

use anyhow::{Result, bail};

use crate::mcp::Session;

/// Something the person should see while AnyGuide works.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Event {
    /// Waiting for the model.
    Thinking,
    /// The model is talking to the person.
    Said(String),
    /// A tool is about to be used, described in plain words.
    Step(String),
}

/// Works on the goal until it is finished and returns the closing message.
/// Setting `stop` ends the work before the next step.
pub fn run(
    _goal: &str,
    _session: &mut Session,
    _stop: &AtomicBool,
    _on_event: &mut dyn FnMut(Event),
) -> Result<String> {
    bail!("no AI model is connected yet")
}
