//! What the settings, keys and backups screens know and how that changes. No
//! windows or threads here, so all of it can be tested.

use super::ai::{self, Choice, Model, Shelf};
use super::state::sentence;
use crate::brain::Destination;
use crate::config::{self, Config};
use crate::keys::{Info, Saved, Status, Verdict};
use crate::services::{Key, KeyCheck, Service};

pub enum Models {
    Unknown,
    Looking,
    Found(Vec<Model>),
    Failed(String),
}

/// How far the key that was typed has come.
#[derive(Debug)]
pub enum Adding {
    Typing,
    Checking,
    /// It was not added. With a key, the person may keep it anyway.
    Stopped {
        why: String,
        keep: Option<(String, Verdict)>,
    },
}

pub enum Test {
    None,
    Running,
    Worked(String),
    Failed(String),
}

/// The settings screen. The AI chosen here counts only after Save. Keys are
/// saved one by one, because each is checked first.
pub struct Settings {
    /// What is in the settings file.
    pub saved: config::Settings,
    pub choice: Choice,
    /// What was filled in for other services since the screen was opened.
    drafts: Vec<Choice>,
    /// The saved keys of the chosen service.
    pub keys: Vec<Saved>,
    /// Held only while it is being typed, and cleared as soon as it is saved.
    pub key: String,
    pub adding: Adding,
    /// Tells the answer about another key apart from the current one.
    pub attempt: u32,
    pub models: Models,
    /// The person would rather type the model's name than pick it.
    pub typing_model: bool,
    /// Tells a slow answer about another server apart from the current one.
    pub lookup: u32,
    /// Where what is read goes. Unknown until the server was asked.
    pub destination: Destination,
    /// The same as `lookup`, for the destination.
    pub check: u32,
    pub test: Test,
    pub note: Option<String>,
    /// Whether the saved settings are enough to start a job.
    pub ready: bool,
}

impl Settings {
    pub fn new(saved: config::Settings, keys: Vec<Saved>) -> Self {
        let mut settings = Self {
            choice: Choice::new(&saved.ai),
            saved,
            drafts: Vec::new(),
            keys,
            key: String::new(),
            adding: Adding::Typing,
            attempt: 0,
            models: Models::Unknown,
            typing_model: false,
            lookup: 0,
            destination: Destination::Unknown,
            check: 0,
            test: Test::None,
            note: None,
            ready: false,
        };
        settings.ready = settings.missing().is_none();
        settings
    }

    /// Goes back to what is saved.
    pub fn reset(&mut self) {
        self.choice = Choice::new(&self.saved.ai);
        self.drafts.clear();
        self.stop_adding();
        self.test = Test::None;
    }

    /// Shows another service, with what is known about it.
    pub fn pick(&mut self, service: &'static Service) {
        self.note = None;
        if self.choice.service == service {
            return;
        }
        let drafted = self.drafts.iter().position(|d| d.service == service);
        let next = match drafted.map(|i| self.drafts.remove(i)) {
            Some(draft) => draft,
            None => {
                let known = self.saved.known.iter().map(Choice::new);
                let new = || Choice::new(&Config::at(service));
                let mut known = known.filter(|c| c.service == service);
                known.next().unwrap_or_else(new)
            }
        };
        let old = std::mem::replace(&mut self.choice, next);
        self.drafts.push(old);
        self.keys.clear();
        self.stop_adding();
        self.test = Test::None;
    }

    /// Forgets the key that was typed, and any check of it.
    pub fn stop_adding(&mut self) {
        self.attempt += 1;
        self.key.clear();
        self.adding = Adding::Typing;
    }

    /// Whether the model is picked from a list rather than typed.
    pub fn picking(&self) -> bool {
        !self.typing_model && matches!(self.models, Models::Found(_))
    }

    /// A program on this PC wants no key, unless it passes text on.
    pub fn takes_key(&self) -> bool {
        self.choice.service.takes_key() || !self.keys.is_empty()
    }

    /// Whether the AI shown is the one that is used already.
    pub fn in_use(&self) -> bool {
        self.choice.place() == self.saved.ai.place().ok()
    }

    /// For when the list no longer fits the server address.
    pub fn forget_models(&mut self) {
        self.lookup += 1;
        self.models = Models::Unknown;
    }

    /// Claims nothing until a new answer arrives, and returns its number.
    pub fn forget_destination(&mut self) -> u32 {
        self.check += 1;
        self.destination = Destination::Unknown;
        self.check
    }

    pub fn found_destination(&mut self, check: u32, found: Destination) {
        if check == self.check {
            self.destination = found;
        }
    }

    /// Marks a new lookup and returns its number, or nothing if it is too
    /// early to ask.
    pub fn look_up_models(&mut self) -> Option<u32> {
        // Any answer still on its way is about something else now.
        self.lookup += 1;
        if self.missing().is_some() {
            self.models = Models::Unknown;
            return None;
        }
        self.models = Models::Looking;
        Some(self.lookup)
    }

    pub fn found_models(&mut self, lookup: u32, result: Result<Vec<String>, String>) {
        if lookup != self.lookup {
            return;
        }
        self.models = match result {
            Ok(names) if names.is_empty() => Models::Failed(
                "This server has no models yet. Download one there, then look again.".into(),
            ),
            Ok(names) => {
                let any = self.choice.may_choose().then(Model::default);
                let names = names.into_iter().map(Model);
                Models::Found(any.into_iter().chain(names).collect())
            }
            Err(error) => Models::Failed(sentence(&error)),
        };
    }

    /// What still has to be filled in before the service can be asked anything.
    pub fn missing(&self) -> Option<String> {
        let service = self.choice.service;
        if self.choice.config().base_url.is_empty() {
            return Some("Type the server address first.".into());
        }
        if self.choice.place().is_none() {
            return Some("The address must look like https://example.com/v1.".into());
        }
        if service.key == Key::Needed && self.keys.is_empty() {
            return Some(format!("Add your {} key first.", service.name));
        }
        if !self.keys.is_empty() && self.keys.iter().all(|k| !k.info.on) {
            let name = ai::name_of(&self.choice.config());
            return Some(format!(
                "All your {name} keys are switched off. Turn one on under Keys."
            ));
        }
        None
    }

    /// What still has to be filled in before a task can be given to this AI.
    pub fn incomplete(&self) -> Option<String> {
        let no_model = !self.choice.may_choose() && self.choice.model.0.trim().is_empty();
        let choose = || "Choose a model first. This service offers several.".into();
        self.missing().or_else(|| no_model.then(choose))
    }

    /// Says truthfully who gets to see what AnyGuide reads.
    pub fn privacy(&self) -> String {
        let name = ai::name_of(&self.choice.config());
        let service = self.choice.service;
        let first = if service.passes_on() {
            format!("{name} runs on this PC, but sends what AnyGuide reads to online services.")
        } else if !service.has_address() {
            format!("What AnyGuide reads is sent to {name}.")
        } else if !self.choice.stays_here() {
            "What AnyGuide reads is sent to this server.".into()
        } else {
            match self.destination {
                Destination::ThisPc => "What AnyGuide reads stays on this PC.",
                Destination::Elsewhere => {
                    "This model runs online. What AnyGuide reads is sent over the internet."
                }
                Destination::Unknown => {
                    "What AnyGuide reads goes to this server. It may send it on over the internet."
                }
            }
            .into()
        };
        let keys = match self.takes_key() {
            true => " Windows keeps your keys.",
            false => "",
        };
        format!("{first}{}{keys}", self.backup_privacy())
    }

    fn backup_privacy(&self) -> String {
        let place = self.choice.place();
        let backups = self.saved.backups().map(Choice::new);
        let others = backups.filter(|c| c.place() != place);
        let (unsure, online): (Vec<Choice>, Vec<Choice>) = others
            .filter(|c| !(c.is_on_this_pc() && c.service.id == "ollama"))
            .partition(Choice::is_on_this_pc);
        let names = |choices: &[Choice]| {
            let names = choices.iter().map(|c| ai::name_of(&c.config()));
            names.collect::<Vec<_>>().join(" or ")
        };
        let stays = self.choice.is_on_this_pc() && !self.saved.leave_pc;
        let mut text = String::new();
        if stays {
            if !online.is_empty() {
                let names = names(&online);
                text = format!(" It is not sent to {names}, because you have not allowed that.");
            }
            if !unsure.is_empty() {
                let names = names(&unsure);
                text += &format!(" It is sent to {names} only if that surely stays on this PC.");
            }
        } else if !online.is_empty() || !unsure.is_empty() {
            let names = names(&[online, unsure].concat());
            text = format!(" If this AI stops working, it is sent to {names}.");
        }
        text
    }
}

/// The screen with all keys.
#[derive(Default)]
pub struct KeyPage {
    pub shelves: Vec<Shelf>,
    /// Keys that are being checked, by place and number.
    pub checking: Vec<(String, u32)>,
    /// The key that is being changed.
    pub open: Option<(String, u32)>,
    /// The person was asked whether to remove it.
    pub removing: bool,
    /// The service that gets a new key.
    pub adding_to: Option<Config>,
    /// The new name of the open key.
    pub label: String,
}

impl KeyPage {
    /// Keys whose last check is too old.
    pub fn stale(&self, now: u64) -> Vec<(Config, u32)> {
        self.to_check(|key| key.info.is_stale(now))
    }

    /// Nothing is asked where that would use up credit.
    pub fn to_check(&self, which: impl Fn(&Saved) -> bool) -> Vec<(Config, u32)> {
        let free = |s: &&Shelf| s.service.check != KeyCheck::Never;
        let mut found = Vec::new();
        for shelf in self.shelves.iter().filter(free) {
            let keys = shelf.keys.iter().filter(|key| which(key));
            let keys = keys.filter(|k| !self.is_checking(&shelf.place, k.info.id));
            found.extend(keys.map(|key| (shelf.config.clone(), key.info.id)));
        }
        found
    }

    pub fn is_checking(&self, place: &str, id: u32) -> bool {
        let same = |(p, i): &(String, u32)| p == place && *i == id;
        self.checking.iter().any(same)
    }

    pub fn is_open(&self, place: &str, id: u32) -> bool {
        let same = |(p, i): &(String, u32)| p == place && *i == id;
        self.open.as_ref().is_some_and(same)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Good,
    Plain,
    Wait,
    Bad,
}

/// The state of a key in a few words. `clock` turns a time into words.
pub fn key_status(
    info: &Info,
    checking: bool,
    now: u64,
    clock: impl Fn(u64) -> String,
) -> (Tone, String) {
    if checking {
        return (Tone::Plain, "Checking...".into());
    }
    if info.switched_off_for_them && !info.on {
        return (Tone::Bad, "Not accepted, so switched off".into());
    }
    if !info.on {
        return (Tone::Plain, "Switched off".into());
    }
    if let Some(until) = info.rest_until.filter(|until| *until > now) {
        let about = if info.rest_is_guess { "about " } else { "" };
        let text = format!("Limit reached until {about}{}", clock(until));
        return (Tone::Wait, text);
    }
    match info.status {
        Status::Rejected => (Tone::Bad, "Not accepted".into()),
        Status::Working => (Tone::Good, "Working".into()),
        Status::New if info.cannot_check => (Tone::Plain, "Saved, not checked".into()),
        Status::New if !info.reason.is_empty() => (Tone::Plain, "Could not check".into()),
        Status::New => (Tone::Plain, "Not checked yet".into()),
    }
}

/// How many keys of a service are fine, resting, or need a look.
pub fn summary(keys: &[Saved], now: u64) -> Vec<(Tone, String)> {
    let tone = |key: &Saved| key_status(&key.info, false, now, |_| String::new()).0;
    let count = |t: Tone| keys.iter().filter(|key| tone(key) == t).count();
    let some = |t: Tone, one: &str, more: &str| match count(t) {
        0 => None,
        1 => Some((t, format!("1 {one}"))),
        n => Some((t, format!("{n} {more}"))),
    };
    let parts = [
        some(Tone::Good, "working", "working"),
        some(Tone::Wait, "resting", "resting"),
        some(Tone::Bad, "needs a look", "need a look"),
    ];
    parts.into_iter().flatten().collect()
}

/// For keys that cannot be checked for free. Nothing is wrong with them.
pub fn cannot_check(name: &str) -> String {
    format!(
        "{name} has no free way to check a key. AnyGuide will know after it is used for the \
         first time. Nothing is wrong with the key."
    )
}

pub fn ago(then: u64, now: u64) -> String {
    let seconds = now.saturating_sub(then);
    let (count, unit) = match seconds {
        0..60 => return "just now".into(),
        60..3600 => (seconds / 60, "minute"),
        3600..86_400 => (seconds / 3600, "hour"),
        _ => (seconds / 86_400, "day"),
    };
    let s = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{s} ago")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::by_id;

    fn settings(id: &str) -> Settings {
        let mut saved = config::Settings::default();
        saved.choose(Config::at(by_id(id).unwrap()));
        Settings::new(saved, Vec::new())
    }

    fn key(id: u32) -> Saved {
        let mut info = Info::default();
        info.id = id;
        Saved {
            info,
            ending: "1234".into(),
        }
    }

    #[test]
    fn a_late_model_list_is_ignored() {
        let mut s = settings("ollama");
        let old = s.look_up_models().unwrap();
        s.choice.address = "http://elsewhere".into();
        let new = s.look_up_models().unwrap();
        s.found_models(old, Ok(vec!["wrong".into()]));
        assert!(matches!(s.models, Models::Looking));
        s.found_models(new, Ok(vec!["right".into()]));
        assert!(s.picking());
    }

    #[test]
    fn an_old_answer_never_claims_that_text_stays_here() {
        let mut s = settings("ollama");
        let old = s.forget_destination();
        let new = s.forget_destination();
        s.found_destination(old, Destination::ThisPc);
        assert_eq!(s.destination, Destination::Unknown);
        s.found_destination(new, Destination::Elsewhere);
        assert_eq!(s.destination, Destination::Elsewhere);
    }

    #[test]
    fn an_online_ai_needs_a_key_and_a_local_one_does_not() {
        let mut s = settings("anthropic");
        assert!(!s.ready && s.look_up_models().is_none());
        s.keys = vec![key(0)];
        assert!(s.look_up_models().is_some() && s.incomplete().is_none());
        s.keys[0].info.on = false;
        assert!(s.missing().unwrap().contains("switched off"));
        assert!(settings("ollama").ready && !settings("ollama").takes_key());
        // It is on this PC, but it passes everything on.
        assert!(!settings("freellmapi").ready && settings("freellmapi").takes_key());
    }

    #[test]
    fn a_model_is_never_guessed_where_that_could_cost_money() {
        for (id, guesses) in [("ollama", true), ("anthropic", true), ("openrouter", false)] {
            let mut s = settings(id);
            s.keys = vec![key(0)];
            assert_eq!(s.incomplete().is_none(), guesses, "{id}");
            let lookup = s.look_up_models().unwrap();
            s.found_models(lookup, Ok(vec!["demo".into()]));
            let Models::Found(list) = &s.models else {
                panic!("no list")
            };
            assert_eq!(list.contains(&Model::default()), guesses);
            s.choice.model = Model("demo".into());
            assert!(s.incomplete().is_none());
        }
    }

    #[test]
    fn what_was_filled_in_survives_a_look_at_another_service() {
        let mut s = settings("ollama");
        s.choice.model = Model("demo".into());
        s.key = "typed".into();
        s.pick(by_id("groq").unwrap());
        assert!(
            s.key.is_empty(),
            "a key is never carried to another service"
        );
        assert!(s.choice.model.0.is_empty() && !s.in_use());
        s.pick(by_id("ollama").unwrap());
        assert_eq!(s.choice.model.0, "demo");
        assert!(s.in_use());
    }

    #[test]
    fn says_truthfully_who_gets_the_text() {
        let mut s = settings("ollama");
        assert!(s.privacy().contains("may send it on"), "nobody was asked");
        s.destination = Destination::ThisPc;
        assert_eq!(s.privacy(), "What AnyGuide reads stays on this PC.");
        let groq = Config::at(by_id("groq").unwrap());
        s.saved.backups = vec![groq.place().unwrap()];
        s.saved.remember(groq);
        assert!(s.privacy().contains("not sent to Groq"));
        let studio = Config::at(by_id("lmstudio").unwrap());
        s.saved.backups.push(studio.place().unwrap());
        s.saved.remember(studio);
        assert!(s.privacy().contains("LM Studio only if"));
        s.saved.leave_pc = true;
        assert!(s.privacy().contains("stops working, it is sent to Groq"));

        assert!(settings("groq").privacy().contains("is sent to Groq"));
        let mut s = settings("freellmapi");
        s.destination = Destination::ThisPc;
        assert!(s.privacy().contains("online services"));
        assert!(!s.privacy().contains("stays"));
    }

    #[test]
    fn the_state_of_a_key_is_said_in_plain_words() {
        let clock = |t: u64| format!("<{t}>");
        let say = |info: &Info| key_status(info, false, 100, clock);
        let mut info = Info::default();
        assert_eq!(say(&info).1, "Not checked yet");
        info.reason = "no internet".into();
        assert_eq!(say(&info), (Tone::Plain, "Could not check".into()));
        info.status = Status::Working;
        assert_eq!(say(&info).0, Tone::Good);
        info.rest_until = Some(200);
        assert_eq!(say(&info), (Tone::Wait, "Limit reached until <200>".into()));
        info.rest_until = Some(99);
        assert_eq!(say(&info).1, "Working");
        info.status = Status::Rejected;
        assert_eq!(say(&info), (Tone::Bad, "Not accepted".into()));
        info.on = false;
        assert_eq!(say(&info).1, "Switched off");
        info.switched_off_for_them = true;
        assert!(say(&info).1.contains("Not accepted"));
        assert_eq!(key_status(&info, true, 100, clock).1, "Checking...");
        assert_eq!(ago(0, 59), "just now");
        assert_eq!(ago(0, 60), "1 minute ago");
        assert_eq!(ago(0, 7_300), "2 hours ago");
    }

    #[test]
    fn a_service_sums_up_its_keys() {
        let mut keys = vec![key(0), key(1), key(2), key(3)];
        keys[0].info.status = Status::Working;
        keys[1].info.status = Status::Working;
        keys[2].info.status = Status::Rejected;
        let found: Vec<_> = summary(&keys, 100).into_iter().map(|s| s.1).collect();
        assert_eq!(found, ["2 working", "1 needs a look"]);
        assert!(summary(&keys[3..], 100).is_empty());
    }

    #[test]
    fn keys_are_checked_by_themselves_only_if_that_is_free_and_due() {
        let shelf = |id: &str| {
            let config = Config::at(by_id(id).unwrap());
            Shelf {
                place: config.place().unwrap(),
                service: by_id(id).unwrap(),
                name: id.into(),
                keys: vec![key(0), key(1)],
                config,
            }
        };
        let mut page = KeyPage {
            shelves: vec![shelf("groq"), shelf("nvidia")],
            ..KeyPage::default()
        };
        page.shelves[0].keys[1].info.checked = Some(1_000);
        let due = page.stale(1_100);
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].1, 0);
        assert!(due[0].0.base_url.contains("groq"));
        page.checking = vec![(page.shelves[0].place.clone(), 0)];
        assert!(page.stale(1_100).is_empty(), "not twice at the same time");
    }
}
