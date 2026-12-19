//! Acting for the person: clicking and typing, behind rules an AI cannot change.
//!
//! The mode is chosen by the person when AnyGuide starts. Every action is shown
//! on screen first, Esc stops it, and approval is asked in a Windows dialog
//! rather than through the AI.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use clap::ValueEnum;
use uiautomation::UIElement;
use uiautomation::patterns::{
    UIExpandCollapsePattern, UIInvokePattern, UISelectionItemPattern, UITextPattern,
    UITogglePattern, UIValuePattern,
};
use uiautomation::types::ExpandCollapseState;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetDlgCtrlID, GetParent, IDYES, LBN_SELCHANGE, MB_DEFBUTTON2, MB_ICONWARNING, MB_SETFOREGROUND,
    MB_TOPMOST, MB_YESNO, MessageBoxW, PostMessageW, WM_COMMAND,
};
use windows::core::{HSTRING, w};

use crate::input::{self, Mouse};
use crate::overlay::Outcome;
use crate::search;
use crate::ui::{Control, TEXT};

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
        // Read from a picture: nobody knows what is really under it.
        _ if control.kind == TEXT => true,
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

/// A password field cannot be recognised in a picture, so text found there is
/// never typed into.
pub fn check_target(control: &Control, action: Action) -> Result<()> {
    if control.kind == TEXT && matches!(action, Action::Type(_)) {
        bail!("AnyGuide cannot type into text it read from a picture; ask the person to do it");
    }
    Ok(())
}

/// Whether the person wants everything to stop, by Esc or by a Stop button.
#[derive(Default)]
pub struct Stop {
    /// The Stop button, if there is one. Whoever owns it also clears it.
    button: Option<Arc<AtomicBool>>,
    /// Set by a stop. The next action must be approved, and only the person's
    /// yes clears it. A new task or another mode does not: from here it cannot
    /// be told whether the person started that or something else did, and one
    /// question too many costs less than one too few. It lasts as long as the
    /// `Stop` does, so whoever holds one must keep it instead of making a new one.
    ask_next: bool,
    /// An AI agent is connected that asks the person itself, so only the
    /// question after a stop is asked here.
    agent_asks: bool,
}

impl Stop {
    /// Leaves the questions to the agent, so the person does not answer each
    /// one twice. Only for an agent that came in over MCP: the AI inside the
    /// app has nobody else to ask for it.
    pub fn leave_questions_to_agent(&mut self) {
        self.agent_asks = true;
    }

    pub fn agent_asks(&self) -> bool {
        self.agent_asks
    }

    pub fn listen_to(&mut self, button: Arc<AtomicBool>) {
        // A stop that nobody has acted on yet must not get lost.
        self.ask_next |= self.requested();
        self.button = Some(button);
    }

    pub fn requested(&self) -> bool {
        let button = self.button.as_ref();
        button.is_some_and(|b| b.load(Ordering::SeqCst))
    }

    /// Records a stop and returns the error that ends the action.
    pub fn stopped(&mut self) -> anyhow::Error {
        self.ask_next = true;
        anyhow!("the person stopped this; do not continue without asking them")
    }

    /// Fails if the Stop button was pressed.
    pub fn check(&mut self) -> Result<()> {
        if self.requested() {
            return Err(self.stopped());
        }
        Ok(())
    }

    /// The gate every action passes. After a stop even a harmless one has to ask.
    pub fn permit(&mut self, needs_approval: bool, ask: impl FnOnce() -> bool) -> Result<()> {
        self.check()?;
        if self.ask_next || (needs_approval && !self.agent_asks) {
            let allowed = ask();
            // Stop may have been pressed while the question was open.
            self.check()?;
            if !allowed {
                bail!("the person did not allow this; ask them what they want instead");
            }
            self.ask_next = false;
        }
        Ok(())
    }

    /// Runs the warning before an action. The action may go ahead only if this
    /// returns true. False means the person clicked there themselves.
    pub fn warn(&mut self, show: impl FnOnce(&Self) -> Result<Outcome>) -> Result<bool> {
        match show(self)? {
            Outcome::TimedOut => self.check().map(|()| true),
            Outcome::Clicked => Ok(false),
            Outcome::Gone => bail!("it disappeared from the screen; read the window again"),
            Outcome::Dismissed => Err(self.stopped()),
        }
    }
}

pub fn approve(window: &str, control: &Control, action: Action) -> bool {
    let mut what = action.describe(control.label());
    if let Action::Type(text) = action {
        what = format!("{what}, replacing anything already there:\n\n{text}");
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
pub fn perform(
    window: HWND,
    element: &UIElement,
    action: Action,
    way: Way,
    stop: &mut Stop,
) -> Result<()> {
    if !element.is_enabled().unwrap_or(false) {
        bail!("that control is disabled right now");
    }
    match action {
        Action::Press => press(window, element, way),
        Action::Type(text) => type_text(window, element, text, stop),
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
            .and_then(|p| {
                p.select()?;
                if let Ok(list) = p.get_selection_container() {
                    tell_about_selection(&list);
                }
                Ok(())
            }),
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

/// An old-style list box shows the new selection but does not tell its program,
/// which then does nothing. A real click does tell it, so this does the same.
fn tell_about_selection(list: &UIElement) {
    let class = list.get_classname().unwrap_or_default().to_lowercase();
    let Ok(handle) = list.get_native_window_handle() else {
        return;
    };
    let list: HWND = handle.into();
    if !class.contains("listbox") || list.is_invalid() {
        return;
    }
    unsafe {
        let Ok(parent) = GetParent(list) else {
            return;
        };
        let id = GetDlgCtrlID(list) as usize & 0xFFFF;
        let what = WPARAM(id | (LBN_SELCHANGE as usize) << 16);
        // Posted, so a program that hangs cannot hold this one up.
        let _ = PostMessageW(Some(parent), WM_COMMAND, what, LPARAM(list.0 as isize));
    }
}

/// Whether typing here would replace something.
pub fn holds_text(element: &UIElement) -> bool {
    let value = element
        .get_pattern::<UIValuePattern>()
        .and_then(|p| p.get_value());
    let text = element
        .get_pattern::<UITextPattern>()
        .and_then(|p| p.get_document_range())
        .and_then(|range| range.get_text(1));
    may_hold_text(value.ok().as_deref(), text.ok().as_deref())
}

/// A field can say what it holds in two ways, and some answer only one of
/// them truthfully. Empty only if nothing says otherwise and at least one
/// could be read.
fn may_hold_text(value: Option<&str>, text: Option<&str>) -> bool {
    let known = value.is_some() || text.is_some();
    let filled = |answer: Option<&str>| answer.is_some_and(|a| !a.is_empty());
    !known || filled(value) || filled(text)
}

/// Replaces what is in the field.
fn type_text(window: HWND, element: &UIElement, text: &str, stop: &mut Stop) -> Result<()> {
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
        stop.check()?;
        if !element.has_keyboard_focus().unwrap_or(false) {
            bail!("the field lost the cursor, so typing stopped; read the window again");
        }
        Ok(())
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
    use std::time::Instant;

    use super::*;
    use crate::overlay::{self, Area};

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
    fn text_from_a_picture_always_needs_approval() {
        let scroll = Action::Scroll(Direction::Down, 1);
        for name in ["Minimize", "Zoom in", "Delete", ""] {
            let spot = control(TEXT, name);
            for mode in [Mode::Teach, Mode::Help, Mode::Do] {
                for action in [
                    Action::Press,
                    Action::RightClick,
                    Action::DoubleClick,
                    scroll,
                ] {
                    for way in [Way::Mouse, Way::Expand, Way::Select] {
                        assert!(needs_approval(mode, &spot, action, way), "{name}");
                    }
                }
            }
        }
    }

    #[test]
    fn text_from_a_picture_is_never_typed_into() {
        assert!(check_target(&control(TEXT, "Name"), Action::Type("x")).is_err());
        assert!(check_target(&control(TEXT, "Name"), Action::Press).is_ok());
        assert!(check_target(&control("Edit", "Name"), Action::Type("x")).is_ok());
    }

    #[test]
    fn a_field_is_empty_only_if_nothing_says_otherwise() {
        assert!(!may_hold_text(Some(""), Some("")));
        assert!(!may_hold_text(Some(""), None));
        assert!(!may_hold_text(None, Some("")));
        // Rich text fields often report an empty value.
        assert!(may_hold_text(Some(""), Some("d")));
        assert!(may_hold_text(Some("draft"), Some("")));
        assert!(may_hold_text(Some("draft"), None));
        assert!(may_hold_text(None, None));
    }

    #[test]
    fn teach_mode_is_refused() {
        assert!(check_mode(Mode::Teach).is_err());
        assert!(check_mode(Mode::Do).is_ok());
    }

    #[test]
    fn after_esc_the_next_action_asks() {
        let mut stop = Stop::default();
        assert!(stop.warn(|_| Ok(Outcome::Dismissed)).is_err());
        assert!(stop.permit(false, || false).is_err());
        assert!(stop.ask_next, "a no must not clear the stop");
        assert!(stop.permit(false, || true).is_ok());
        // Harmless again, so nobody is asked.
        assert!(stop.permit(false, || panic!("asked")).is_ok());
    }

    fn with_button() -> (Stop, Arc<AtomicBool>) {
        let button = Arc::new(AtomicBool::new(false));
        let mut stop = Stop::default();
        stop.listen_to(button.clone());
        (stop, button)
    }

    #[test]
    fn stop_during_the_warning_cancels_the_action() {
        let (mut stop, button) = with_button();
        let presser = button.clone();
        let started = Instant::now();
        let area = Area {
            left: -9,
            top: -9,
            right: -8,
            bottom: -8,
        };
        let go = stop.warn(|stop| {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(50));
                presser.store(true, Ordering::SeqCst);
            });
            Ok(overlay::watch(WARNING_TIME, stop, || Some(area), |_, _| {}))
        });
        assert!(go.is_err(), "the action would have run");
        assert!(started.elapsed() < WARNING_TIME, "it waited to the end");
        // The app clears the button for the next task, but that one must ask.
        button.store(false, Ordering::SeqCst);
        assert!(stop.permit(false, || false).is_err());
    }

    #[test]
    fn stop_in_the_last_moment_of_the_warning_counts() {
        let (mut stop, button) = with_button();
        let go = stop.warn(|_| {
            button.store(true, Ordering::SeqCst);
            Ok(Outcome::TimedOut)
        });
        assert!(go.is_err());
    }

    #[test]
    fn stop_beats_a_yes_in_the_dialog() {
        let (mut stop, button) = with_button();
        let answer = stop.permit(true, || {
            button.store(true, Ordering::SeqCst);
            true
        });
        assert!(answer.is_err());
        assert!(stop.ask_next);
    }

    #[test]
    fn a_stop_is_not_lost_with_a_new_button() {
        let (mut stop, button) = with_button();
        button.store(true, Ordering::SeqCst);
        stop.listen_to(Arc::default());
        assert!(stop.permit(false, || false).is_err());
    }

    #[test]
    fn a_no_stops_the_action() {
        assert!(Stop::default().permit(true, || false).is_err());
    }

    #[test]
    fn an_agent_that_asks_itself_is_only_questioned_after_a_stop() {
        let (mut stop, button) = with_button();
        stop.leave_questions_to_agent();
        assert!(stop.permit(true, || panic!("asked twice")).is_ok());
        // Stop was pressed at the PC, not in the agent, so it is asked here.
        button.store(true, Ordering::SeqCst);
        assert!(stop.permit(true, || panic!("stopped")).is_err());
        button.store(false, Ordering::SeqCst);
        stop.stopped();
        assert!(stop.permit(true, || false).is_err());
        assert!(stop.permit(true, || true).is_ok());
        assert!(stop.permit(true, || panic!("asked twice")).is_ok());
    }

    #[test]
    fn typing_a_line_break_needs_approval() {
        let field = control("Edit", "Message");
        let ask = |text| needs_approval(Mode::Do, &field, Action::Type(text), Way::Mouse);
        assert!(!ask("hello"));
        assert!(ask("hello\n") && ask("a\tb"));
    }
}
