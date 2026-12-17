//! The app window, for people who do not use the command line.
//!
//! There are two windows. The main one is where a job is described. It hides
//! while the job runs, and a small strip takes its place that never takes the
//! focus from the app being used.

mod ai;
mod desktop;
mod look;
mod state;
mod view;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context, Result};
use iced::futures::channel::mpsc::unbounded;
use iced::futures::channel::oneshot;
use iced::keyboard::{self, key};
use iced::widget::operation;
use iced::window::raw_window_handle::RawWindowHandle;
use iced::{Event, Size, Subscription, Task, event, mouse, window};

use crate::act::Mode;
use crate::brain::{self, Conversation};
use crate::mcp::Session;
use ai::{Ai, Model};
use desktop::Signal;
use state::{Focus, Screen, Settings, State};

const SIZE: Size = Size::new(580.0, 690.0);

#[derive(Clone)]
enum Message {
    // What the person does.
    Show(Screen),
    Goal(String),
    Mode(Mode),
    Start,
    Stop,
    PutAway,
    Reply,
    NewTask,
    MoveStrip,
    Ai(Ai),
    Address(String),
    Key(String),
    RemoveKey,
    Model(Model),
    TypeModel,
    FindModels,
    Save,
    // Keys that are not typed into a field.
    Tab { back: bool },
    Press,
    Arrow(isize),
    Escape,
    Clicked,
    // What happens elsewhere.
    Heard(brain::Event),
    Ended(Result<String, String>),
    Models(u32, Result<Vec<String>, String>),
    Destination(u32, brain::Destination),
    Desktop(Signal),
    Handle(window::Id, isize),
    Focused(window::Id, bool),
    CloseRequested(window::Id),
}

struct App {
    state: State,
    main: Pane,
    strip: Pane,
    /// Whether the main window is on screen and in use.
    shown: bool,
    focused: bool,
    talk: Arc<Mutex<Talk>>,
    stop: Arc<AtomicBool>,
}

/// One task with its replies. Only the thread doing the work ever locks it.
struct Talk {
    conversation: Conversation,
    /// Remembers whether the person pressed Esc, so it is kept between replies.
    session: Session,
}

impl Talk {
    fn new(mode: Mode) -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self {
            conversation: Conversation::default(),
            session: Session::new(mode),
        }))
    }
}

struct Pane {
    id: window::Id,
    /// The handle Windows uses, or 0 until the window exists.
    handle: isize,
}

pub fn run() -> Result<()> {
    desktop::drop_own_console();
    if desktop::wake_running_copy() {
        return Ok(());
    }
    iced::daemon(App::new, App::update, view::view)
        .title("AnyGuide")
        .style(|_, theme| look::window(theme))
        .subscription(App::subscription)
        .default_font(look::FONT)
        .run()
        .context("the window could not be opened")?;
    desktop::remove_tray_icon();
    Ok(())
}

impl App {
    fn new() -> (Self, Task<Message>) {
        let icon = window::icon::from_rgba(look::mark(64), 64, 64).ok();
        let (main, open_main) = window::open(window::Settings {
            size: SIZE,
            min_size: Some(Size::new(420.0, 320.0)),
            position: window::Position::Centered,
            exit_on_close_request: false,
            icon: icon.clone(),
            ..Default::default()
        });
        // Made now and kept hidden, so it appears at once when it is needed.
        let (strip, open_strip) = window::open(window::Settings {
            size: Size::new(desktop::STRIP.0 as f32, desktop::STRIP.1 as f32),
            visible: false,
            resizable: false,
            decorations: false,
            exit_on_close_request: false,
            icon,
            ..Default::default()
        });
        let (ai, local, cloud) = ai::load();
        let state = State::new(welcomed(), Settings::new(ai, local, cloud));
        let app = Self {
            talk: Talk::new(state.mode),
            state,
            main: Pane::new(main),
            strip: Pane::new(strip),
            shown: true,
            focused: false,
            stop: Arc::default(),
        };
        let windows = [open_main, open_strip].map(|opening| opening.then(handle_of));
        let tasks = Task::batch(windows).chain(operation::focus(view::GOAL));
        (app, tasks)
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        let state = &mut self.state;
        match message {
            Message::Show(screen) => return self.go_to(screen),
            Message::Goal(text) => {
                state.goal = text;
                state.focus = Some(Focus::Goal);
            }
            Message::Mode(mode) => state.mode = mode,
            Message::Start => {
                if state.start() {
                    return self.begin();
                }
                return match state.screen {
                    Screen::Settings => self.find_models(),
                    _ => operation::focus(view::GOAL),
                };
            }
            Message::Stop => {
                self.stop.store(true, Ordering::Relaxed);
                if let Some(job) = &mut state.job {
                    job.stop();
                }
            }
            Message::PutAway => {
                state.clear_job();
                desktop::hide_strip(self.strip.handle);
            }
            Message::Reply => return self.open(),
            Message::NewTask => {
                state.new_task();
                self.talk = Talk::new(state.mode);
                return self.open();
            }
            Message::MoveStrip => return window::drag(self.strip.id),
            Message::Ai(ai) => {
                state.settings.ai = ai;
                state.settings.note = None;
                state.settings.key.clear();
                return self.find_models();
            }
            Message::Address(text) => {
                state.settings.local.set_address(text);
                state.settings.forget_models();
                state.settings.forget_destination();
                state.focus = Some(Focus::Address);
            }
            Message::Key(text) => {
                state.settings.key = text;
                state.focus = Some(Focus::Key);
            }
            Message::RemoveKey => {
                let settings = &mut state.settings;
                match ai::save_key(settings.ai, settings.choice(), "") {
                    Ok(()) => {
                        settings.choice_mut().key_saved = false;
                        settings.ready = false;
                        settings.note = Some("Your key was removed from this PC.".into());
                        settings.forget_models();
                    }
                    Err(error) => settings.note = Some(state::sentence(&error)),
                }
                state.focus = None;
            }
            Message::Model(model) => {
                if !state.settings.picking() {
                    state.focus = Some(Focus::Model);
                }
                state.settings.choice_mut().model = model;
                return self.find_destination();
            }
            Message::TypeModel => {
                state.settings.typing_model = true;
                state.focus = Some(Focus::Model);
                return operation::focus(view::MODEL);
            }
            Message::FindModels => return self.find_models(),
            Message::Save => return self.save(),
            Message::Tab { back } => {
                let field = state.move_focus(back).and_then(view::field_of);
                // Naming no field takes the cursor out of all of them.
                return operation::focus(field.unwrap_or("none"));
            }
            Message::Press => {
                let pressed = state.focus.and_then(|f| press(f, state.settings.picking()));
                return pressed.map_or(Task::none(), |message| self.update(message));
            }
            Message::Arrow(by) => {
                if state.focus == Some(Focus::ModelList) {
                    state.settings.step_model(by);
                    return self.find_destination();
                }
            }
            Message::Escape => match state.screen {
                Screen::Settings => return self.go_to(Screen::Home),
                Screen::Home if state.tray || state.hotkey.is_some() => return self.hide(),
                _ => {}
            },
            Message::Clicked => state.focus = None,
            Message::Heard(event) => {
                if let Some(job) = &mut state.job {
                    job.hear(event);
                }
            }
            Message::Ended(result) => {
                if let Some(job) = &mut state.job {
                    job.finish(result);
                }
            }
            Message::Models(lookup, result) => state.settings.found_models(lookup, result),
            Message::Destination(check, found) => state.settings.found_destination(check, found),
            Message::Desktop(signal) => return self.signal(signal),
            Message::Handle(id, handle) => {
                for pane in [&mut self.main, &mut self.strip] {
                    if pane.id == id {
                        pane.handle = handle;
                    }
                }
            }
            Message::Focused(id, focused) => {
                if id == self.main.id {
                    self.focused = focused;
                }
            }
            Message::CloseRequested(id) => {
                if id != self.main.id {
                    return Task::none();
                }
                return if state.tray {
                    self.hide()
                } else {
                    iced::exit()
                };
            }
        }
        Task::none()
    }

    fn signal(&mut self, signal: Signal) -> Task<Message> {
        match signal {
            Signal::Ready { hotkey, tray } => {
                self.state.hotkey = hotkey;
                self.state.tray = tray;
                Task::none()
            }
            // The strip has no focus, so this is how the keyboard stops a job.
            Signal::Hotkey if self.state.working() => self.update(Message::Stop),
            Signal::Hotkey if self.shown && self.focused => self.hide(),
            Signal::Hotkey | Signal::Open => self.open(),
            Signal::Quit => {
                self.stop.store(true, Ordering::Relaxed);
                iced::exit()
            }
        }
    }

    /// Shows the main window, or the strip while a job is running.
    fn open(&mut self) -> Task<Message> {
        if self.state.working() {
            desktop::show_strip(self.strip.handle, self.main.handle);
            return Task::none();
        }
        self.state.clear_job();
        desktop::hide_strip(self.strip.handle);
        self.shown = true;
        let (id, handle) = (self.main.id, self.main.handle);
        Task::batch([
            window::set_mode(id, window::Mode::Windowed),
            window::minimize(id, false),
            window::run(id, move |_| desktop::focus(handle)).discard(),
            operation::focus(view::GOAL),
        ])
    }

    fn hide(&mut self) -> Task<Message> {
        self.shown = false;
        window::set_mode(self.main.id, window::Mode::Hidden)
    }

    fn go_to(&mut self, screen: Screen) -> Task<Message> {
        if self.state.screen == Screen::Welcome {
            remember_welcome();
        }
        self.state.screen = screen;
        self.state.focus = None;
        self.state.settings.note = None;
        // Typed but not saved, so it is not kept.
        self.state.settings.key.clear();
        match screen {
            Screen::Settings if self.state.job.is_some() => {
                Task::batch([self.open(), self.find_models()])
            }
            Screen::Settings => self.find_models(),
            _ => operation::focus(view::GOAL),
        }
    }

    /// Hides the window and works on its own thread, so nothing here waits.
    fn begin(&mut self) -> Task<Message> {
        let Some(job) = &self.state.job else {
            return Task::none();
        };
        // A new flag each time, so an old job can never be restarted.
        self.stop = Arc::default();
        let (goal, mode, stop) = (job.goal.clone(), self.state.mode, self.stop.clone());
        let (sender, receiver) = unbounded();
        let talk = self.talk.clone();
        std::thread::spawn(move || {
            let mut talk = talk.lock().unwrap_or_else(PoisonError::into_inner);
            // Not a new session: that would forget that Stop was pressed.
            talk.session.set_mode(mode);
            talk.session.stop_when(stop.clone());
            let Talk {
                conversation,
                session,
            } = &mut *talk;
            let result = conversation.run(&goal, session, &stop, &mut |event| {
                let _ = sender.unbounded_send(Message::Heard(event));
            });
            let result = result.map_err(|e| format!("{e:#}"));
            let _ = sender.unbounded_send(Message::Ended(result));
        });
        desktop::show_strip(self.strip.handle, self.main.handle);
        // Only counts if the thread ended without an answer.
        let lost = Message::Ended(Err("AnyGuide stopped unexpectedly".into()));
        Task::batch([self.hide(), Task::stream(receiver).chain(Task::done(lost))])
    }

    /// Finds out whether what is read leaves this PC.
    fn find_destination(&mut self) -> Task<Message> {
        let settings = &mut self.state.settings;
        let check = settings.forget_destination();
        let (ai, choice) = (settings.ai, settings.choice().clone());
        let (sender, receiver) = oneshot::channel();
        std::thread::spawn(move || sender.send(ai::destination(ai, &choice)));
        Task::perform(receiver, move |found| {
            Message::Destination(check, found.unwrap_or(brain::Destination::Unknown))
        })
    }

    fn find_models(&mut self) -> Task<Message> {
        Task::batch([self.find_destination(), self.find_model_list()])
    }

    fn find_model_list(&mut self) -> Task<Message> {
        let settings = &mut self.state.settings;
        settings.typing_model = false;
        let Some(lookup) = settings.look_up_models() else {
            return Task::none();
        };
        let (ai, choice) = (settings.ai, settings.choice().clone());
        let (sender, receiver) = oneshot::channel();
        std::thread::spawn(move || sender.send(ai::models(ai, &choice)));
        Task::perform(receiver, move |result| {
            let failed = || Err("the list could not be read".into());
            Message::Models(lookup, result.unwrap_or_else(|_| failed()))
        })
    }

    fn save(&mut self) -> Task<Message> {
        let settings = &mut self.state.settings;
        settings.note = None;
        let key = std::mem::take(&mut settings.key);
        if settings.takes_key() && !key.trim().is_empty() {
            if let Err(error) = ai::save_key(settings.ai, settings.choice(), &key) {
                settings.note = Some(state::sentence(&error));
                return Task::none();
            }
            settings.choice_mut().key_saved = true;
        }
        if let Some(missing) = settings.missing() {
            settings.note = Some(missing.into());
            return Task::none();
        }
        if let Err(error) = ai::save(settings.ai, settings.choice()) {
            settings.note = Some(state::sentence(&error));
            return Task::none();
        }
        settings.ready = true;
        self.go_to(Screen::Home)
    }

    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            Subscription::run(desktop::signals).map(Message::Desktop),
            window::close_requests().map(Message::CloseRequested),
            event::listen_with(listen),
        ])
    }
}

impl Pane {
    fn new(id: window::Id) -> Self {
        Self { id, handle: 0 }
    }
}

fn handle_of(id: window::Id) -> Task<Message> {
    window::run(id, |window| {
        match window.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
            _ => 0,
        }
    })
    .map(move |handle| Message::Handle(id, handle))
}

/// The same as clicking what the keyboard is on.
fn press(focus: Focus, picking: bool) -> Option<Message> {
    Some(match focus {
        Focus::Mode(mode) => Message::Mode(mode),
        Focus::Start => Message::Start,
        Focus::NewTask => Message::NewTask,
        // Nothing works without an AI, so the welcome leads there too.
        Focus::Continue | Focus::OpenSettings => Message::Show(Screen::Settings),
        Focus::Ai(ai) => Message::Ai(ai),
        Focus::RemoveKey => Message::RemoveKey,
        Focus::SwapModelEntry if picking => Message::TypeModel,
        Focus::SwapModelEntry => Message::FindModels,
        Focus::Save => Message::Save,
        Focus::Back => Message::Show(Screen::Home),
        Focus::Goal | Focus::Address | Focus::Key | Focus::Model | Focus::ModelList => {
            return None;
        }
    })
}

fn listen(event: Event, status: event::Status, id: window::Id) -> Option<Message> {
    let unused = status == event::Status::Ignored;
    match event {
        Event::Window(window::Event::Focused) => Some(Message::Focused(id, true)),
        Event::Window(window::Event::Unfocused) => Some(Message::Focused(id, false)),
        Event::Mouse(mouse::Event::ButtonPressed(_)) => Some(Message::Clicked),
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(key),
            modifiers,
            ..
        }) => match key {
            key::Named::Tab => Some(Message::Tab {
                back: modifiers.shift(),
            }),
            key::Named::Escape => Some(Message::Escape),
            key::Named::Enter | key::Named::Space if unused => Some(Message::Press),
            key::Named::ArrowDown if unused => Some(Message::Arrow(1)),
            key::Named::ArrowUp if unused => Some(Message::Arrow(-1)),
            _ => None,
        },
        _ => None,
    }
}

/// An empty file that says the welcome was read.
fn welcome_marker() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("AnyGuide").join("welcomed"))
}

fn welcomed() -> bool {
    welcome_marker().is_some_and(|marker| marker.exists())
}

/// If this fails the welcome is simply shown again next time.
fn remember_welcome() {
    if let Some(marker) = welcome_marker() {
        let _ = marker.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(marker, "");
    }
}
