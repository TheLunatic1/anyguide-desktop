//! Acting for the person: clicking and typing, behind rules an AI cannot change.
//!
//! The mode is chosen by the person when AnyGuide starts. Every action is shown
//! on screen first, Esc stops it, and approval is asked in a Windows dialog
//! rather than through the AI.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use uiautomation::UIElement;
use uiautomation::patterns::{
    UIExpandCollapsePattern, UIInvokePattern, UISelectionItemPattern, UITogglePattern,
    UIValuePattern,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW,
};
use windows::core::{HSTRING, w};

use crate::search;
use crate::ui::Control;

#[derive(Clone, Copy, PartialEq, Eq, Debug, ValueEnum)]
pub enum Mode {
    /// Only point. The person does every click.
    Teach,
    /// Act, but ask before every action.
    Help,
    /// Act alone, and ask only before anything that is not known to be harmless.
    Do,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action<'a> {
    Press,
    Type(&'a str),
}

/// How long an action is shown before it happens, so Esc can stop it.
pub const WARNING_TIME: Duration = Duration::from_millis(900);

/// Choosing one of these only changes what is selected or visible.
const HARMLESS_KINDS: &[&str] = &["TabItem", "TreeItem", "ListItem"];

/// Buttons and menu items that only move around. Anything not listed, in any
/// language, needs approval: an unknown button might delete, send or pay.
const HARMLESS_NAMES: &[&str] = &[
    "back",
    "cancel",
    "collapse",
    "edit",
    "expand",
    "file",
    "find",
    "format",
    "forward",
    "help",
    "home",
    "insert",
    "maximize",
    "menu",
    "minimize",
    "more",
    "more options",
    "new",
    "next",
    "previous",
    "refresh",
    "search",
    "settings",
    "show more",
    "tools",
    "view",
    "zoom in",
    "zoom out",
];

pub fn needs_approval(mode: Mode, control: &Control, action: Action) -> bool {
    match (mode, action) {
        (Mode::Teach | Mode::Help, _) => true,
        // Text stays in the field until something else submits it, unless it
        // contains a line break, which many apps treat as "send".
        (Mode::Do, Action::Type(text)) => text.contains(['\n', '\r']),
        (Mode::Do, Action::Press) => {
            !HARMLESS_KINDS.contains(&control.kind.as_str())
                && !HARMLESS_NAMES
                    .iter()
                    .any(|name| search::score(name, &control.name) == 100)
        }
    }
}

/// Asks on screen. Closing the dialog or pressing Enter means no.
pub fn approve(window: &str, control: &Control, action: Action) -> bool {
    let what = match action {
        Action::Press => format!("press \"{}\"", control.label()),
        Action::Type(text) => format!("type this into \"{}\":\n\n{text}", control.label()),
    };
    let question = HSTRING::from(format!(
        "In \"{window}\", AnyGuide wants to {what}\n\nAllow it?"
    ));
    let style = MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND;
    unsafe { MessageBoxW(None, &question, w!("AnyGuide"), style) == IDYES }
}

pub fn perform(element: &UIElement, action: Action) -> Result<()> {
    if !element.is_enabled().unwrap_or(false) {
        bail!("that control is disabled right now");
    }
    match action {
        Action::Press => press(element),
        Action::Type(text) => type_text(element, text),
    }
}

/// Uses what the control says it can do, and the real mouse only if it says
/// nothing.
fn press(element: &UIElement) -> Result<()> {
    if let Ok(p) = element.get_pattern::<UIInvokePattern>() {
        return p.invoke().context("the control did not respond");
    }
    if let Ok(p) = element.get_pattern::<UISelectionItemPattern>() {
        return p.select().context("the item could not be selected");
    }
    if let Ok(p) = element.get_pattern::<UITogglePattern>() {
        return p.toggle().context("the control could not be switched");
    }
    if let Ok(p) = element.get_pattern::<UIExpandCollapsePattern>() {
        return p.expand().context("the menu could not be opened");
    }
    element.click().context("the control could not be clicked")
}

fn type_text(element: &UIElement, text: &str) -> Result<()> {
    if element.is_password().unwrap_or(true) {
        bail!("AnyGuide never types into password fields; ask the person to do it");
    }
    if let Ok(p) = element.get_pattern::<UIValuePattern>()
        && !p.is_readonly().unwrap_or(true)
        && p.set_value(text).is_ok()
    {
        return Ok(());
    }
    element
        .set_focus()
        .context("the field could not be selected")?;
    element
        .send_text(text, 5)
        .context("the text could not be typed")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn control(kind: &str, name: &str) -> Control {
        Control {
            kind: kind.into(),
            name: name.into(),
            automation_id: String::new(),
            shortcut: String::new(),
            help: String::new(),
            enabled: true,
        }
    }

    fn asks(kind: &str, name: &str) -> bool {
        needs_approval(Mode::Do, &control(kind, name), Action::Press)
    }

    #[test]
    fn moving_around_is_free() {
        assert!(!asks("MenuItem", "File"));
        assert!(!asks("TabItem", "Anything"));
    }

    #[test]
    fn dangerous_and_unknown_buttons_need_approval() {
        for name in [
            "Delete",
            "Send",
            "Pay now",
            "Install",
            "মুছুন",
            "",
            "Open and delete",
        ] {
            assert!(asks("Button", name), "{name} should need approval");
        }
    }

    #[test]
    fn help_mode_always_asks() {
        assert!(needs_approval(
            Mode::Help,
            &control("MenuItem", "File"),
            Action::Press
        ));
    }

    #[test]
    fn typing_a_line_break_needs_approval() {
        let field = control("Edit", "Message");
        assert!(!needs_approval(Mode::Do, &field, Action::Type("hello")));
        assert!(needs_approval(Mode::Do, &field, Action::Type("hello\n")));
    }
}
