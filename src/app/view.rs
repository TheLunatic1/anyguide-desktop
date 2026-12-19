//! What each screen looks like: one bar, with the ways of helping below it.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::select::Select;
use gpui_kit::component::{Disableable as _, Icon, Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};

use super::ai::Ai;
use super::look::{self, Colors, hsla};
use super::state::{self, Job, Line, MODES, Models, Screen, Settings, State, Status};
use super::{App, Strip};
use crate::act::Mode;
use crate::brain::Destination;

const BAR: f32 = 22.;
const BODY: f32 = 16.;
pub(super) const SMALL: f32 = 15.;

impl Render for App {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.before_drawing(window, cx);
        let c = look::colors(window.appearance());
        let screen = match self.state.screen {
            Screen::Welcome => self.welcome(c, cx),
            Screen::Home => self.home(c, cx),
            Screen::Settings => self.settings(c, cx),
            Screen::Connect => self.connect_screen(c, cx),
        };
        div()
            .id("anyguide")
            .size_full()
            .overflow_y_scroll()
            .bg(hsla(c.face))
            .text_color(hsla(c.text))
            .text_size(px(BODY))
            .font_family("Segoe UI")
            .on_key_down(cx.listener(|app, e: &gpui_kit::KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" {
                    app.escape(cx);
                }
            }))
            .capture_key_down(cx.listener(|app, e: &gpui_kit::KeyDownEvent, _, cx| {
                if app.state.screen != Screen::Home {
                    return;
                }
                let by = match e.keystroke.key.as_str() {
                    "down" => 1,
                    "up" => -1,
                    _ => return,
                };
                app.step_mode(by, cx);
                cx.stop_propagation();
            }))
            .child(screen)
            .child(measure(self.fit.clone(), cx.weak_entity()))
    }
}

impl App {
    fn welcome(&self, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let points = [
            (
                "It shows you where to click",
                "Say what you want to do. AnyGuide puts a glowing ring around the next thing to \
                 click, in any app.",
            ),
            (
                "Nothing is clicked without you",
                "It starts in \"Show me how\", where you do every click. It only clicks or types \
                 for you if you choose that.",
            ),
            (
                "What it can see",
                "While it works, it reads the windows you have open. What it reads goes to the AI \
                 you choose next, which can be one that runs on this PC.",
            ),
        ];
        let points = points.map(|(title, about)| {
            div()
                .flex()
                .gap(px(14.))
                .child(div().mt(px(7.)).child(dot(10.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(strong(title))
                        .child(div().text_color(hsla(c.soft)).child(about)),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .p(px(28.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(mark(30.))
                    .child(strong("Welcome to AnyGuide").text_size(px(26.))),
            )
            .children(points)
            .child(
                div().flex().child(
                    Button::new("continue")
                        .primary()
                        .large()
                        .label("Choose an AI")
                        .on_click(cx.listener(|app, _, _, cx| app.show(Screen::Settings, cx))),
                ),
            )
            .into_any_element()
    }

    fn home(&self, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let state = &self.state;
        let hint = match state.answer {
            None => "What do you want to do?",
            Some(_) => "Type your reply",
        };
        let bar = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(68.))
            .pl(px(22.))
            .pr(px(14.))
            .child(mark(22.))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.goal)
                        .w_full()
                        // Arabic and Hebrew start at the right edge.
                        .map(|input| {
                            if state::reads_right_to_left(&self.state.goal) {
                                input.text_right()
                            } else {
                                input.text_left()
                            }
                        })
                        .appearance(false)
                        .aria_label(hint)
                        .text_size(px(BAR))
                        .line_height(px(BAR * 1.6)),
                ),
            )
            .child(
                Button::new("settings")
                    .ghost()
                    .icon(Icon::new(IconName::Settings2))
                    .accessibility_label("Settings")
                    .tooltip("Settings")
                    .on_click(cx.listener(|app, _, _, cx| app.show(Screen::Settings, cx))),
            );

        let answer = state.answer.as_ref().map(|answer| {
            div()
                .px(px(22.))
                .py(px(14.))
                .border_t_1()
                .border_color(hsla(c.line))
                .child(
                    div()
                        .text_color(hsla(c.soft))
                        .text_size(px(SMALL))
                        .child("AnyGuide said"),
                )
                .child(answer.clone())
        });

        let rows = MODES.map(|mode| {
            let (title, about, icon) = describe(mode);
            let on = state.mode == mode;
            Button::new(SharedString::from(format!("mode-{title}")))
                .ghost()
                .selected(on)
                .accessibility_label(title)
                .w_full()
                .h_auto()
                .justify_start()
                .px(px(14.))
                .py(px(11.))
                .rounded(px(8.))
                .when_on(on, c.pick)
                .on_click(cx.listener(move |app, _, _, cx| app.set_mode(mode, cx)))
                .child(
                    div()
                        .flex()
                        .w_full()
                        .items_center()
                        .gap(px(14.))
                        .child(mode_icon(icon, if on { c.text } else { c.soft }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_left()
                                .child(strong(title))
                                .child(
                                    div()
                                        .text_size(px(SMALL))
                                        .text_color(hsla(c.soft))
                                        .child(about),
                                ),
                        )
                        .children(on.then(|| keys(c, &["Enter"]))),
                )
        });

        let ready = !state.goal.trim().is_empty();
        let go = if state.answer.is_some() {
            "Send"
        } else {
            "Start"
        };
        let new_task = state.answer.is_some().then(|| {
            Button::new("new-task")
                .outline()
                .label("New task")
                .on_click(cx.listener(|app, _, _, cx| app.new_task(cx)))
        });
        let foot = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(22.))
            .py(px(11.))
            .border_t_1()
            .border_color(hsla(c.line))
            .text_size(px(14.))
            .text_color(hsla(c.soft))
            .child(reopen_hint(state, c))
            .child(div().flex_1())
            .children(new_task)
            .child(
                Button::new("start")
                    .primary()
                    .label(go)
                    .disabled(!ready)
                    .on_click(cx.listener(|app, _, _, cx| app.start(cx))),
            );

        div()
            .flex()
            .flex_col()
            .child(bar)
            .children(preview_text(state))
            .children(answer)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .p(px(8.))
                    .border_t_1()
                    .border_color(hsla(c.line))
                    .children(rows),
            )
            .child(foot)
            .into_any_element()
    }

    fn settings(&self, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.state.settings;
        let head = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(60.))
            .px(px(12.))
            .child(
                Button::new("back")
                    .ghost()
                    .icon(Icon::new(IconName::ChevronLeft))
                    .accessibility_label("Back")
                    .on_click(cx.listener(|app, _, _, cx| app.show(Screen::Home, cx))),
            )
            .child(mark(20.))
            .child(strong("Settings").text_size(px(18.)));

        let note = s.note.as_ref().map(|note| {
            div()
                .mx(px(22.))
                .mb(px(10.))
                .p(px(12.))
                .rounded(px(8.))
                .bg(hsla(c.pick))
                .child(note.clone())
        });

        let choices =
            [(Ai::Local, "Free, on this PC"), (Ai::Cloud, "Anthropic")].map(|(ai, label)| {
                let on = s.ai == ai;
                let button = Button::new(SharedString::from(format!("ai-{label}")))
                    .label(label)
                    .selected(on)
                    .ghost()
                    .flex_1()
                    .when_on(on, c.face)
                    .on_click(cx.listener(move |app, _, _, cx| app.choose_ai(ai, cx)));
                if on {
                    button.font_weight(FontWeight::SEMIBOLD)
                } else {
                    button
                }
            });
        let ai = div()
            .flex()
            .gap(px(3.))
            .p(px(3.))
            .rounded(px(9.))
            .bg(hsla(c.pick))
            .children(choices);
        let about_ai = match s.ai {
            Ai::Local => "Ollama, or any server that works like OpenAI's. No account.",
            Ai::Cloud => "Needs a key from your Anthropic account. Use costs money.",
        };

        let mut rows = vec![setting(
            c,
            "AI",
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(ai)
                .child(
                    div()
                        .text_size(px(SMALL))
                        .text_color(hsla(c.soft))
                        .child(about_ai),
                )
                .into_any_element(),
        )];
        if s.ai == Ai::Local {
            let address = Input::new(&self.address)
                .aria_label("Server address")
                .line_height(px(BODY * 1.6));
            rows.push(setting(c, "Server address", address.into_any_element()));
        }
        if s.takes_key() {
            rows.push(self.key_row(c, cx));
        }
        rows.push(self.model_row(c, cx));
        if let Some(hotkey) = self.state.hotkey {
            let parts: Vec<&str> = hotkey.split(" + ").collect();
            rows.push(setting(c, "Shortcut", keys(c, &parts)));
        }
        let connect = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(SMALL))
                    .text_color(hsla(c.soft))
                    .child("Let AI apps such as VS Code or Cursor use AnyGuide (MCP)."),
            )
            .child(
                Button::new("connect")
                    .outline()
                    .label("Connect")
                    .accessibility_label("Connect AI apps")
                    .on_click(cx.listener(|app, _, _, cx| app.show(Screen::Connect, cx))),
            );
        rows.push(setting(c, "AI apps", connect.into_any_element()));

        let foot = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(22.))
            .py(px(11.))
            .border_t_1()
            .border_color(hsla(c.line))
            .text_size(px(14.))
            .text_color(hsla(c.soft))
            .child(keys(c, &["Esc"]))
            .child("goes back without saving")
            .child(div().flex_1())
            .child(
                Button::new("save")
                    .primary()
                    .label("Save")
                    .on_click(cx.listener(|app, _, _, cx| app.save(cx))),
            );

        div()
            .flex()
            .flex_col()
            .child(head)
            .children(note)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(22.))
                    .py(px(6.))
                    .border_t_1()
                    .border_color(hsla(c.line))
                    .children(rows),
            )
            .child(
                div()
                    .px(px(22.))
                    .pt(px(4.))
                    .pb(px(16.))
                    .text_size(px(SMALL))
                    .text_color(hsla(c.soft))
                    .child(privacy(s)),
            )
            .child(foot)
            .into_any_element()
    }

    /// The saved key itself is never shown, only that there is one.
    fn key_row(&self, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.state.settings;
        let saved = s.choice().key_saved;
        let label = match s.ai {
            Ai::Local => "Key, if needed",
            Ai::Cloud => "Anthropic key",
        };
        let status = if saved {
            "Saved in Windows. Paste a new one to replace it."
        } else {
            "Windows keeps it, not AnyGuide's files."
        };
        let remove = saved.then(|| {
            Button::new("remove-key")
                .outline()
                .label("Remove")
                .on_click(cx.listener(|app, _, _, cx| app.remove_key(cx)))
        });
        let entry = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .items_center()
                    .child(
                        div().flex_1().child(
                            Input::new(&self.key)
                                .mask_toggle()
                                .aria_label(label)
                                .line_height(px(BODY * 1.6)),
                        ),
                    )
                    .children(remove),
            )
            .child(
                div()
                    .text_size(px(SMALL))
                    .text_color(hsla(c.soft))
                    .child(status),
            );
        setting(c, label, entry.into_any_element())
    }

    fn model_row(&self, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let s = &self.state.settings;
        let (entry, swap): (AnyElement, _) = match &self.models {
            Some((_, list)) if s.picking() => (
                Select::new(list)
                    .accessibility_label("Model")
                    .into_any_element(),
                Button::new("swap-model")
                    .ghost()
                    .label("Type a name")
                    .on_click(cx.listener(|app, _, _, cx| app.type_model(cx))),
            ),
            _ => (
                Input::new(&self.model)
                    .line_height(px(BODY * 1.6))
                    .aria_label("Model")
                    .into_any_element(),
                Button::new("swap-model")
                    .ghost()
                    .label("Show list")
                    .on_click(cx.listener(|app, _, _, cx| app.find_models(cx))),
            ),
        };
        let help = match &s.models {
            Models::Looking => Some("Looking for models..."),
            Models::Failed(why) => Some(why.as_str()),
            Models::Unknown if s.ai == Ai::Cloud && !s.cloud.key_saved => {
                Some("The list of models can be shown once your key is saved.")
            }
            _ => None,
        };
        let entry = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .items_center()
                    .child(div().flex_1().min_w_0().child(entry))
                    .child(swap),
            )
            .children(help.map(|help| {
                div()
                    .text_size(px(SMALL))
                    .text_color(hsla(c.soft))
                    .child(help.to_string())
            }));
        setting(c, "Model", entry.into_any_element())
    }
}

impl Render for Strip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = look::colors(window.appearance());
        let app = self.app.read(cx);
        let body = match &app.state.job {
            Some(job) => strip(job, app.state.hotkey, c, &self.app),
            None => div().into_any_element(),
        };
        div()
            .size_full()
            .bg(hsla(c.face))
            .text_color(hsla(c.text))
            .text_size(px(BODY))
            .font_family("Segoe UI")
            .border_1()
            .border_color(hsla(c.line))
            .child(body)
    }
}

fn strip(job: &Job, hotkey: Option<&str>, c: Colors, app: &gpui_kit::Entity<App>) -> AnyElement {
    let (title, about): (String, Option<String>) = match &job.status {
        Status::Working => {
            let now = job.lines.last().map(|line| match line {
                Line::Said(words) | Line::Step(words) => words.clone(),
            });
            let title = match (now, job.thinking) {
                (Some(now), _) => now,
                (None, _) => job.goal.clone(),
            };
            let about = match hotkey {
                _ if job.thinking => Some("Thinking...".into()),
                Some(keys) => Some(format!("To stop, press {keys}.")),
                None => None,
            };
            (title, about)
        }
        Status::Stopping => (
            "Stopping...".into(),
            Some("The current step ends first. If something is still glowing, press Esc.".into()),
        ),
        Status::Stopped => (
            "Stopped".into(),
            Some("Nothing more will happen. You can reply to continue.".into()),
        ),
        Status::Answered(words) => ("AnyGuide says".into(), Some(words.clone())),
        Status::Failed(words) => ("That did not work".into(), Some(words.clone())),
    };

    // Earlier lines while working; notices that came too late to read after.
    let earlier: Vec<(bool, String)> = match &job.status {
        Status::Working | Status::Stopping => {
            let skip_last = usize::from(matches!(job.status, Status::Working));
            let n = job.lines.len().saturating_sub(skip_last);
            job.lines[..n]
                .iter()
                .map(|line| match line {
                    Line::Step(words) => (true, words.clone()),
                    Line::Said(words) => (false, words.clone()),
                })
                .collect()
        }
        Status::Answered(_) | Status::Failed(_) => job
            .unread()
            .map(|words| (false, words.to_string()))
            .collect(),
        Status::Stopped => Vec::new(),
    };
    let earlier = (!earlier.is_empty()).then(|| {
        div()
            .id("steps")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(20.))
            .py(px(10.))
            .border_b_1()
            .border_color(hsla(c.line))
            .text_size(px(SMALL))
            .text_color(hsla(c.soft))
            .children(earlier.into_iter().map(|(step, words)| {
                div()
                    .flex()
                    .gap(px(12.))
                    .py(px(3.))
                    .child(div().w(px(18.)).children(
                        step.then(|| Icon::new(IconName::Check).text_color(hsla(c.soft))),
                    ))
                    .child(div().flex_1().child(words))
            }))
    });

    let listen = |f: fn(&mut App, &mut Context<App>)| {
        let app = app.clone();
        move |_: &gpui_kit::ClickEvent, _: &mut Window, cx: &mut gpui_kit::App| {
            app.update(cx, f);
        }
    };
    let buttons: Vec<Button> = match &job.status {
        Status::Working => vec![
            Button::new("stop")
                .primary()
                .large()
                .icon(Icon::new(IconName::Square))
                .label("Stop")
                .on_click(listen(App::stop)),
        ],
        Status::Stopping => vec![
            Button::new("stop")
                .primary()
                .large()
                .label("Stopping...")
                .disabled(true),
        ],
        Status::Failed(_) => {
            let first = if job.needs_new_task() {
                Button::new("new-task")
                    .label("New task")
                    .on_click(listen(App::new_task))
            } else {
                Button::new("reply")
                    .label("Try again")
                    .on_click(listen(App::open))
            };
            vec![
                first.primary(),
                Button::new("settings")
                    .outline()
                    .label("Settings")
                    .on_click(listen(|app, cx| app.show(Screen::Settings, cx))),
                Button::new("close")
                    .ghost()
                    .label("Close")
                    .on_click(listen(App::put_away)),
            ]
        }
        Status::Stopped | Status::Answered(_) => vec![
            Button::new("reply")
                .primary()
                .label("Reply")
                .on_click(listen(App::open)),
            Button::new("new-task")
                .outline()
                .label("New task")
                .on_click(listen(App::new_task)),
            Button::new("close")
                .ghost()
                .label("Close")
                .on_click(listen(App::put_away)),
        ],
    };
    let ended = !job.working();
    let drag = app.clone();
    let now = div()
        .id("now")
        .flex()
        .gap(px(14.))
        .items_center()
        .pl(px(20.))
        .pr(px(13.))
        .py(px(13.))
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            drag.read(cx).drag_strip()
        })
        .child(mark(18.))
        .child(
            div()
                .id("words")
                .flex_1()
                .min_w_0()
                .max_h(px(140.))
                .overflow_y_scroll()
                .child(strong(title))
                .children(about.map(|about| {
                    div()
                        .text_size(px(SMALL))
                        .text_color(hsla(if ended { c.text } else { c.soft }))
                        .child(about)
                })),
        );
    let (now, buttons) = if ended {
        let row = div()
            .flex()
            .gap(px(8.))
            .px(px(20.))
            .pb(px(14.))
            .children(buttons);
        (now, Some(row))
    } else {
        (now.children(buttons), None)
    };
    div()
        .size_full()
        .flex()
        .flex_col()
        .justify_end()
        .children(earlier)
        .child(now)
        .children(buttons)
        .into_any_element()
}

/// The bundled icons have no ring around a dot, so "Show me how" draws its own.
fn describe(mode: Mode) -> (&'static str, &'static str, Option<IconName>) {
    match mode {
        Mode::Teach => ("Show me how", "AnyGuide points. You do every click.", None),
        Mode::Help => (
            "Help me, ask each time",
            "It clicks for you, and asks before each step.",
            Some(IconName::CircleCheck),
        ),
        Mode::Do => (
            "Do it for me",
            "It works alone, and asks before anything risky.",
            Some(IconName::Play),
        ),
    }
}

fn mode_icon(icon: Option<IconName>, color: u32) -> AnyElement {
    match icon {
        Some(icon) => Icon::new(icon).text_color(hsla(color)).into_any_element(),
        None => div()
            .size(px(16.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border(px(1.5))
            .border_color(hsla(color))
            .child(div().size(px(4.)).rounded_full().bg(hsla(color)))
            .into_any_element(),
    }
}

fn reopen_hint(state: &State, c: Colors) -> AnyElement {
    match (state.hotkey, state.tray) {
        (Some(hotkey), _) => {
            let parts: Vec<&str> = hotkey.split(" + ").collect();
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(keys(c, &parts))
                .child("opens or hides this anywhere")
                .into_any_element()
        }
        (None, true) => "Click AnyGuide next to the clock to open this again.".into_any_element(),
        (None, false) => "Closing this window quits AnyGuide.".into_any_element(),
    }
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

/// Notes where the content ends, so the window can be made just that tall.
fn measure(
    fit: std::rc::Rc<std::cell::Cell<f32>>,
    app: gpui_kit::WeakEntity<App>,
) -> impl IntoElement {
    gpui_kit::canvas(
        move |bounds, _, cx| {
            let end = f32::from(bounds.origin.y).round();
            if fit.get() != end {
                fit.set(end);
                // Drawn again, at the new size.
                let _ = app.update(cx, |_, cx| cx.notify());
            }
        },
        |_, _, _, _| {},
    )
    .w_full()
    .h(px(0.))
}

/// A label and its control, one row of the settings.
pub(super) fn setting(c: Colors, label: &'static str, control: AnyElement) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(16.))
        .min_h(px(62.))
        .py(px(8.))
        .border_b_1()
        .border_color(hsla(c.line))
        .child(div().w(px(150.)).flex_none().child(strong(label)))
        .child(div().flex_1().min_w_0().child(control))
        .into_any_element()
}

fn keys(c: Colors, names: &[&str]) -> AnyElement {
    div()
        .flex()
        .gap(px(4.))
        .children(names.iter().map(|name| {
            div()
                .px(px(7.))
                .py(px(3.))
                .rounded(px(5.))
                .text_size(px(14.))
                .text_color(hsla(c.soft))
                .bg(hsla(c.key))
                .border_1()
                .border_color(hsla(c.line))
                .child(name.to_string())
        }))
        .into_any_element()
}

pub(super) fn strong(text: impl Into<SharedString>) -> gpui_kit::Div {
    div().font_weight(FontWeight::SEMIBOLD).child(text.into())
}

fn dot(side: f32) -> gpui_kit::Div {
    div()
        .size(px(side))
        .flex_none()
        .rounded_full()
        .bg(hsla(look::AMBER))
}

/// The app's logo: a dark ring around a dot on an amber tile.
pub(super) fn mark(side: f32) -> gpui_kit::Div {
    div()
        .size(px(side))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(side * 0.24))
        .bg(hsla(look::AMBER))
        .child(
            div()
                .size(px(side * 0.66))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border(px(side * 0.11))
                .border_color(hsla(0x1b1d21))
                .child(div().size(px(side * 0.2)).rounded_full().bg(hsla(0x1b1d21))),
        )
}

pub(super) trait OnBackground {
    fn when_on(self, on: bool, color: u32) -> Self;
}

impl OnBackground for Button {
    fn when_on(self, on: bool, color: u32) -> Self {
        if on { self.bg(hsla(color)) } else { self }
    }
}

/// In debug builds, the goal as plain text too, to compare it with the field.
#[cfg(debug_assertions)]
fn preview_text(state: &State) -> Option<gpui_kit::Div> {
    std::env::var_os("ANYGUIDE_PREVIEW_TEXT")?;
    Some(
        div()
            .pl(px(44.))
            .text_size(px(44.))
            .child(state.goal.clone()),
    )
}

#[cfg(not(debug_assertions))]
fn preview_text(_: &State) -> Option<gpui_kit::Div> {
    None
}
