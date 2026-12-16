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
    UIExpandCollapsePattern, UIInvokePattern, UISelectionItemPattern, UITextPattern,
    UITogglePattern, UIValuePattern,
};
use uiautomation::types::ExpandCollapseState;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW,
};
use windows::core::{HSTRING, w};

use crate::input::{self, Mouse};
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
    RightClick,
    DoubleClick,
    /// How many pages to move, and which way.
    Scroll(Direction, u32),
}

impl Action<'_> {
    /// What AnyGuide is about to do, to finish "AnyGuide will ...".
    pub fn describe(self, label: &str) -> String {
        match self {
            Self::Press => format!("press \"{label}\""),
            Self::Type(_) => format!("type into \"{label}\""),
            Self::RightClick => format!("right-click \"{label}\""),
            Self::DoubleClick => format!("double-click \"{label}\""),
            Self::Scroll(direction, _) => format!("scroll {} in \"{label}\"", direction.as_str()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl Direction {
    pub fn parse(text: &str) -> Result<Self> {
        Ok(match text {
            "up" => Self::Up,
            "down" => Self::Down,
            "left" => Self::Left,
            "right" => Self::Right,
            _ => bail!("the direction must be up, down, left or right"),
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// How long an action is shown before it happens, so Esc can stop it.
pub const WARNING_TIME: Duration = Duration::from_millis(900);

/// Selecting one of these only changes what is selected or visible.
const ITEMS: &[&str] = &["TabItem", "TreeItem", "ListItem"];

/// These open a menu or list when they can be expanded.
const MENUS: &[&str] = &["ComboBox", "MenuItem"];

/// Buttons that do the same harmless thing in every app. Words like "Next",
/// "New" or "Format" are not here: they can install, send or erase.
const HARMLESS_BUTTONS: &[&str] = &[
    "maximise", "maximize", "minimise", "minimize", "zoom in", "zoom out",
];

/// What pressing a control will really do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    Select,
    Expand,
    Invoke,
    Toggle,
    Mouse,
}

/// Picks the gentlest way the control offers. For a file, "invoke" means open,
/// so selecting has to come first.
fn choose(kind: &str, offers: impl Fn(Way) -> bool) -> Way {
    let order = if ITEMS.contains(&kind) {
        [Way::Select, Way::Invoke, Way::Toggle, Way::Expand]
    } else if MENUS.contains(&kind) {
        [Way::Expand, Way::Invoke, Way::Select, Way::Toggle]
    } else {
        [Way::Invoke, Way::Select, Way::Toggle, Way::Expand]
    };
    order.into_iter().find(|w| offers(*w)).unwrap_or(Way::Mouse)
}

/// Decided once, before asking, so what is allowed is what happens.
pub fn way_to_press(element: &UIElement, control: &Control) -> Way {
    choose(&control.kind, |way| match way {
        Way::Select => element.get_pattern::<UISelectionItemPattern>().is_ok(),
        Way::Invoke => element.get_pattern::<UIInvokePattern>().is_ok(),
        Way::Toggle => element.get_pattern::<UITogglePattern>().is_ok(),
        Way::Expand => element
            .get_pattern::<UIExpandCollapsePattern>()
            .and_then(|p| p.get_state())
            .is_ok_and(|state| state != ExpandCollapseState::LeafNode),
        Way::Mouse => true,
    })
}

/// `way` only matters for pressing.
pub fn needs_approval(mode: Mode, control: &Control, action: Action, way: Way) -> bool {
    let item = ITEMS.contains(&control.kind.as_str());
    match (mode, action) {
        (Mode::Teach | Mode::Help, _) => true,
        // Text stays in the field until something else submits it, unless it
        // contains a line break, which many apps treat as "send". A tab can
        // move on to the next field.
        (Mode::Do, Action::Type(text)) => text.contains(char::is_control),
        (Mode::Do, Action::Press) => match way {
            Way::Expand => false,
            Way::Select => !item,
            Way::Toggle => true,
            Way::Invoke | Way::Mouse => {
                control.kind != "Button"
                    || !HARMLESS_BUTTONS
                        .iter()
                        .any(|name| search::score(name, &control.name) == 100)
            }
        },
        // Opens a menu on these. Elsewhere it can do anything, such as paste.
        (Mode::Do, Action::RightClick) => !item,
        // Can run a program.
        (Mode::Do, Action::DoubleClick) => true,
        (Mode::Do, Action::Scroll(..)) => false,
    }
}

pub fn check_mode(mode: Mode) -> Result<()> {
    if mode == Mode::Teach {
        bail!("AnyGuide is in teach mode: use show_step and let the person click");
    }
    Ok(())
}

/// The gate every action passes. After Esc even a harmless one has to ask, and
/// only a yes clears that.
pub fn permit(stopped: &mut bool, needs_approval: bool, ask: impl FnOnce() -> bool) -> Result<()> {
    if *stopped || needs_approval {
        if !ask() {
            bail!("the person did not allow this; ask them what they want instead");
        }
        *stopped = false;
    }
    Ok(())
}

pub fn approve(window: &str, control: &Control, action: Action) -> bool {
    let mut what = action.describe(control.label());
    if let Action::Type(text) = action {
        what = format!("{what}:\n\n{text}");
    }
    ask(&format!("In \"{window}\", AnyGuide wants to {what}"))
}

/// Asks on screen. Pressing Enter means no.
pub fn ask(what: &str) -> bool {
    let question = HSTRING::from(format!("{what}\n\nAllow it?"));
    let style = MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND;
    unsafe { MessageBoxW(None, &question, w!("AnyGuide"), style) == IDYES }
}

/// Does what was allowed. Scrolling is separate, because it is the area around
/// a control that scrolls.
pub fn perform(window: HWND, element: &UIElement, action: Action, way: Way) -> Result<()> {
    if !element.is_enabled().unwrap_or(false) {
        bail!("that control is disabled right now");
    }
    match action {
        Action::Press => press(window, element, way),
        Action::Type(text) => type_text(window, element, text),
        Action::RightClick => mouse(window, element, Mouse::RightClick),
        Action::DoubleClick => mouse(window, element, Mouse::DoubleClick),
        Action::Scroll(..) => bail!("a control cannot be scrolled by itself"),
    }
}

/// Uses the real mouse in the middle of the control.
pub fn mouse(window: HWND, element: &UIElement, action: Mouse) -> Result<()> {
    let r = element
        .get_bounding_rectangle()
        .context("the control is no longer on screen")?;
    let x = (r.get_left() + r.get_right()) / 2;
    let y = (r.get_top() + r.get_bottom()) / 2;
    input::mouse(window, x, y, action)
}

fn press(window: HWND, element: &UIElement, way: Way) -> Result<()> {
    let done = match way {
        Way::Select => element
            .get_pattern::<UISelectionItemPattern>()
            .and_then(|p| p.select()),
        Way::Invoke => element
            .get_pattern::<UIInvokePattern>()
            .and_then(|p| p.invoke()),
        Way::Toggle => element
            .get_pattern::<UITogglePattern>()
            .and_then(|p| p.toggle()),
        Way::Expand => element
            .get_pattern::<UIExpandCollapsePattern>()
            .and_then(|p| p.expand()),
        Way::Mouse => return mouse(window, element, Mouse::Click),
    };
    done.context("the control did not respond")
}

/// Replaces what is in the field.
fn type_text(window: HWND, element: &UIElement, text: &str) -> Result<()> {
    if element.is_password().unwrap_or(true) {
        bail!("AnyGuide never types into password fields; ask the person to do it");
    }
    if let Ok(p) = element.get_pattern::<UIValuePattern>()
        && !p.is_readonly().unwrap_or(true)
        && p.set_value(text).is_ok()
    {
        return Ok(());
    }
    // As a key press, Tab would carry on typing in the next field, which may
    // be a password.
    if text.contains(|c: char| c.is_control() && c != '\n' && c != '\r') {
        bail!("this field only takes plain text, without tabs");
    }
    element
        .set_focus()
        .context("the field could not be selected")?;
    if !select_all(element) {
        bail!("the text already in that field could not be replaced; ask the person to clear it");
    }
    input::type_text(window, text, || {
        element.has_keyboard_focus().unwrap_or(false)
    })
}

/// Selects everything in a field, so typing replaces it. Returns false unless
/// the field confirms that everything is selected, or that it is empty.
fn select_all(element: &UIElement) -> bool {
    let select = || -> uiautomation::Result<bool> {
        let pattern = element.get_pattern::<UITextPattern>()?;
        let everything = pattern.get_document_range()?;
        let text = everything.get_text(-1)?;
        if text.is_empty() {
            return Ok(true);
        }
        everything.select()?;
        let selected = pattern.get_selection()?;
        Ok(selected.len() == 1 && selected[0].get_text(-1)? == text)
    };
    select().unwrap_or(false)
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

    fn asks(kind: &str, name: &str, way: Way) -> bool {
        needs_approval(Mode::Do, &control(kind, name), Action::Press, way)
    }

    #[test]
    fn opening_menus_and_selecting_is_free() {
        assert!(!asks("MenuItem", "File", Way::Expand));
        assert!(!asks("ComboBox", "Font", Way::Expand));
        assert!(!asks("ListItem", "setup.exe", Way::Select));
        assert!(!asks("Button", "Minimise", Way::Invoke));
    }

    #[test]
    fn an_item_that_would_open_needs_approval() {
        assert!(asks("ListItem", "setup.exe", Way::Invoke));
        assert!(asks("ListItem", "setup.exe", Way::Mouse));
        assert!(asks("TreeItem", "Maximize", Way::Invoke));
    }

    #[test]
    fn settings_need_approval() {
        assert!(asks("CheckBox", "Firewall", Way::Toggle));
        assert!(asks("RadioButton", "Erase disk", Way::Select));
    }

    #[test]
    fn the_gentlest_way_is_chosen() {
        // A file in a folder window offers all of these.
        assert_eq!(choose("ListItem", |w| w != Way::Expand), Way::Select);
        assert_eq!(choose("ListItem", |w| w == Way::Invoke), Way::Invoke);
        assert_eq!(choose("MenuItem", |_| true), Way::Expand);
        assert_eq!(choose("MenuItem", |w| w == Way::Invoke), Way::Invoke);
        // A split button's main half acts; only its arrow opens a list.
        assert_eq!(choose("SplitButton", |_| true), Way::Invoke);
        assert_eq!(choose("Button", |_| false), Way::Mouse);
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
            "Next",
            "New",
            "Format",
            "Edit",
            "Cancel",
        ] {
            let ask = asks("Button", name, Way::Invoke);
            assert!(ask, "{name} should need approval");
        }
    }

    #[test]
    fn a_file_with_a_harmless_name_needs_approval() {
        assert!(asks("DataItem", "Minimize", Way::Invoke));
        assert!(asks("Hyperlink", "Zoom in", Way::Invoke));
    }

    #[test]
    fn help_mode_always_asks() {
        let file = control("MenuItem", "File");
        let scroll = Action::Scroll(Direction::Down, 1);
        for action in [Action::Press, Action::RightClick, scroll] {
            assert!(needs_approval(Mode::Help, &file, action, Way::Expand));
        }
    }

    #[test]
    fn double_click_always_needs_approval() {
        let file = control("ListItem", "setup");
        assert!(needs_approval(
            Mode::Do,
            &file,
            Action::DoubleClick,
            Way::Select
        ));
    }

    #[test]
    fn right_click_is_free_only_on_items() {
        let ask = |kind| {
            needs_approval(
                Mode::Do,
                &control(kind, "x"),
                Action::RightClick,
                Way::Mouse,
            )
        };
        assert!(!ask("ListItem"));
        assert!(ask("Button") && ask("Edit"));
    }

    #[test]
    fn teach_mode_is_refused() {
        assert!(check_mode(Mode::Teach).is_err());
        assert!(check_mode(Mode::Do).is_ok());
    }

    #[test]
    fn after_esc_the_next_action_asks() {
        let mut stopped = true;
        assert!(permit(&mut stopped, false, || false).is_err());
        assert!(stopped, "a no must not clear the stop");
        assert!(permit(&mut stopped, false, || true).is_ok());
        assert!(!stopped);
        // Harmless again, so nobody is asked.
        assert!(permit(&mut stopped, false, || panic!("asked")).is_ok());
    }

    #[test]
    fn a_no_stops_the_action() {
        assert!(permit(&mut false, true, || false).is_err());
    }

    #[test]
    fn typing_a_line_break_needs_approval() {
        let field = control("Edit", "Message");
        let ask = |text| needs_approval(Mode::Do, &field, Action::Type(text), Way::Mouse);
        assert!(!ask("hello"));
        assert!(ask("hello\n") && ask("a\tb"));
    }
}
