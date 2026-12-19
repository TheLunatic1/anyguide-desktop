//! The app window, for people who do not use the command line.
//!
//! There are two windows. The main one is where a job is described. It hides
//! while the job runs, and a small strip takes its place that never takes the
//! focus from the app being used.

mod ai;
mod connect;
mod desktop;
mod keyring;
mod look;
mod settings;
mod setup;
mod state;
mod view;

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Result;
use futures::StreamExt as _;
use futures::channel::mpsc::unbounded;
use gpui_kit::component::IndexPath;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::select::{SelectEvent, SelectState};
use gpui_kit::{
    AnyWindowHandle, App as Gpui, AppContext as _, Bounds, Context, Entity, SharedString,
    Subscription, TaskExt as _, TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds,
    WindowKind, WindowOptions, px, size,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::act::Mode;
use crate::brain::{self, Conversation};
use crate::mcp::Session;
use ai::Model;
use desktop::Signal;
use keyring::Then;
use settings::{Adding, Models, Settings, Test};
use state::{Screen, State};

/// The window fits its content, between these heights.
const MIN_HEIGHT: f32 = 160.;
const MAX_HEIGHT: f32 = 900.;

/// Long lists of models can be searched.
type ModelList = SearchableVec<SharedString>;

/// The window's title, which other tools find it by.
const TITLE: &str = "AnyGuide";

pub struct App {
    state: State,
    goal: Entity<InputState>,
    address: Entity<InputState>,
    key: Entity<InputState>,
    model: Entity<InputState>,
    connect: connect::Connect,
    /// The name of a key.
    label: Entity<InputState>,
    /// The list of models, made again for each new list.
    models: Option<(u32, Entity<SelectState<ModelList>>)>,
    main: isize,
    strip: isize,
    /// Whether the main window is on screen and in use.
    shown: bool,
    focused: bool,
    /// Values for the fields that changed outside them, set on the next draw.
    refill: bool,
    focus_goal: bool,
    focus_key: bool,
    /// How tall the content was when it was last drawn.
    fit: Rc<Cell<f32>>,
    talk: Arc<Mutex<Talk>>,
    stop: Arc<AtomicBool>,
    _subscriptions: Vec<Subscription>,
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

/// What the thread doing the work says.
enum Heard {
    Event(brain::Event),
    Ended(Result<String, String>),
}

/// The strip's window draws what the app knows about the job.
pub struct Strip {
    app: Entity<App>,
    _watch: Subscription,
}

pub fn run() -> Result<()> {
    if desktop::wake_running_copy() {
        return Ok(());
    }
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            open(cx);
        });
    desktop::remove_tray_icon();
    Ok(())
}

fn open(cx: &mut Gpui) {
    let bounds = Bounds::centered(None, size(px(660.), px(360.)), cx);
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(TITLE.into()),
            ..Default::default()
        }),
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(420.), px(MIN_HEIGHT))),
        ..Default::default()
    };
    cx.spawn(async move |cx| {
        let (main, app) = cx
            .update(|cx| gpui_kit::open_window(options, cx, App::build))
            .await?;
        cx.update(|cx| watch_close(main, app.clone(), cx));
        cx.update(|cx| {
            let side = size(px(desktop::STRIP.0 as f32), px(desktop::STRIP.1 as f32));
            let strip = WindowOptions {
                titlebar: None,
                // Placed by `desktop` when it is shown.
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, side, cx))),
                focus: false,
                show: false,
                kind: WindowKind::PopUp,
                is_resizable: false,
                is_minimizable: false,
                window_background: WindowBackgroundAppearance::Opaque,
                ..Default::default()
            };
            gpui_kit::open_window(strip, cx, move |window, cx| {
                gpui_kit::component::Theme::sync_system_appearance(Some(window), cx);
                let handle = handle_of(window);
                app.update(cx, |app, _| {
                    app.strip = handle;
                    if app.state.working() {
                        desktop::show_strip(app.strip, app.main);
                    }
                });
                cx.new(|cx| Strip {
                    _watch: cx.observe(&app, |_, _, cx| cx.notify()),
                    app,
                })
            })
        })
        .await?;
        anyhow::Ok(())
    })
    .detach_and_log_err(cx);
}

/// Closing the window hides it while the tray icon can bring it back.
fn watch_close(main: AnyWindowHandle, app: Entity<App>, cx: &mut Gpui) {
    let _ = main.update(cx, |_, window, cx| {
        window.on_window_should_close(cx, move |_, cx| {
            let tray = app.read(cx).state.tray;
            if tray {
                app.update(cx, |app, cx| app.hide(cx));
            } else {
                app.update(cx, |app, cx| app.quit(cx));
            }
            false
        });
    });
}

fn handle_of(window: &Window) -> isize {
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get(),
        _ => 0,
    }
}

impl App {
    fn build(window: &mut Window, cx: &mut Gpui) -> Entity<Self> {
        gpui_kit::component::Theme::sync_system_appearance(Some(window), cx);
        let main = handle_of(window);
        desktop::set_icon(main);
        cx.new(|cx| {
            let saved = ai::load();
            let its_keys = ai::keys(&ai::Choice::new(&saved.ai));
            let state = State::new(welcomed(), Settings::new(saved, its_keys));
            let field = |hint: &str, window: &mut Window, cx: &mut Context<Self>| {
                let hint = SharedString::from(hint.to_string());
                cx.new(|cx| InputState::new(window, cx).placeholder(hint))
            };
            let goal = field("What do you want to do?", window, cx);
            let address = field("https://example.com/v1", window, cx);
            let key = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("Paste your key here")
                    .masked(true)
            });
            let model = field("The name of a model", window, cx);
            let label = field("A name, such as Work", window, cx);
            let subscriptions = vec![
                cx.subscribe(&goal, Self::goal_changed),
                cx.subscribe(&address, Self::address_changed),
                cx.subscribe(&key, Self::key_changed),
                cx.subscribe(&model, Self::model_changed),
                cx.subscribe(&label, Self::label_changed),
                cx.observe_window_appearance(window, |_, window, cx| {
                    gpui_kit::component::Theme::sync_system_appearance(Some(window), cx);
                }),
                cx.observe_window_activation(window, |app: &mut Self, window, _| {
                    app.focused = window.is_window_active();
                }),
            ];
            listen_to_desktop(cx);
            let mut state = state;
            preview(&mut state);
            Self {
                talk: Talk::new(state.mode),
                state,
                goal,
                address,
                key,
                model,
                connect: connect::Connect::default(),
                label,
                models: None,
                main,
                strip: 0,
                shown: true,
                focused: true,
                refill: true,
                focus_goal: true,
                focus_key: false,
                fit: Rc::default(),
                stop: Arc::default(),
                _subscriptions: subscriptions,
            }
        })
    }

    fn goal_changed(&mut self, input: Entity<InputState>, e: &InputEvent, cx: &mut Context<Self>) {
        match e {
            InputEvent::Change => self.state.goal = input.read(cx).value().to_string(),
            InputEvent::PressEnter { .. } => self.start(cx),
            _ => return,
        }
        cx.notify();
    }

    fn address_changed(
        &mut self,
        input: Entity<InputState>,
        e: &InputEvent,
        cx: &mut Context<Self>,
    ) {
        match e {
            InputEvent::Change => {
                let settings = &mut self.state.settings;
                let address = input.read(cx).value().to_string();
                if settings.choice.address == address {
                    return;
                }
                settings.choice.address = address;
                // Keys belong to one server, and so does a check of one.
                settings.keys = ai::keys(&settings.choice);
                settings.attempt += 1;
                settings.adding = Adding::Typing;
                settings.test = Test::None;
                settings.forget_models();
                settings.forget_destination();
            }
            InputEvent::PressEnter { .. } => self.find_models(cx),
            _ => return,
        }
        cx.notify();
    }

    fn key_changed(&mut self, input: Entity<InputState>, e: &InputEvent, cx: &mut Context<Self>) {
        match e {
            InputEvent::Change => {
                let key = input.read(cx).value().to_string();
                let settings = &mut self.state.settings;
                if settings.key != key {
                    settings.key = key;
                    // A check of the old text says nothing about the new one.
                    settings.attempt += 1;
                    settings.adding = Adding::Typing;
                }
            }
            InputEvent::PressEnter { .. } => self.add_key(Then::Stay, cx),
            _ => return,
        }
        cx.notify();
    }

    fn label_changed(&mut self, input: Entity<InputState>, e: &InputEvent, cx: &mut Context<Self>) {
        match e {
            InputEvent::Change => self.state.keys.label = input.read(cx).value().to_string(),
            InputEvent::PressEnter { .. } => self.rename_key(cx),
            _ => return,
        }
        cx.notify();
    }

    fn model_changed(&mut self, input: Entity<InputState>, e: &InputEvent, cx: &mut Context<Self>) {
        match e {
            InputEvent::Change => {
                let name = input.read(cx).value().to_string();
                if self.state.settings.choice.model.0 == name {
                    return;
                }
                self.state.settings.choice.model = Model(name);
                self.state.settings.test = Test::None;
                self.find_destination(cx);
            }
            InputEvent::PressEnter { .. } => self.save(cx),
            _ => return,
        }
        cx.notify();
    }

    fn model_picked(
        &mut self,
        _: Entity<SelectState<ModelList>>,
        e: &SelectEvent<ModelList>,
        cx: &mut Context<Self>,
    ) {
        let SelectEvent::Confirm(Some(name)) = e else {
            return;
        };
        let Models::Found(list) = &self.state.settings.models else {
            return;
        };
        let model = list
            .iter()
            .find(|m| m.to_string() == name.as_ref())
            .cloned();
        if let Some(model) = model {
            self.state.settings.choice.model = model;
            self.state.settings.test = Test::None;
            self.find_destination(cx);
            cx.notify();
        }
    }

    /// Fills in the fields and the list from the state. Needs the window, so
    /// it happens while drawing.
    pub(super) fn before_drawing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let fit = self.fit.get().clamp(MIN_HEIGHT, MAX_HEIGHT);
        let now = window.viewport_size();
        if self.fit.get() > 0. && (f32::from(now.height) - fit).abs() > 1. {
            window.resize(size(now.width, px(fit)));
        }
        if std::mem::take(&mut self.refill) {
            let s = &self.state;
            let values = [
                (&self.goal, s.goal.clone()),
                (&self.address, s.settings.choice.address.clone()),
                (&self.key, s.settings.key.clone()),
                (&self.model, s.settings.choice.model.0.clone()),
                (&self.label, s.keys.label.clone()),
            ];
            for (input, value) in values {
                if input.read(cx).value().as_ref() != value {
                    input.update(cx, |input, cx| input.set_value(value, window, cx));
                }
            }
        }
        if std::mem::take(&mut self.focus_goal) && self.state.screen == Screen::Home {
            self.goal.update(cx, |input, cx| input.focus(window, cx));
        }
        if std::mem::take(&mut self.focus_key) {
            self.key.update(cx, |input, cx| input.focus(window, cx));
        }
        let settings = &self.state.settings;
        match &settings.models {
            Models::Found(list) if self.models.as_ref().is_none_or(|m| m.0 != settings.lookup) => {
                let names: Vec<SharedString> = list.iter().map(|m| m.to_string().into()).collect();
                let chosen = list.iter().position(|m| *m == settings.choice.model);
                let lookup = settings.lookup;
                let searchable = names.len() > 8;
                let names = SearchableVec::new(names);
                let select = cx.new(|cx| {
                    SelectState::new(names, chosen.map(IndexPath::new), window, cx)
                        .searchable(searchable)
                });
                self._subscriptions
                    .push(cx.subscribe(&select, Self::model_picked));
                self.models = Some((lookup, select));
            }
            Models::Found(_) => {}
            _ => self.models = None,
        }
    }

    pub(super) fn show(&mut self, screen: Screen, cx: &mut Context<Self>) {
        if self.state.screen == Screen::Welcome {
            remember_welcome();
        }
        let before = std::mem::replace(&mut self.state.screen, screen);
        self.state.settings.note = None;
        // Typed but not saved, so it is not kept.
        self.state.settings.stop_adding();
        self.refill = true;
        match screen {
            Screen::Settings => {
                if self.state.job.is_some() {
                    self.open(cx);
                }
                // What was filled in survives a look at another screen.
                if !matches!(before, Screen::Keys | Screen::Backups | Screen::Connect) {
                    self.state.settings.reset();
                }
                self.refresh_keys();
                self.find_models(cx);
            }
            Screen::Connect => self.connect.open(),
            Screen::Keys | Screen::Backups => {
                self.state.keys.open = None;
                self.state.keys.adding_to = None;
                self.refresh_keys();
                if screen == Screen::Keys {
                    self.check_stale_keys(cx);
                }
            }
            _ => self.focus_goal = true,
        }
        cx.notify();
    }

    pub(super) fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.state.mode = mode;
        self.focus_goal = true;
        cx.notify();
    }

    pub(super) fn step_mode(&mut self, by: isize, cx: &mut Context<Self>) {
        self.state.step_mode(by);
        cx.notify();
    }

    pub(super) fn start(&mut self, cx: &mut Context<Self>) {
        if self.state.start() {
            self.begin(cx);
        } else if self.state.screen == Screen::Settings {
            self.state.settings.reset();
            self.refresh_keys();
            self.refill = true;
            self.find_models(cx);
        } else {
            self.focus_goal = true;
        }
        cx.notify();
    }

    pub(super) fn stop(&mut self, cx: &mut Context<Self>) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(job) = &mut self.state.job {
            job.stop();
        }
        cx.notify();
    }

    pub(super) fn put_away(&mut self, cx: &mut Context<Self>) {
        self.state.clear_job();
        self.refill = true;
        desktop::hide_strip(self.strip);
        cx.notify();
    }

    pub(super) fn new_task(&mut self, cx: &mut Context<Self>) {
        self.state.new_task();
        self.talk = Talk::new(self.state.mode);
        self.open(cx);
    }

    pub(super) fn type_model(&mut self, cx: &mut Context<Self>) {
        self.state.settings.typing_model = true;
        self.refill = true;
        cx.notify();
    }

    pub(super) fn escape(&mut self, cx: &mut Context<Self>) {
        match self.state.screen {
            Screen::Settings => self.show(Screen::Home, cx),
            Screen::Connect => self.show(Screen::Settings, cx),
            Screen::Keys | Screen::Backups => self.show(Screen::Settings, cx),
            Screen::Home if self.state.tray || self.state.hotkey.is_some() => self.hide(cx),
            _ => {}
        }
    }

    /// Moves the strip with the mouse, like a title bar.
    pub(super) fn drag_strip(&self) {
        desktop::drag(self.strip);
    }

    fn signal(&mut self, signal: Signal, cx: &mut Context<Self>) {
        match signal {
            Signal::Ready { hotkey, tray } => {
                self.state.hotkey = hotkey;
                self.state.tray = tray;
                cx.notify();
            }
            // The strip has no focus, so this is how the keyboard stops a job.
            Signal::Hotkey if self.state.working() => self.stop(cx),
            Signal::Hotkey if self.shown && self.focused => self.hide(cx),
            Signal::Hotkey | Signal::Open => self.open(cx),
            Signal::Quit => self.quit(cx),
        }
    }

    fn quit(&mut self, cx: &mut Context<Self>) {
        self.stop.store(true, Ordering::Relaxed);
        desktop::remove_tray_icon();
        cx.quit();
    }

    /// Shows the main window, or the strip while a job is running.
    pub(super) fn open(&mut self, cx: &mut Context<Self>) {
        if self.state.working() {
            desktop::show_strip(self.strip, self.main);
            return;
        }
        self.state.clear_job();
        desktop::hide_strip(self.strip);
        self.shown = true;
        self.refill = true;
        self.focus_goal = true;
        desktop::show(self.main, true);
        desktop::focus(self.main);
        cx.notify();
    }

    fn hide(&mut self, cx: &mut Context<Self>) {
        self.shown = false;
        desktop::show(self.main, false);
        cx.notify();
    }

    /// Hides the window and works on its own thread, so nothing here waits.
    fn begin(&mut self, cx: &mut Context<Self>) {
        let Some(job) = &self.state.job else {
            return;
        };
        // A new flag each time, so an old job can never be restarted.
        self.stop = Arc::default();
        let (goal, mode, stop) = (job.goal.clone(), self.state.mode, self.stop.clone());
        let (sender, mut receiver) = unbounded();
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
                let _ = sender.unbounded_send(Heard::Event(event));
            });
            let result = result.map_err(|e| format!("{e:#}"));
            let _ = sender.unbounded_send(Heard::Ended(result));
        });
        cx.spawn(async move |this, cx| {
            while let Some(heard) = receiver.next().await {
                if this.update(cx, |app, cx| app.hear(heard, cx)).is_err() {
                    return;
                }
            }
            // Only counts if the thread ended without an answer.
            let lost = Heard::Ended(Err("AnyGuide stopped unexpectedly".into()));
            let _ = this.update(cx, |app, cx| app.hear(lost, cx));
        })
        .detach();
        desktop::show_strip(self.strip, self.main);
        self.hide(cx);
    }

    fn hear(&mut self, heard: Heard, cx: &mut Context<Self>) {
        if let Some(job) = &mut self.state.job {
            match heard {
                Heard::Event(event) => job.hear(event),
                Heard::Ended(result) => {
                    job.finish(result);
                    // The task may have found out more about the keys.
                    self.refresh_keys();
                }
            }
        }
        cx.notify();
    }

    /// Finds out whether what is read leaves this PC.
    fn find_destination(&mut self, cx: &mut Context<Self>) {
        let settings = &mut self.state.settings;
        let check = settings.forget_destination();
        let choice = settings.choice.clone();
        let asking = cx
            .background_executor()
            .spawn(async move { ai::destination(&choice) });
        cx.spawn(async move |this, cx| {
            let found = asking.await;
            let _ = this.update(cx, |app, cx| {
                app.state.settings.found_destination(check, found);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn find_models(&mut self, cx: &mut Context<Self>) {
        self.find_destination(cx);
        let settings = &mut self.state.settings;
        settings.typing_model = false;
        let Some(lookup) = settings.look_up_models() else {
            return;
        };
        let choice = settings.choice.clone();
        let asking = cx
            .background_executor()
            .spawn(async move { ai::models(&choice) });
        cx.spawn(async move |this, cx| {
            let result = asking.await;
            let _ = this.update(cx, |app, cx| {
                app.state.settings.found_models(lookup, result);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

/// Debug builds can show the strip with made-up steps, to look at it
/// without asking an AI for anything.
#[cfg(debug_assertions)]
fn preview(state: &mut State) {
    if let Some(text) = std::env::var_os("ANYGUIDE_PREVIEW_TEXT") {
        state.goal = text.to_string_lossy().into();
    }
    let Some(goal) = std::env::var_os("ANYGUIDE_PREVIEW_STRIP") else {
        return;
    };
    let mut job = state::Job::new(&goal.to_string_lossy());
    for line in ["আপনার চিঠি খোলা হয়েছে", "فُتحت رسالتك", "Clicked File"]
    {
        job.hear(brain::Event::Step(line.into()));
    }
    job.hear(brain::Event::Step(
        "\"Export as PDF\"-এ ক্লিক করুন · انقر على".into(),
    ));
    state.job = Some(job);
}

#[cfg(not(debug_assertions))]
fn preview(_: &mut State) {}

fn listen_to_desktop(cx: &mut Context<App>) {
    let mut signals = desktop::signals();
    cx.spawn(async move |this, cx| {
        while let Some(signal) = signals.next().await {
            if this.update(cx, |app, cx| app.signal(signal, cx)).is_err() {
                return;
            }
        }
    })
    .detach();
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
