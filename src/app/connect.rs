//! The screen that connects other AI apps to AnyGuide with one click.

use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Selectable as _, Sizable as _};
use gpui_kit::{
    AnyElement, ClipboardItem, Context, FontWeight, IntoElement, ParentElement as _,
    PathPromptOptions, SharedString, Styled as _, div, px,
};

use super::App;
use super::look::{self, Colors, hsla};
use super::state::{Screen, sentence};
use super::view::{OnBackground as _, SMALL, mark, setting, strong};
use crate::act::Mode;
use crate::connect::{self, APPS, Places, Status};

/// What other apps may do. "Help me" is left out, because over MCP it is the
/// same as "Do it for me": the other app does the asking.
const CHOICES: [(Mode, &str); 2] = [(Mode::Teach, "Only show me"), (Mode::Do, "Act for me too")];

pub struct Connect {
    mode: Mode,
    apps: Vec<(connect::App, Status)>,
    note: Option<String>,
}

impl Default for Connect {
    fn default() -> Self {
        Self {
            mode: Mode::Teach,
            apps: Vec::new(),
            note: None,
        }
    }
}

impl Connect {
    /// Looks again, since the files can change at any time.
    fn look(&mut self) {
        self.apps = match here() {
            Ok((at, exe)) => APPS.map(|app| (app, app.status(&at, &exe))).into(),
            Err(error) => {
                self.note = Some(sentence(&format!("{error:#}")));
                Vec::new()
            }
        };
    }

    /// Starts from what the connected apps may do now.
    pub fn open(&mut self) {
        self.note = None;
        self.look();
        let acts = |status: &Status| matches!(status, Status::Connected(Mode::Help | Mode::Do));
        self.mode = if self.apps.iter().any(|(_, status)| acts(status)) {
            Mode::Do
        } else {
            Mode::Teach
        };
    }

    /// Shows how it went, and what the files say now.
    fn done(&mut self, result: anyhow::Result<String>) {
        self.note = Some(result.unwrap_or_else(|error| sentence(&format!("{error:#}"))));
        self.look();
    }
}

fn here() -> anyhow::Result<(Places, PathBuf)> {
    Ok((Places::of_this_person()?, std::env::current_exe()?))
}

/// The two modes that act are the same over MCP.
fn same(a: Mode, b: Mode) -> bool {
    (a == Mode::Teach) == (b == Mode::Teach)
}

impl App {
    fn connect_app(&mut self, app: connect::App, cx: &mut Context<Self>) {
        let mode = self.connect.mode;
        let result = here().and_then(|(at, exe)| app.connect(&at, &exe, mode));
        let said = format!("{} is connected. If it is open, restart it.", app.name());
        self.connect.done(result.map(|()| said));
        cx.notify();
    }

    fn disconnect_app(&mut self, app: connect::App, cx: &mut Context<Self>) {
        let result = here().and_then(|(at, _)| app.disconnect(&at));
        let said = format!("{} is disconnected. If it is open, restart it.", app.name());
        self.connect.done(result.map(|()| said));
        cx.notify();
    }

    fn connect_other(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose the app's MCP settings file".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(files))) = chosen.await else {
                return;
            };
            let _ = this.update(cx, |app, cx| {
                let mode = app.connect.mode;
                for file in files {
                    let result =
                        here().and_then(|(_, exe)| connect::connect_file(&file, &exe, mode));
                    let said = "Added. If that app is open, restart it.".to_string();
                    app.connect.done(result.map(|()| said));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn copy_setup(&mut self, app: Option<connect::App>, cx: &mut Context<Self>) {
        let mode = self.connect.mode;
        let text = here().and_then(|(_, exe)| connect::as_text(app, &exe, mode));
        let result = text.map(|text| {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            "Copied. Paste it into the app's MCP settings.".to_string()
        });
        self.connect.done(result);
        cx.notify();
    }

    pub(super) fn connect_screen(&self, c: Colors, cx: &mut Context<Self>) -> AnyElement {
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
                    .on_click(cx.listener(|app, _, _, cx| app.show(Screen::Settings, cx))),
            )
            .child(mark(20.))
            .child(strong("Connect AI apps").text_size(px(18.)));
        let note = self.connect.note.as_ref().map(|note| {
            div()
                .mx(px(22.))
                .mb(px(10.))
                .p(px(12.))
                .rounded(px(8.))
                .bg(hsla(c.pick))
                .child(note.clone())
        });

        let mut rows = vec![self.may_row(c, cx)];
        let mut missing = Vec::new();
        for (app, status) in &self.connect.apps {
            match status {
                Status::NotInstalled => missing.push(app.name()),
                _ => rows.push(self.app_row(*app, status, c, cx)),
            }
        }
        rows.push(other_row(c, cx));
        let missing = (!missing.is_empty())
            .then(|| soft(c, format!("Not found on this PC: {}.", missing.join(", "))));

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
                    .pt(px(6.))
                    .pb(px(16.))
                    .border_t_1()
                    .border_color(hsla(c.line))
                    .children(rows)
                    .children(missing.map(|m| m.pt(px(10.)))),
            )
            .into_any_element()
    }

    fn may_row(&self, c: Colors, cx: &mut Context<Self>) -> AnyElement {
        let mode = self.connect.mode;
        let choices = CHOICES.map(|(choice, label)| {
            let on = same(choice, mode);
            let button = Button::new(label)
                .label(label)
                .selected(on)
                .ghost()
                .flex_1()
                .when_on(on, c.face)
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.connect.mode = choice;
                    cx.notify();
                }));
            if on {
                button.font_weight(FontWeight::SEMIBOLD)
            } else {
                button
            }
        });
        let about = match mode {
            Mode::Teach => {
                "The app can look at your PC and point at things. It cannot click or change \
                 anything."
            }
            _ => {
                "The app can also click, type, change files and run commands. Let it ask you \
                 first, because AnyGuide does not ask again."
            }
        };
        let choices = div()
            .flex()
            .gap(px(3.))
            .p(px(3.))
            .rounded(px(9.))
            .bg(hsla(c.pick))
            .children(choices);
        let control = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(choices)
            .child(soft(c, about));
        setting(c, "What they may do", control.into_any_element())
    }

    fn app_row(
        &self,
        app: connect::App,
        status: &Status,
        c: Colors,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (words, action) = match status {
            Status::Connected(mode) => (
                match mode {
                    Mode::Teach => "Connected, only shows",
                    _ => "Connected, can act",
                },
                (!same(*mode, self.connect.mode)).then_some("Change"),
            ),
            Status::Elsewhere => ("Uses another copy of AnyGuide", Some("Fix")),
            Status::Unreadable => ("Its file has comments or a mistake. Add it by hand.", None),
            Status::NotConnected | Status::NotInstalled => ("Not connected", Some("Connect")),
        };
        let button = |label: &'static str| {
            let name = format!("{label} {}", app.name());
            Button::new(SharedString::from(name.clone()))
                .small()
                .label(label)
                .accessibility_label(name)
        };
        let add = action.map(|label| {
            button(label)
                .primary()
                .on_click(cx.listener(move |this, _, _, cx| this.connect_app(app, cx)))
        });
        let remove = matches!(status, Status::Connected(_) | Status::Elsewhere).then(|| {
            button("Disconnect")
                .outline()
                .on_click(cx.listener(move |this, _, _, cx| this.disconnect_app(app, cx)))
        });
        let copy = (*status == Status::Unreadable).then(|| {
            button("Copy setup")
                .outline()
                .on_click(cx.listener(move |this, _, _, cx| this.copy_setup(Some(app), cx)))
        });
        let on = matches!(status, Status::Connected(_));
        let color = hsla(if on { look::AMBER } else { c.soft });
        let sign = div()
            .size(px(9.))
            .flex_none()
            .rounded_full()
            .border_1()
            .border_color(color);
        let row = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(if on { sign.bg(color) } else { sign })
            .child(soft(c, words).flex_1().min_w_0())
            .children(add)
            .children(copy)
            .children(remove);
        setting(c, app.name(), row.into_any_element())
    }
}

fn other_row(c: Colors, cx: &mut Context<App>) -> AnyElement {
    let file = Button::new("other-file")
        .outline()
        .small()
        .label("Choose its settings file")
        .on_click(cx.listener(|app, _, _, cx| app.connect_other(cx)));
    let copy = Button::new("copy-setup")
        .outline()
        .small()
        .label("Copy setup")
        .on_click(cx.listener(|app, _, _, cx| app.copy_setup(None, cx)));
    let control = div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(div().flex().gap(px(8.)).child(file).child(copy))
        .child(soft(c, "For any other app that supports MCP."));
    setting(c, "Another app", control.into_any_element())
}

fn soft(c: Colors, text: impl Into<SharedString>) -> gpui_kit::Div {
    div()
        .text_size(px(SMALL))
        .text_color(hsla(c.soft))
        .child(text.into())
}
