//! What each screen looks like.

use iced::widget::{
    Column, button, column, container, mouse_area, pick_list, row, scrollable, space, text,
    text_input,
};
use iced::{Center, Element, Fill, Left, window};

use super::ai::{Ai, Model};
use super::state::{Focus, Job, Line, MODES, Models, Screen, Settings, State, Status};
use super::{App, Message, look};
use crate::act::Mode;
use crate::brain::Destination;

// Names of the fields, used to put the cursor in them.
pub const GOAL: &str = "goal";
pub const MODEL: &str = "model";
const ADDRESS: &str = "address";
const KEY: &str = "key";

const TITLE: u32 = 30;
const LARGE: u32 = 20;
const BODY: u32 = 18;
const SMALL: u32 = 16;

/// The room for a ring around something.
const RING: u16 = 4;

type View<'a> = Element<'a, Message>;

pub fn field_of(focus: Focus) -> Option<&'static str> {
    match focus {
        Focus::Goal => Some(GOAL),
        Focus::Address => Some(ADDRESS),
        Focus::Key => Some(KEY),
        Focus::Model => Some(MODEL),
        _ => None,
    }
}

pub(super) fn view(app: &App, id: window::Id) -> View<'_> {
    let state = &app.state;
    if id == app.strip.id {
        return match &state.job {
            Some(job) => strip(job, state.hotkey),
            None => space().into(),
        };
    }
    let screen = match state.screen {
        Screen::Welcome => welcome(state),
        Screen::Home => home(state),
        Screen::Settings => settings(state),
    };
    // Scrolls when the window is small or the display scaling is large.
    scrollable(container(screen).padding([24, 28]))
        .width(Fill)
        .height(Fill)
        .style(look::scroll)
        .into()
}

fn welcome(state: &State) -> View<'_> {
    let points = [
        (
            "It shows you where to click",
            "Say what you want to do. AnyGuide puts a glowing ring around the next thing to click, \
             in any app.",
        ),
        (
            "Nothing is clicked without you",
            "It starts in \"Show me how\", where you do every click. It only clicks or types for \
             you if you choose that.",
        ),
        (
            "What it can see",
            "While it works, it reads the windows you have open. What it reads goes to the AI you \
             choose next, which can be one that runs on this PC.",
        ),
    ];
    let points = points.map(|(title, about)| {
        row![
            container(dot(10.0)).padding([8, 0]),
            column![
                text(title).size(LARGE).font(look::STRONG),
                text(about).size(BODY)
            ]
            .spacing(4),
        ]
        .spacing(14)
        .into()
    });
    let next = focusable(
        state,
        Focus::Continue,
        main_button("Choose an AI").on_press(Message::Show(Screen::Settings)),
    );
    column![
        inset(mark(44.0)),
        inset(text("Welcome to AnyGuide").size(TITLE).font(look::STRONG)),
        inset(Column::with_children(points).spacing(20)),
        next,
    ]
    .spacing(24)
    .into()
}

fn home(state: &State) -> View<'_> {
    let settings = focusable(
        state,
        Focus::OpenSettings,
        other_button("Settings").on_press(Message::Show(Screen::Settings)),
    );
    let header = row![
        inset(mark(26.0)),
        text("AnyGuide").size(LARGE).font(look::STRONG),
        space().width(Fill),
        settings
    ]
    .spacing(10)
    .align_y(Center);

    let (question, hint, go) = match &state.answer {
        None => (
            "What do you want to do?",
            "For example: make the text bigger",
            "Start",
        ),
        Some(_) => ("What next?", "Type your reply", "Send"),
    };
    let goal = text_input(hint, &state.goal)
        .id(GOAL)
        .on_input(Message::Goal)
        .on_submit(Message::Start)
        .size(LARGE)
        .padding(16)
        .style(look::field);

    let modes = MODES.map(|mode| {
        let (title, about) = describe(mode);
        let choice = option(title, about, state.mode == mode, Message::Mode(mode));
        focusable(state, Focus::Mode(mode), choice)
    });

    let ready = !state.goal.trim().is_empty();
    let start = main_button(go).on_press_maybe(ready.then_some(Message::Start));
    let new_task = state.answer.is_some().then(|| {
        let button = other_button("New task").on_press(Message::NewTask);
        focusable(state, Focus::NewTask, button)
    });
    let answer = state.answer.as_ref().map(|answer| {
        let words = column![
            text("AnyGuide said").size(SMALL).style(look::quiet),
            text(answer).size(BODY)
        ];
        inset(
            container(words.spacing(4))
                .padding(14)
                .width(Fill)
                .style(look::note),
        )
    });

    column![
        header,
        answer,
        column![
            inset(text(question).size(TITLE).font(look::STRONG)),
            container(goal).padding(RING).style(look::glow),
        ]
        .spacing(12),
        Column::with_children(modes).spacing(2),
        row![focusable(state, Focus::Start, start), new_task]
            .spacing(8)
            .align_y(Center),
        inset(text(reopen_hint(state)).size(SMALL).style(look::quiet)),
    ]
    .spacing(20)
    .into()
}

fn describe(mode: Mode) -> (&'static str, &'static str) {
    match mode {
        Mode::Teach => (
            "Show me how",
            "Points at what to click. You do every click.",
        ),
        Mode::Help => (
            "Help me, ask each time",
            "Clicks and types for you, but asks before each step.",
        ),
        Mode::Do => (
            "Do it for me",
            "Works on its own. Asks before anything risky.",
        ),
    }
}

fn reopen_hint(state: &State) -> String {
    match (state.hotkey, state.tray) {
        (Some(keys), _) => format!("Press {keys} at any time to open or hide this window."),
        (None, true) => "To open this window again, click AnyGuide next to the clock.".into(),
        (None, false) => "Closing this window quits AnyGuide.".into(),
    }
}

fn settings(state: &State) -> View<'_> {
    let s = &state.settings;
    let choices = [
        (
            Ai::Local,
            "A free AI on this PC",
            "Needs a program such as Ollama. No account.",
        ),
        (
            Ai::Cloud,
            "Anthropic",
            "Needs a key from your Anthropic account. Use costs money.",
        ),
    ]
    .map(|(ai, title, about)| {
        let choice = option(title, about, s.ai == ai, Message::Ai(ai));
        focusable(state, Focus::Ai(ai), choice)
    });

    let address = (s.ai == Ai::Local).then(|| {
        let address = field("http://127.0.0.1:11434/v1", &s.local.address, ADDRESS)
            .on_input(Message::Address)
            .on_submit(Message::FindModels);
        inset(labelled("Server address", address.into()))
    });
    let note = s.note.as_ref().map(|note| {
        let note = container(text(note).size(BODY)).padding(14).width(Fill);
        inset(note.style(look::note))
    });
    let back = other_button("Back").on_press(Message::Show(Screen::Home));
    let save = main_button("Save").on_press(Message::Save);
    column![
        inset(text("Choose your AI").size(TITLE).font(look::STRONG)),
        note,
        Column::with_children(choices).spacing(2),
        address,
        s.takes_key().then(|| inset(key(state))),
        inset(model(state)),
        inset(text(privacy(s)).size(SMALL).style(look::quiet)),
        row![
            focusable(state, Focus::Save, save),
            focusable(state, Focus::Back, back),
        ]
        .spacing(8)
        .align_y(Center),
    ]
    .spacing(16)
    .into()
}

/// The saved key itself is never shown, only that there is one.
fn key(state: &State) -> View<'_> {
    let s = &state.settings;
    let saved = s.choice().key_saved;
    let label = match s.ai {
        Ai::Local => "Key, if this server needs one",
        Ai::Cloud => "Anthropic key",
    };
    let hint = if saved {
        "Saved. Paste a new one to replace it"
    } else {
        "Paste your key here"
    };
    let entry = field(hint, &s.key, KEY)
        .secure(true)
        .on_input(Message::Key)
        .on_submit(Message::Save);
    let remove = saved.then(|| {
        let button = other_button("Remove").on_press(Message::RemoveKey);
        focusable(state, Focus::RemoveKey, button)
    });
    labelled(label, row![entry, remove].spacing(8).align_y(Center).into())
}

fn model(state: &State) -> View<'_> {
    let s = &state.settings;
    let chosen = &s.choice().model;
    let (entry, swap): (View, _) = match &s.models {
        Models::Found(list) if s.picking() => {
            let list = pick_list(list.as_slice(), Some(chosen), Message::Model)
                .width(Fill)
                .padding(14)
                .text_size(BODY)
                .style(look::picker)
                .menu_style(look::menu);
            let list = focusable(state, Focus::ModelList, list);
            (list, ("Type a name", Message::TypeModel))
        }
        _ => {
            let typed = field("Leave empty to let AnyGuide choose", &chosen.0, MODEL)
                .on_input(|name| Message::Model(Model(name)))
                .on_submit(Message::Save);
            (typed.into(), ("Show list", Message::FindModels))
        }
    };
    let help = match &s.models {
        Models::Looking => Some("Looking for models..."),
        Models::Failed(why) => Some(why.as_str()),
        Models::Unknown if s.ai == Ai::Cloud && !s.cloud.key_saved => {
            Some("The list of models can be shown once your key is saved.")
        }
        _ => None,
    };
    let swap = other_button(swap.0).on_press(swap.1);
    column![
        text("Model").size(BODY).font(look::STRONG),
        row![entry, focusable(state, Focus::SwapModelEntry, swap)]
            .spacing(8)
            .align_y(Center),
        help.map(|help| text(help).size(SMALL).style(look::quiet)),
    ]
    .spacing(6)
    .into()
}

fn privacy(s: &Settings) -> &'static str {
    match s.ai {
        Ai::Local if !s.local.stays_here() => "What AnyGuide reads is sent to this server.",
        Ai::Local => match s.destination {
            Destination::ThisPc => "What AnyGuide reads stays on this PC.",
            Destination::Elsewhere => {
                "This model runs online. What AnyGuide reads is sent over the internet."
            }
            Destination::Unknown => {
                "What AnyGuide reads goes to this server. It may send it on over the internet."
            }
        },
        Ai::Cloud => "What AnyGuide reads is sent to Anthropic. Windows keeps your key.",
    }
}

fn strip<'a>(job: &'a Job, hotkey: Option<&str>) -> View<'a> {
    let title = match &job.status {
        Status::Working if job.thinking => "Thinking...",
        Status::Working => "Working on it",
        Status::Stopping => "Stopping...",
        Status::Stopped => "Stopped",
        Status::Answered(_) => "AnyGuide says",
        Status::Failed(_) => "That did not work",
    };
    let heading = row![
        mark(22.0),
        text(title).size(LARGE).font(look::STRONG),
        space().width(Fill)
    ]
    .spacing(10)
    .align_y(Center);

    let body: View = match &job.status {
        Status::Answered(words) | Status::Failed(words) => {
            let notices = job
                .unread()
                .map(|n| text(n).size(SMALL).style(look::quiet).into());
            Column::with_children(notices)
                .push(text(words).size(BODY))
                .spacing(8)
                .into()
        }
        Status::Stopped => text("Nothing more will happen. You can reply to continue.")
            .size(BODY)
            .into(),
        Status::Stopping => {
            text("The current step ends first. If something is still glowing, press Esc.")
                .size(BODY)
                .into()
        }
        Status::Working if job.lines.is_empty() => {
            text(&job.goal).size(BODY).style(look::quiet).into()
        }
        Status::Working => lines(&job.lines),
    };
    // While working, the newest line is the one to see.
    let body = scrollable(
        container(body)
            .width(Fill)
            .padding(iced::padding::right(14)),
    )
    .width(Fill)
    .height(Fill)
    .style(look::scroll);
    let body = if job.working() {
        body.anchor_bottom()
    } else {
        body
    };

    let buttons: View = match &job.status {
        Status::Working => {
            let keys = hotkey.map(|keys| text(format!("or press {keys}")).size(SMALL));
            let label = row![text("Stop").size(LARGE).font(look::STRONG), keys]
                .spacing(12)
                .align_y(Center);
            wide(label).on_press(Message::Stop).into()
        }
        Status::Stopping => wide(text("Stopping...").size(LARGE).font(look::STRONG)).into(),
        Status::Failed(_) if job.needs_new_task() => row![
            main_button("New task").on_press(Message::NewTask),
            other_button("Settings").on_press(Message::Show(Screen::Settings)),
            other_button("Close").on_press(Message::PutAway),
        ]
        .spacing(10)
        .into(),
        Status::Failed(_) => row![
            main_button("Try again").on_press(Message::Reply),
            other_button("Settings").on_press(Message::Show(Screen::Settings)),
            other_button("Close").on_press(Message::PutAway),
        ]
        .spacing(10)
        .into(),
        Status::Stopped | Status::Answered(_) => row![
            main_button("Reply").on_press(Message::Reply),
            other_button("New task").on_press(Message::NewTask),
            other_button("Close").on_press(Message::PutAway),
        ]
        .spacing(10)
        .into(),
    };

    container(
        column![
            // The strip can be moved by its heading, like a title bar.
            mouse_area(heading)
                .on_press(Message::MoveStrip)
                .interaction(iced::mouse::Interaction::Grab),
            body,
            buttons
        ]
        .spacing(12),
    )
    .padding(18)
    .width(Fill)
    .height(Fill)
    .style(look::strip)
    .into()
}

fn lines(lines: &[Line]) -> View<'_> {
    let last = lines.len() - 1;
    let lines = lines.iter().enumerate().map(|(i, line)| {
        let words = match line {
            Line::Said(words) => text(words).size(BODY),
            Line::Step(words) => text(words).size(SMALL),
        };
        if i == last {
            words.into()
        } else {
            words.style(look::quiet).into()
        }
    });
    Column::with_children(lines).spacing(8).into()
}

/// A big button across the whole strip, hard to miss.
fn wide<'a>(label: impl Into<View<'a>>) -> button::Button<'a, Message> {
    button(container(label).center_x(Fill))
        .width(Fill)
        .padding(14)
        .style(look::main_button)
}

fn main_button(label: &str) -> button::Button<'_, Message> {
    button(text(label).size(LARGE).font(look::STRONG))
        .padding([12, 26])
        .style(look::main_button)
}

fn other_button(label: &str) -> button::Button<'_, Message> {
    button(text(label).size(BODY))
        // As tall as the main button, whose text is larger.
        .padding([13.3, 18.0])
        .style(look::other_button)
}

fn option<'a>(title: &'a str, about: &'a str, on: bool, choose: Message) -> View<'a> {
    let circle = container(on.then(|| {
        container(space())
            .width(8)
            .height(8)
            .style(look::dot(look::INK))
    }))
    .center(22)
    .style(look::radio(on));
    let words = column![
        text(title).size(LARGE).font(look::STRONG),
        text(about).size(SMALL).style(look::quiet),
    ]
    .spacing(2);
    button(row![container(circle).padding([3, 0]), words].spacing(14))
        .width(Fill)
        .padding([10, 14])
        .style(look::option(on))
        .on_press(choose)
        .into()
}

fn field<'a>(hint: &str, value: &str, id: &'static str) -> text_input::TextInput<'a, Message> {
    text_input(hint, value)
        .id(id)
        .size(BODY)
        .padding(14)
        .style(look::field)
}

fn labelled<'a>(label: &'a str, field: View<'a>) -> View<'a> {
    column![text(label).size(BODY).font(look::STRONG), field]
        .spacing(6)
        .align_x(Left)
        .into()
}

/// Lines things up with the ones that have room for a ring.
fn inset<'a>(inner: impl Into<View<'a>>) -> View<'a> {
    container(inner).padding([0, RING]).into()
}

/// Keeps room for the ring, so nothing moves when the keyboard gets there.
fn focusable<'a>(state: &State, focus: Focus, inner: impl Into<View<'a>>) -> View<'a> {
    let focused = state.focus == Some(focus);
    container(inner)
        .padding(RING)
        .style(look::focus_ring(focused))
        .into()
}

fn dot<'a>(side: f32) -> View<'a> {
    container(space())
        .width(side)
        .height(side)
        .style(look::dot(look::AMBER))
        .into()
}

/// The app's mark, drawn like the one in `look::mark`.
fn mark<'a>(side: f32) -> View<'a> {
    container(dot(side * 0.32))
        .center(side)
        .style(move |_| container::Style {
            border: iced::Border {
                color: look::AMBER,
                width: side * 0.15,
                radius: (side / 2.0).into(),
            },
            ..Default::default()
        })
        .into()
}
