//! What the window knows and how it changes. No windows or threads here, so
//! all of it can be tested.

use super::ai::{Ai, Choice, Model};
use crate::act::Mode;
use crate::brain::{Destination, Event};

/// Older lines are dropped; the person only needs the recent ones.
const MAX_LINES: usize = 50;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Welcome,
    Home,
    Settings,
}

/// Something that can be reached with Tab.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Focus {
    Continue,
    Goal,
    Mode(Mode),
    Start,
    NewTask,
    OpenSettings,
    Ai(Ai),
    Address,
    Key,
    RemoveKey,
    Model,
    ModelList,
    SwapModelEntry,
    Save,
    Back,
}

pub const MODES: [Mode; 3] = [Mode::Teach, Mode::Help, Mode::Do];

pub struct State {
    pub screen: Screen,
    pub goal: String,
    pub mode: Mode,
    pub job: Option<Job>,
    /// What AnyGuide said last. While this is set, the person is replying.
    pub answer: Option<String>,
    /// Only set while the keyboard is being used to move around.
    pub focus: Option<Focus>,
    pub settings: Settings,
    /// The shortcut Windows gave us, if any was free.
    pub hotkey: Option<&'static str>,
    /// Until the tray icon is there, closing the window means quitting.
    pub tray: bool,
}

impl State {
    pub fn new(welcomed: bool, settings: Settings) -> Self {
        Self {
            screen: if welcomed {
                Screen::Home
            } else {
                Screen::Welcome
            },
            goal: String::new(),
            mode: Mode::Teach,
            job: None,
            answer: None,
            focus: None,
            settings,
            hotkey: None,
            tray: false,
        }
    }

    pub fn working(&self) -> bool {
        self.job.as_ref().is_some_and(Job::working)
    }

    /// Starts a job if there is something to do and an AI to do it with.
    /// Without an AI it leads to the settings and keeps what was typed.
    pub fn start(&mut self) -> bool {
        let goal = self.goal.trim();
        if goal.is_empty() || self.working() {
            return false;
        }
        if !self.settings.ready {
            self.screen = Screen::Settings;
            self.focus = None;
            self.settings.note = Some("First, choose the AI that AnyGuide should use.".into());
            return false;
        }
        self.job = Some(Job::new(goal));
        true
    }

    /// Puts an ended job away, so the person can reply. After a failure what
    /// they typed is still in the box, ready to try again.
    pub fn clear_job(&mut self) {
        if self.working() {
            return;
        }
        self.answer = match self.job.take().map(|job| job.status) {
            Some(Status::Answered(answer)) => Some(answer),
            Some(Status::Stopped) => Some("You stopped this task.".into()),
            _ => return,
        };
        self.goal.clear();
    }

    /// After a failure the text stays, because it was never worked on.
    pub fn new_task(&mut self) {
        if self.working() {
            return;
        }
        let job = self.job.take();
        if !job.is_some_and(|job| matches!(job.status, Status::Failed(_))) {
            self.goal.clear();
        }
        self.answer = None;
    }

    /// Everything Tab stops at on this screen, from top to bottom.
    pub fn tab_stops(&self) -> Vec<Focus> {
        match self.screen {
            Screen::Welcome => vec![Focus::Continue],
            Screen::Home => {
                let mut stops = vec![Focus::Goal];
                stops.extend(MODES.map(Focus::Mode));
                stops.push(Focus::Start);
                if self.answer.is_some() {
                    stops.push(Focus::NewTask);
                }
                stops.push(Focus::OpenSettings);
                stops
            }
            Screen::Settings => {
                let s = &self.settings;
                let mut stops = vec![Focus::Ai(Ai::Local), Focus::Ai(Ai::Cloud)];
                if s.ai == Ai::Local {
                    stops.push(Focus::Address);
                }
                if s.takes_key() {
                    stops.push(Focus::Key);
                }
                if s.choice().key_saved {
                    stops.push(Focus::RemoveKey);
                }
                stops.push(if s.picking() {
                    Focus::ModelList
                } else {
                    Focus::Model
                });
                stops.extend([Focus::SwapModelEntry, Focus::Save, Focus::Back]);
                stops
            }
        }
    }

    pub fn move_focus(&mut self, back: bool) -> Option<Focus> {
        let stops = self.tab_stops();
        let now = self
            .focus
            .and_then(|f| stops.iter().position(|stop| *stop == f));
        let next = match (now, back) {
            (None, false) => 0,
            (None, true) => stops.len() - 1,
            (Some(i), false) => (i + 1) % stops.len(),
            (Some(i), true) => (i + stops.len() - 1) % stops.len(),
        };
        self.focus = Some(stops[next]);
        self.focus
    }
}

#[derive(PartialEq, Eq, Debug)]
pub enum Status {
    Working,
    /// Stop was pressed and the current step is ending.
    Stopping,
    Stopped,
    /// Done, or waiting for the person. Only the words themselves say which.
    Answered(String),
    /// The AI could not be reached or is not set up.
    Failed(String),
}

pub enum Line {
    Said(String),
    Step(String),
}

/// One thing the person asked for.
pub struct Job {
    pub goal: String,
    pub lines: Vec<Line>,
    pub thinking: bool,
    pub status: Status,
}

impl Job {
    pub fn new(goal: &str) -> Self {
        Self {
            goal: goal.into(),
            lines: Vec::new(),
            thinking: true,
            status: Status::Working,
        }
    }

    pub fn working(&self) -> bool {
        matches!(self.status, Status::Working | Status::Stopping)
    }

    pub fn hear(&mut self, event: Event) {
        self.thinking = event == Event::Thinking;
        match event {
            Event::Thinking => {}
            Event::Said(text) => self.lines.push(Line::Said(text)),
            Event::Step(text) => self.lines.push(Line::Step(text)),
        }
        if self.lines.len() > MAX_LINES {
            self.lines.remove(0);
        }
    }

    /// What was said after the last step. It may have come so close to the end
    /// that there was no time to read it.
    pub fn unread(&self) -> impl Iterator<Item = &str> {
        let is_step = |line: &Line| matches!(line, Line::Step(_));
        let from = self.lines.iter().rposition(is_step).map_or(0, |i| i + 1);
        self.lines[from..].iter().map(|line| match line {
            Line::Said(words) | Line::Step(words) => words.as_str(),
        })
    }

    /// Whether trying again in the same conversation would fail again.
    pub fn needs_new_task(&self) -> bool {
        // The advice in the error is the only sign of this kind of failure.
        matches!(&self.status, Status::Failed(why) if why.contains("start a new task"))
    }

    pub fn stop(&mut self) {
        if self.status == Status::Working {
            self.status = Status::Stopping;
        }
    }

    /// The first ending counts, so a late one cannot replace it.
    pub fn finish(&mut self, result: Result<String, String>) {
        self.status = match (&self.status, result) {
            (Status::Working, Ok(answer)) => Status::Answered(answer),
            (Status::Working, Err(error)) => Status::Failed(sentence(&error)),
            // Whatever came back, the person asked for this.
            (Status::Stopping, _) => Status::Stopped,
            _ => return,
        };
        self.thinking = false;
    }
}

/// Errors are written as fragments, such as "no window matches". People get a
/// sentence.
pub fn sentence(text: &str) -> String {
    let text = text.trim();
    let mut letters = text.chars();
    let Some(first) = letters.next() else {
        return "Something went wrong.".into();
    };
    let end = if text.ends_with(['.', '!', '?', '।']) {
        ""
    } else {
        "."
    };
    format!("{}{}{end}", first.to_uppercase(), letters.as_str())
}

pub enum Models {
    Unknown,
    Looking,
    Found(Vec<Model>),
    Failed(String),
}

/// The settings screen. Nothing here counts until Save.
pub struct Settings {
    pub ai: Ai,
    pub local: Choice,
    pub cloud: Choice,
    /// Held only while it is being typed, and cleared as soon as it is saved.
    pub key: String,
    pub models: Models,
    /// The person would rather type the model's name than pick it.
    pub typing_model: bool,
    /// Tells a slow answer about another server apart from the current one.
    pub lookup: u32,
    /// Where what is read goes. Unknown until the server was asked.
    pub destination: Destination,
    /// The same as `lookup`, for the destination.
    pub check: u32,
    pub note: Option<String>,
    /// Whether the saved settings are enough to start a job.
    pub ready: bool,
}

impl Settings {
    pub fn new(ai: Ai, local: Choice, cloud: Choice) -> Self {
        let mut settings = Self {
            ai,
            local,
            cloud,
            key: String::new(),
            models: Models::Unknown,
            typing_model: false,
            lookup: 0,
            destination: Destination::Unknown,
            check: 0,
            note: None,
            ready: false,
        };
        settings.ready = settings.missing().is_none();
        settings
    }

    pub fn choice(&self) -> &Choice {
        match self.ai {
            Ai::Local => &self.local,
            Ai::Cloud => &self.cloud,
        }
    }

    pub fn choice_mut(&mut self) -> &mut Choice {
        match self.ai {
            Ai::Local => &mut self.local,
            Ai::Cloud => &mut self.cloud,
        }
    }

    /// Whether the model is picked from a list rather than typed.
    pub fn picking(&self) -> bool {
        !self.typing_model && matches!(self.models, Models::Found(_))
    }

    /// A server elsewhere may want a key. One on this PC does not.
    pub fn takes_key(&self) -> bool {
        self.ai == Ai::Cloud || !self.local.stays_here()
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
                let mut list = vec![Model::default()];
                list.extend(names.into_iter().map(Model));
                Models::Found(list)
            }
            Err(error) => Models::Failed(sentence(&error)),
        };
    }

    /// Moves through the list with the arrow keys.
    pub fn step_model(&mut self, by: isize) {
        let Models::Found(list) = &self.models else {
            return;
        };
        let now = list.iter().position(|m| *m == self.choice().model);
        let next = now.map_or(0, |i| i.saturating_add_signed(by));
        if let Some(model) = list.get(next).cloned() {
            self.choice_mut().model = model;
        }
    }

    /// What still has to be filled in before this can work.
    pub fn missing(&self) -> Option<&'static str> {
        match self.ai {
            Ai::Cloud if !self.cloud.key_saved => Some("Paste your Anthropic key first."),
            Ai::Local if self.local.address.trim().is_empty() => {
                Some("Type the server address first.")
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(ai: Ai) -> Settings {
        let choice = Choice {
            model: Model::default(),
            address: "http://localhost:1".into(),
            key_saved: false,
        };
        Settings::new(ai, choice.clone(), choice)
    }

    fn state() -> State {
        State::new(true, settings(Ai::Local))
    }

    #[test]
    fn begins_with_the_welcome_and_the_safest_mode() {
        let s = State::new(false, settings(Ai::Local));
        assert_eq!(s.screen, Screen::Welcome);
        assert_eq!(s.mode, Mode::Teach);
    }

    #[test]
    fn an_empty_goal_does_nothing() {
        let mut s = state();
        s.goal = "  ".into();
        assert!(!s.start() && s.job.is_none());
    }

    #[test]
    fn without_an_ai_the_goal_is_kept_and_settings_open() {
        let mut s = State::new(true, settings(Ai::Cloud));
        s.goal = "লেখা বড় করো".into();
        assert!(!s.start());
        assert_eq!(s.screen, Screen::Settings);
        assert_eq!(s.goal, "লেখা বড় করো");
    }

    #[test]
    fn only_one_job_at_a_time() {
        let mut s = state();
        s.goal = "one".into();
        assert!(s.start());
        assert!(!s.start());
        s.clear_job();
        assert!(s.job.is_some(), "a running job cannot be put away");
    }

    fn ended(result: Result<String, String>) -> State {
        let mut s = state();
        s.goal = "one".into();
        s.start();
        s.job.as_mut().unwrap().finish(result);
        s.clear_job();
        s
    }

    #[test]
    fn an_answer_can_be_replied_to_until_a_new_task() {
        let mut s = ended(Ok("Which one?".into()));
        assert_eq!(s.answer.as_deref(), Some("Which one?"));
        assert_eq!(s.goal, "");
        assert!(s.tab_stops().contains(&Focus::NewTask));
        s.new_task();
        assert_eq!(s.answer, None);
    }

    #[test]
    fn after_a_failure_the_text_is_kept_to_try_again() {
        let s = ended(Err("no connection".into()));
        assert_eq!(s.goal, "one");
        assert_eq!(s.answer, None);
    }

    #[test]
    fn too_much_text_leads_to_a_new_task_with_the_same_words() {
        let mut s = state();
        s.goal = "one".into();
        s.start();
        let job = s.job.as_mut().unwrap();
        job.finish(Err("there is too much text; start a new task".into()));
        assert!(job.needs_new_task());
        s.new_task();
        assert!(s.goal == "one" && s.job.is_none());
    }

    #[test]
    fn notices_without_a_step_after_them_stay_visible() {
        let mut job = Job::new("x");
        job.hear(Event::Said("old".into()));
        job.hear(Event::Step("press".into()));
        job.hear(Event::Said("notice".into()));
        assert_eq!(job.unread().collect::<Vec<_>>(), ["notice"]);
    }

    #[test]
    fn stop_shows_at_once_and_wins_over_the_result() {
        for result in [Ok("done".into()), Err("stopped".into())] {
            let mut job = Job::new("x");
            job.stop();
            assert_eq!(job.status, Status::Stopping);
            job.finish(result);
            assert_eq!(job.status, Status::Stopped);
        }
    }

    #[test]
    fn a_second_ending_is_ignored() {
        let mut job = Job::new("x");
        job.finish(Ok("done".into()));
        job.finish(Err("thread ended".into()));
        assert_eq!(job.status, Status::Answered("done".into()));
    }

    #[test]
    fn the_list_stays_short() {
        let mut job = Job::new("x");
        for i in 0..200 {
            job.hear(Event::Step(i.to_string()));
        }
        assert_eq!(job.lines.len(), MAX_LINES);
        assert!(matches!(job.lines.last(), Some(Line::Step(t)) if t == "199"));
    }

    #[test]
    fn errors_read_as_sentences() {
        assert_eq!(sentence("no model"), "No model.");
        assert_eq!(sentence("Really?"), "Really?");
        assert_eq!(sentence(""), "Something went wrong.");
    }

    #[test]
    fn tab_goes_round_both_ways() {
        let mut s = state();
        assert_eq!(s.move_focus(false), Some(Focus::Goal));
        assert_eq!(s.move_focus(true), Some(Focus::OpenSettings));
        assert_eq!(s.move_focus(false), Some(Focus::Goal));
    }

    #[test]
    fn a_late_model_list_is_ignored() {
        let mut s = settings(Ai::Local);
        let old = s.look_up_models().unwrap();
        s.local.address = "http://elsewhere".into();
        let new = s.look_up_models().unwrap();
        s.found_models(old, Ok(vec!["wrong".into()]));
        assert!(matches!(s.models, Models::Looking));
        s.found_models(new, Ok(vec!["right".into()]));
        assert!(s.picking());
    }

    #[test]
    fn an_old_answer_never_claims_that_text_stays_here() {
        let mut s = settings(Ai::Local);
        let old = s.forget_destination();
        let new = s.forget_destination();
        s.found_destination(old, Destination::ThisPc);
        assert_eq!(s.destination, Destination::Unknown);
        s.found_destination(new, Destination::Elsewhere);
        assert_eq!(s.destination, Destination::Elsewhere);
    }

    #[test]
    fn the_arrow_keys_stay_inside_the_list() {
        let mut s = settings(Ai::Local);
        let lookup = s.look_up_models().unwrap();
        s.found_models(lookup, Ok(vec!["a".into(), "b".into()]));
        assert_eq!(s.choice().model.to_string(), "Choose for me");
        for expected in ["a", "b", "b"] {
            s.step_model(1);
            assert_eq!(s.choice().model.0, expected);
        }
    }

    #[test]
    fn the_cloud_needs_a_key_and_a_local_ai_does_not() {
        let mut s = settings(Ai::Cloud);
        assert!(!s.ready && s.look_up_models().is_none());
        s.cloud.key_saved = true;
        assert!(s.look_up_models().is_some());
        assert!(settings(Ai::Local).ready);
        assert!(!settings(Ai::Local).takes_key());
    }
}
