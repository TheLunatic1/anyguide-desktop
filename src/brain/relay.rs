//! Keeps a task going when a key or an AI service fails: first with another key
//! of the same service, then with the services that the person chose as backups.
//!
//! Two rules matter most. A tool that has run is never run again, so another
//! service gets a plain summary of what was done instead of the old messages.
//! And text that was meant for an AI on this PC goes online only if the person
//! allowed that.

use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, PoisonError};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use super::http::{self, Server};
use super::trouble::{Failure, Kind};
use super::{
    Ai, Conversation, Destination, EYES, Event, Format, Model, NO_LOCAL_MODEL, Reply, ToolResult,
    Wire, anthropic, choose, describe, history, models, ollama, openai, shorten, unwrap,
    with_tools, wrap,
};
use crate::act::Mode;
use crate::config::{self, Config, Provider, Settings};
use crate::keys::{self, Status, Verdict};
use crate::pc;
use crate::services::{self, Group, Service};

/// One service that may work on the task.
#[derive(Clone)]
pub struct Route {
    pub config: Config,
    pub place: String,
    pub service: &'static Service,
    /// The address and key of a test server.
    #[cfg(test)]
    pub test: Option<(String, Option<String>)>,
}

impl Route {
    pub fn new(config: &Config) -> Result<Self> {
        Ok(Self {
            config: config.clone(),
            place: config.place()?,
            service: services::of(config),
            #[cfg(test)]
            test: None,
        })
    }

    /// What the person calls it.
    pub fn name(&self) -> String {
        match self.service.group {
            Group::Other => {
                let host = self.place.split_once("://").map_or(&*self.place, |p| p.1);
                let usual = host.strip_suffix(":443").or(host.strip_suffix(":80"));
                usual.unwrap_or(host).into()
            }
            _ => self.service.name.into(),
        }
    }

    /// The keys to try, best first. `None` means: ask without a key.
    fn keys(&self, all: bool) -> Result<Vec<Option<u32>>> {
        #[cfg(test)]
        if self.test.is_some() {
            return Ok(vec![None]);
        }
        let ids = keys::usable(&self.place, all)?;
        if ids.is_empty() && config::key_ids(&self.place)?.is_empty() {
            return Ok(vec![None]);
        }
        Ok(ids.into_iter().map(Some).collect())
    }

    pub fn connect(&self, key: Option<u32>) -> Result<Server> {
        let key = match key {
            Some(id) => config::read_key(&self.place, id)?,
            None => None,
        };
        #[cfg(test)]
        if let Some((base, key)) = &self.test {
            return self.reach(base, key.clone());
        }
        self.connect_with(key)
    }

    pub fn connect_with(&self, key: Option<String>) -> Result<Server> {
        // The configured address is ignored for Anthropic, so that its key can
        // never be sent to a server that was meant for another provider.
        let base = match self.config.provider {
            Provider::Anthropic => anthropic::URL,
            Provider::OpenAiCompatible => &self.config.base_url,
        };
        self.reach(base, key)
    }

    fn reach(&self, base: &str, key: Option<String>) -> Result<Server> {
        let server = match self.config.provider {
            Provider::Anthropic => anthropic::server(base, key)?,
            Provider::OpenAiCompatible => openai::server(base, key)?,
        };
        Ok(server.named(&self.name()))
    }

    /// With the key that a task would use. For questions about the service.
    pub fn connect_usual(&self) -> Result<Server> {
        let key = match self.keys(false)?.first() {
            Some(key) => *key,
            None => *self.keys(true)?.first().ok_or_else(|| self.all_off())?,
        };
        self.connect(key)
    }

    fn all_off(&self) -> Failure {
        let name = self.name();
        let message = format!("all your keys for {name} are switched off; turn one on in Keys");
        Failure::new(Kind::NeedsKey, message)
    }

    fn is_local(&self) -> bool {
        self.config.provider != Provider::Anthropic
            && openai::server(&self.config.base_url, None).is_ok_and(|s| s.is_local())
    }

    /// Whether the person thinks of it as an AI on this PC.
    pub fn looks_here(&self) -> bool {
        self.is_local()
            && !self.service.passes_on()
            && !ollama::has_online_name(self.config.model.trim())
    }
}

/// The AI to use, and who may take over.
#[derive(Clone)]
pub struct Plan {
    /// Never empty. The first is the one the person chose.
    pub routes: Vec<Route>,
    pub leave_pc: bool,
}

impl Plan {
    pub fn new(settings: &Settings) -> Result<Self> {
        let mut routes = vec![Route::new(&settings.ai)?];
        routes.extend(settings.backups().filter_map(|c| Route::new(c).ok()));
        Ok(Self {
            routes,
            leave_pc: settings.leave_pc,
        })
    }
}

/// The models that refused a picture, by place and name. Most services do not
/// say beforehand. Kept until AnyGuide is closed, so that the person is not
/// asked for a picture again that nobody can look at.
static BLIND: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

fn blind() -> std::sync::MutexGuard<'static, Vec<(String, String)>> {
    BLIND.lock().unwrap_or_else(PoisonError::into_inner)
}

const UNSEEN: &str = "[You cannot see pictures, so this one was not shown to you. Use read_window \
or ask the person what they see.]";

/// Whether a picture in the question may be why it failed.
fn may_be_the_picture(failure: &Failure) -> bool {
    let about = failure.message.to_lowercase();
    let says_so = ["image", "vision", "multimodal", "modalit"]
        .iter()
        .any(|word| about.contains(word));
    let refused = matches!(failure.status, Some(400 | 404 | 413 | 415 | 422));
    refused || (says_so && failure.status.is_some())
}

/// Which service, with which of its keys.
type Turn = (usize, Option<u32>);

pub struct Relay<'a> {
    pub talk: &'a mut Conversation,
    pub plan: Plan,
    system: String,
    tools: Value,
    mode: Mode,
    now: Option<Turn>,
    /// The turn that gave the last answer.
    served: Option<Turn>,
    wire: Option<Box<dyn Wire>>,
    /// The calls in the last reply: their ids, and what they do in words.
    calls: Vec<(String, String)>,
    /// The person chose an AI on this PC, even if it has not answered yet.
    meant_for_here: bool,
    /// The first question of this run has not been asked yet.
    starting: bool,
    /// A backup was passed over, because text must not leave this PC.
    held_back: bool,
}

/// What went wrong while one question was asked.
#[derive(Default)]
struct Tried {
    turns: Vec<Turn>,
    /// Services where another key would not help.
    routes: Vec<usize>,
    first: Option<(usize, Failure)>,
    retried: bool,
}

impl<'a> Relay<'a> {
    pub fn new(
        talk: &'a mut Conversation,
        plan: Plan,
        system: String,
        tools: Value,
        mode: Mode,
    ) -> Self {
        Self {
            meant_for_here: plan.routes[0].looks_here(),
            talk,
            plan,
            system,
            tools,
            mode,
            now: None,
            served: None,
            wire: None,
            calls: Vec::new(),
            starting: true,
            held_back: false,
        }
    }

    /// Whether text would leave this PC against the person's wish.
    fn is_private(&self) -> bool {
        (self.talk.private || self.meant_for_here) && !self.plan.leave_pc
    }

    /// The service that is working on this conversation.
    fn usual(&self) -> usize {
        let routes = &self.plan.routes;
        let stay = self.talk.stay.as_ref();
        let found = routes.iter().position(|r| Some(&r.place) == stay);
        found.unwrap_or(0)
    }

    /// The best turn that was not tried yet.
    fn next(&mut self, tried: &Tried) -> Result<Option<Turn>> {
        let usual = self.now.map_or_else(|| self.usual(), |(route, _)| route);
        let others = (0..self.plan.routes.len()).filter(|i| *i != usual);
        for at in [usual].into_iter().chain(others) {
            let route = &self.plan.routes[at];
            if tried.routes.contains(&at) {
                continue;
            }
            if !route.looks_here() && self.is_private() {
                self.held_back = true;
                continue;
            }
            let keys = route.keys(false)?.into_iter().map(|key| (at, key));
            if let Some(turn) = keys.into_iter().find(|turn| !tried.turns.contains(turn)) {
                return Ok(Some(turn));
            }
        }
        if !tried.turns.is_empty() {
            return Ok(None);
        }
        // Nothing is ready. A rest may have been a wrong guess, so the AI that
        // the person chose gets a chance before they are told no.
        let keys = self.plan.routes[usual].keys(true)?;
        match keys.first() {
            Some(key) => Ok(Some((usual, *key))),
            None => Err(self.plan.routes[usual].all_off().into()),
        }
    }

    /// Asks once, after getting in touch with the service if necessary.
    fn attempt(&mut self, stop: &AtomicBool, on_event: &mut dyn FnMut(Event)) -> Result<Reply> {
        if self.wire.is_none() {
            let wire = self.open(stop, on_event)?;
            self.wire = Some(wire);
        }
        let wire = self.wire.as_mut().expect("just opened");
        wire.ask(&mut self.talk.history, stop)
    }

    /// Finds out what kind of server this is and which model to use.
    fn open(
        &mut self,
        stop: &AtomicBool,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<Box<dyn Wire>> {
        let (at, key) = self.now.expect("a turn was chosen");
        let route = self.plan.routes[at].clone();
        let config = &route.config;
        let server = route.connect(key)?;
        let ollama = match config.provider {
            Provider::Anthropic => None,
            Provider::OpenAiCompatible => ollama::find(&server, stop)?,
        };
        let format = match config.provider {
            Provider::Anthropic => Format::Anthropic,
            _ if ollama.is_some() => Format::Ollama,
            _ => Format::OpenAi,
        };
        let kept = self.talk.ai.as_ref().filter(|ai| ai.config == *config);
        let model = match (config.model.trim(), kept) {
            ("", Some(ai)) => ai.model.clone(),
            ("", None) => {
                on_event(Event::Thinking);
                let found = models(&server, stop)?;
                let model = match &ollama {
                    Some(ollama) => with_tools(ollama, &found, stop)?
                        .into_iter()
                        .next()
                        .context(NO_LOCAL_MODEL)?,
                    None => choose(config.provider, &found, server.is_local())?,
                };
                on_event(Event::Said(format!("Using the AI model {model}.")));
                model
            }
            (model, _) => model.to_owned(),
        };
        let (mut context, mut sees) = (None, true);
        let mut goes = match route.is_local() && !route.service.passes_on() {
            true => Destination::Unknown,
            false => Destination::Elsewhere,
        };
        if let Some(ollama) = &ollama {
            let details = ollama.details(&model, stop)?;
            if !ollama::can_use_tools(&details) {
                let others = with_tools(ollama, &models(&server, stop)?, stop)?;
                let advice = match others.is_empty() {
                    true => NO_LOCAL_MODEL.into(),
                    false => format!("choose one of these in the settings: {}", others.join(", ")),
                };
                bail!(
                    "{model} cannot use tools, which AnyGuide needs to see your screen; {advice}"
                );
            }
            context = Some(ollama.context(&model, &details));
            sees = ollama::can_see(&details);
            if goes == Destination::Unknown {
                goes = match ollama::has_online_name(&model) || ollama::runs_online(&details) {
                    true => Destination::Elsewhere,
                    false => Destination::ThisPc,
                };
            }
        }
        if at != 0 && goes != Destination::ThisPc && self.is_private() {
            return Err(kept_here(&route.name()));
        }
        let ai = Ai {
            config: config.clone(),
            format,
            place: route.place.clone(),
            model: model.clone(),
            mode: self.mode,
        };
        let moved = self
            .talk
            .ai
            .as_ref()
            .is_none_or(|old| old.place != ai.place);
        let leaves = goes == Destination::Elsewhere || (moved && goes == Destination::Unknown);
        if leaves && self.talk.private && !self.plan.leave_pc {
            // The chosen AI may be used, but not for what was said before.
            self.talk.forget(on_event);
        }
        self.talk.switch_to(ai, goes);
        if goes == Destination::Elsewhere {
            // Either it is allowed, or the chosen AI turned out to be online.
            self.meant_for_here = false;
        }
        // Changing it later would make Ollama load the model again.
        let history = &mut self.talk.history;
        history.context = history.context.or(context);
        let server = ollama.map_or(server, ollama::Found::into_server);
        sees &= !blind().contains(&(route.place.clone(), model.clone()));
        let (mut system, mut tools) = (self.system.clone(), self.tools.clone());
        if sees {
            system = format!("{system}\n\n{EYES}");
        } else if let Some(tools) = tools.as_array_mut() {
            tools.retain(|tool| !pc::NEED_EYES.iter().any(|name| tool["name"] == *name));
        }
        let (system, tools) = (&system, &tools);
        Ok(match format {
            Format::Anthropic => Box::new(anthropic::Anthropic::new(server, &model, system, tools)),
            Format::OpenAi => {
                let one_call = route.service.one_call;
                Box::new(openai::OpenAi::new(server, &model, system, tools, one_call))
            }
            Format::Ollama => Box::new(ollama::Ollama::new(server, &model, system, tools)),
        })
    }

    /// Writes down how it went with the key that was used.
    fn note(&self, verdict: Verdict, on_event: &mut dyn FnMut(Event)) {
        let Some((at, Some(id))) = self.now else {
            return;
        };
        let route = &self.plan.routes[at];
        let name = self.key_name((at, Some(id)));
        if keys::note(&route.place, id, verdict) {
            on_event(Event::Said(format!(
                "{} has not accepted {name} {} times in a row, so AnyGuide switched this key \
                 off. You can fix it under Keys in the settings.",
                route.name(),
                keys::MAX_REJECTIONS
            )));
        }
    }

    /// "Key 2", or what the person called it.
    fn key_name(&self, (at, key): Turn) -> String {
        let saved = keys::list(&self.plan.routes[at].place).unwrap_or_default();
        let position = saved.iter().position(|s| Some(s.info.id) == key);
        position.map_or("your key".into(), |i| saved[i].name(i))
    }

    /// Goes on with another turn, and says why.
    fn change(&mut self, why: &str, to: Turn, on_event: &mut dyn FnMut(Event)) {
        let name = self.plan.routes[to.0].name();
        let same = self.now.is_none_or(|(at, _)| at == to.0);
        let next = match to.0 {
            _ if same => self.key_name(to),
            0 => name,
            _ => format!("{name}, your backup AI"),
        };
        on_event(Event::Said(format!("{why} Going on with {next}.")));
        self.now = Some(to);
        self.served = None;
        self.wire = None;
    }

    /// Chooses who answers the first question, and says if that is not the one
    /// that the person would expect.
    fn begin(&mut self, on_event: &mut dyn FnMut(Event)) -> Result<()> {
        let usual = self.usual();
        let turn = self.next(&Tried::default())?.expect("nothing was tried");
        let route = &self.plan.routes[usual];
        let saved = keys::list(&route.place).unwrap_or_default();
        let skipped = saved.iter().enumerate().filter(|(_, key)| {
            key.info.on && key.info.status == Status::Rejected && Some(key.info.id) != turn.1
        });
        for (i, key) in skipped {
            on_event(Event::Said(format!(
                "{} did not accept {} before, so it is left out. You can fix it under Keys in \
                 the settings.",
                route.name(),
                key.name(i)
            )));
        }
        if turn.0 != usual {
            let why = format!("No key for {} can be used right now.", route.name());
            self.now = Some((usual, None));
            self.change(&why, turn, on_event);
        }
        self.now = Some(turn);
        Ok(())
    }

    /// Takes the pictures out of the conversation if one may be why the AI
    /// refused it. Returns the model if it now counts as one that cannot see.
    fn look_away(&mut self, failure: &Failure) -> Option<Option<(String, String)>> {
        let ai = self.talk.ai.as_ref()?;
        // Those models can all see, and their signed thinking must stay valid.
        if ai.format == Format::Anthropic || !may_be_the_picture(failure) {
            return None;
        }
        let model = (ai.place.clone(), ai.model.clone());
        if !history::drop_pictures(&mut self.talk.history.messages, 0, UNSEEN) {
            return None;
        }
        // It gets other tools and rules now.
        self.wire = None;
        // Too much at once says nothing about its eyes.
        if failure.kind == Kind::TooLong {
            return Some(None);
        }
        blind().push(model.clone());
        Some(Some(model))
    }

    /// Decides what to do after a failure. An error means: give up.
    fn recover(
        &mut self,
        failure: Failure,
        tried: &mut Tried,
        stop: &AtomicBool,
        on_event: &mut dyn FnMut(Event),
    ) -> Result<()> {
        let now = self.now.expect("a turn was chosen");
        let key = self.key_name(now);
        if failure.kind.concerns_key() {
            self.note(failure.verdict(), on_event);
        }
        self.held_back |= failure.kind == Kind::KeptHere;
        if !failure.kind.can_be_taken_over() {
            return Err(self.give_up(now.0, failure, tried));
        }
        tried.turns.push(now);
        if !failure.kind.is_about_key() {
            tried.routes.push(now.0);
        }
        let next = self.next(tried)?;
        let pause = http::pause(&failure).filter(|_| !tried.retried);
        if let Some(wait) = pause
            // Another key is quicker than waiting for this one.
            && (failure.kind != Kind::TooMany || next.is_none())
        {
            tried.retried = true;
            tried.turns.pop();
            tried.routes.retain(|route| *route != now.0);
            return http::sleep(wait, stop);
        }
        let Some(next) = next else {
            return Err(self.give_up(now.0, failure, tried));
        };
        let why = in_short(failure.kind, &self.plan.routes[now.0].name(), &key);
        tried.first.get_or_insert((now.0, failure));
        tried.retried = false;
        self.change(&why, next, on_event);
        Ok(())
    }

    /// The person hears about the AI they chose first, then about the last one.
    fn give_up(&mut self, at: usize, failure: Failure, tried: &mut Tried) -> anyhow::Error {
        let last = self.plan.routes[at].name();
        let hint = match self.held_back {
            true => {
                ". A backup AI could go on, but it is online, and you have not allowed the text \
                 to leave this PC"
            }
            false => "",
        };
        match tried.first.take() {
            Some((first, why)) if first != at => {
                let message =
                    format!("{why}. {last}, your backup AI, did not work either: {failure}{hint}");
                Failure { message, ..why }.into()
            }
            _ => {
                let message = format!("{failure}{hint}");
                Failure { message, ..failure }.into()
            }
        }
    }
}

fn in_short(kind: Kind, name: &str, key: &str) -> String {
    match kind {
        Kind::Rejected => format!("{name} did not accept {key}."),
        Kind::Suspended => format!("{name} closed or paused the account of {key}."),
        Kind::NoCredit => format!("{name} says there is no credit left for {key}."),
        Kind::DailyLimit | Kind::TooMany => format!("The limit of {key} at {name} is reached."),
        Kind::NeedsKey => format!("{name} needs an API key."),
        Kind::NotAllowed => format!("{name} does not allow this with your key."),
        Kind::ModelGone => format!("{name} does not have the chosen AI model any more."),
        Kind::Unreachable => format!("{name} cannot be reached."),
        Kind::NoMemory => "This PC does not have enough free memory for the AI model.".into(),
        Kind::KeptHere => format!("{name} may send text over the internet."),
        _ => format!("{name} has a problem right now."),
    }
}

impl Model for Relay<'_> {
    fn ask(&mut self, stop: &AtomicBool, on_event: &mut dyn FnMut(Event)) -> Result<Reply> {
        if std::mem::take(&mut self.starting) {
            self.begin(on_event)?;
        }
        let mut tried = Tried::default();
        let mut was_empty = false;
        let mut suspect = None;
        loop {
            let error = match self.attempt(stop, on_event) {
                // Some models send nothing now and then.
                Ok(reply) if reply.is_empty() && !was_empty => {
                    was_empty = true;
                    if let Some(hint) = reply.hint {
                        on_event(Event::Said(hint));
                    }
                    continue;
                }
                Ok(reply) => {
                    if let Some((_, model)) = suspect.take() {
                        on_event(Event::Said(format!(
                            "The AI model {model} cannot look at pictures, so I go on without \
                             them. You can choose one that can see in the settings."
                        )));
                    }
                    if self.served != self.now {
                        self.served = self.now;
                        self.note(Verdict::Served, on_event);
                    }
                    let words = |args: &Result<Value, String>| args.clone().unwrap_or_default();
                    let calls = reply.calls.iter();
                    let calls = calls.map(|c| (c.id.clone(), describe(&c.name, &words(&c.args))));
                    self.calls = calls.collect();
                    return Ok(reply);
                }
                Err(error) => error,
            };
            // Stop, or something that only the person can change.
            let failure = error.downcast::<Failure>()?;
            if let Some(model) = suspect.take() {
                // It failed without the picture too, so that was not the reason.
                blind().retain(|blind| *blind != model);
            } else if let Some(model) = self.look_away(&failure) {
                suspect = model;
                continue;
            }
            self.recover(failure, &mut tried, stop, on_event)?;
        }
    }

    fn add(&mut self, results: &[ToolResult]) {
        let wire = self.wire.as_ref().expect("it just answered");
        wire.add(&mut self.talk.history, results);
        for result in results.iter().filter(|r| !r.skipped) {
            let call = self.calls.iter().find(|(id, _)| *id == result.id);
            let what = call.map_or(result.name.clone(), |(_, what)| what.clone());
            let text = match result.picture {
                // The picture itself is not passed on to another AI.
                Some(_) => "a picture was taken; to see it, take a new one",
                None => unwrap(&result.text),
            };
            self.talk.notes.push(Note::Step {
                what,
                result: text.into(),
                failed: result.failed,
            });
        }
    }
}

/// What happened in a conversation, in words that any AI understands.
pub enum Note {
    Asked(String),
    Step {
        what: String,
        result: String,
        failed: bool,
    },
    Said(String),
}

/// Results of older steps are no longer true, and only take up space.
const RESULTS_KEPT: usize = 4;
const NOTES_KEPT: usize = 40;

/// The messages for an AI that has not seen this conversation. The last thing
/// in `notes` that was asked is what the person wants now.
pub fn retell(notes: &[Note]) -> Option<Value> {
    let asked = |note: &Note| matches!(note, Note::Asked(_));
    let last = notes.iter().rposition(asked)?;
    let Note::Asked(goal) = &notes[last] else {
        return None;
    };
    if notes.len() == 1 {
        return Some(json!({ "role": "user", "content": goal }));
    }
    let mut lines = Vec::new();
    let mut steps = 0;
    for note in notes.iter().rev().take(NOTES_KEPT) {
        lines.push(match note {
            Note::Asked(goal) => format!("- The person asked: {}", shorten(goal, 1_000)),
            Note::Said(words) => format!("- You told the person: {}", shorten(words, 1_000)),
            Note::Step {
                what,
                result,
                failed,
            } => {
                steps += 1;
                let how = if *failed { "Failed" } else { "Done" };
                let room = if steps == 1 { 3_000 } else { 400 };
                match steps <= RESULTS_KEPT {
                    true => format!("- {how}: {what}\n{}", wrap(&shorten(result, room))),
                    false => format!("- {how}: {what}"),
                }
            }
        });
    }
    if notes.len() > NOTES_KEPT {
        lines.push("- (Earlier things are left out.)".into());
    }
    lines.reverse();
    let content = format!(
        "{goal}\n\nAnother AI model worked on this conversation and had to stop because of a \
         technical problem. Go on from where it stopped. This is what happened so far, oldest \
         first:\n{}\n\nThe steps marked as done really happened. Do not do them again. Look at \
         the window before the next step, because it may have changed.",
        lines.join("\n")
    );
    Some(json!({ "role": "user", "content": content }))
}

/// For a service that must not be used, although it could.
pub fn kept_here(name: &str) -> anyhow::Error {
    let message = format!("{name} may send text over the internet, which you have not allowed");
    anyhow!(Failure::new(Kind::KeptHere, message))
}
