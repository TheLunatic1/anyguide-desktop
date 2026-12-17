//! Real keys and mouse clicks. Windows delivers these to whatever is in front,
//! so everything here first checks that it will land in the right window.

use std::fmt;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Shortcuts that only move around, copy or search, as long as the cursor is
/// in the right kind of control. Anything not listed needs approval, because
/// an unknown shortcut might delete, send or close.
const HARMLESS: &[(&str, Effect)] = &[
    ("Tab", Effect::NextControl),
    ("Shift+Tab", Effect::NextControl),
    ("Up", Effect::Moves),
    ("Down", Effect::Moves),
    ("Left", Effect::Moves),
    ("Right", Effect::Moves),
    ("Home", Effect::Moves),
    ("End", Effect::Moves),
    ("PageUp", Effect::Moves),
    ("PageDown", Effect::Moves),
    ("Ctrl+Home", Effect::Moves),
    ("Ctrl+End", Effect::Moves),
    ("Ctrl+A", Effect::Moves),
    ("Ctrl+Tab", Effect::Elsewhere),
    ("Ctrl+Shift+Tab", Effect::Elsewhere),
    ("Ctrl+F", Effect::Elsewhere),
    ("Ctrl+C", Effect::Copies),
];

/// What a harmless shortcut does, which decides where it really is harmless.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Effect {
    /// Moves the cursor or the selection inside the control.
    Moves,
    /// Moves to the next control. In a document it writes a tab instead.
    NextControl,
    /// Switches tabs or opens the search box.
    Elsewhere,
    /// Copies what is selected. With nothing selected, a terminal takes it as
    /// "stop the running program".
    Copies,
}

/// Where moving around only moves: text, lists, trees, tables, menus and tabs.
const TEXTS: &[&str] = &["Document", "Edit"];
const LISTS: &[&str] = &[
    "DataGrid", "DataItem", "List", "ListItem", "Menu", "MenuBar", "MenuItem", "TabItem", "Table",
    "Tree", "TreeItem",
];

/// Controls that keys leave alone, apart from the ones that change them.
const SIMPLE: &[&str] = &["Button", "CheckBox", "Hyperlink", "SplitButton"];

/// Where an arrow key sets a value: the next option, volume, amount or choice.
const VALUES: &[&str] = &["ComboBox", "RadioButton", "Slider", "Spinner"];

/// Here every key is a command. Most terminals are caught by what has the
/// cursor, see `Focus`; this is for the ones that say they are plain text.
const TERMINALS: &[&str] = &[
    "alacritty.exe",
    "cmd.exe",
    "conhost.exe",
    "mintty.exe",
    "openconsole.exe",
    "powershell.exe",
    "pwsh.exe",
    "wezterm-gui.exe",
    "windowsterminal.exe",
    "wsl.exe",
];

/// The control that has the cursor, which is what a key really acts on.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Focus {
    pub kind: String,
    /// What it is part of: the box of a combo box is an Edit of its own.
    pub parent: String,
    pub has_selected_text: bool,
}

const NAMED_KEYS: &[(&str, VIRTUAL_KEY)] = &[
    ("Tab", VK_TAB),
    ("Enter", VK_RETURN),
    ("Esc", VK_ESCAPE),
    ("Space", VK_SPACE),
    ("Backspace", VK_BACK),
    ("Delete", VK_DELETE),
    ("Insert", VK_INSERT),
    ("Home", VK_HOME),
    ("End", VK_END),
    ("PageUp", VK_PRIOR),
    ("PageDown", VK_NEXT),
    ("Up", VK_UP),
    ("Down", VK_DOWN),
    ("Left", VK_LEFT),
    ("Right", VK_RIGHT),
    ("Plus", VK_OEM_PLUS),
    ("Minus", VK_OEM_MINUS),
];

/// One key, perhaps with modifiers, such as Ctrl+S.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Keys {
    /// In a fixed order, so the same shortcut always has the same name.
    modifiers: Vec<(&'static str, VIRTUAL_KEY)>,
    name: String,
    key: VIRTUAL_KEY,
}

impl Keys {
    pub fn parse(text: &str) -> Result<Self> {
        let mut parts: Vec<String> = text.split('+').map(|p| p.trim().to_lowercase()).collect();
        let last = parts.pop().unwrap_or_default();
        let Some((name, key)) = key_named(&last) else {
            bail!("\"{text}\" is not a key AnyGuide knows; write it like Ctrl+S, Tab or Ctrl+Plus");
        };
        let mut held = [false; 4];
        for part in &parts {
            let index = match part.as_str() {
                "ctrl" | "control" => 0,
                "alt" => 1,
                "shift" => 2,
                "win" | "windows" => 3,
                _ => bail!("\"{part}\" cannot be held down; use Ctrl, Alt, Shift or Win"),
            };
            held[index] = true;
        }
        let all = [
            ("Ctrl", VK_CONTROL),
            ("Alt", VK_MENU),
            ("Shift", VK_SHIFT),
            ("Win", VK_LWIN),
        ];
        let modifiers = all.into_iter().zip(held).filter(|(_, h)| *h);
        Ok(Self {
            modifiers: modifiers.map(|(m, _)| m).collect(),
            name,
            key,
        })
    }

    /// Whether these keys can be pressed without asking. `focus` is the
    /// control with the cursor, or nothing if the app does not say; then the
    /// answer is no, as it is for anything that draws itself, such as a game
    /// or most terminals.
    pub fn harmless_in(&self, program: &str, focus: Option<&Focus>) -> bool {
        let name = self.to_string();
        let Some((_, effect)) = HARMLESS.iter().find(|(keys, _)| *keys == name) else {
            return false;
        };
        let Some(focus) = focus else {
            return false;
        };
        if TERMINALS.contains(&program) {
            return false;
        }
        let kind = focus.kind.as_str();
        // An arrow key in the text box of a combo box picks the next choice.
        let text = TEXTS.contains(&kind) && !VALUES.contains(&focus.parent.as_str());
        let list = LISTS.contains(&kind);
        let simple = SIMPLE.contains(&kind);
        match effect {
            Effect::Moves => text || list,
            Effect::NextControl => {
                kind != "Document" && (text || list || simple || VALUES.contains(&kind))
            }
            Effect::Elsewhere => text || list || simple,
            Effect::Copies => list || (text && focus.has_selected_text),
        }
    }

    /// Anything else could change or copy what is in a password field.
    pub fn safe_in_password_field(&self) -> bool {
        ["Tab", "Shift+Tab", "Esc"].contains(&self.to_string().as_str())
    }
}

impl fmt::Display for Keys {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for (name, _) in &self.modifiers {
            write!(f, "{name}+")?;
        }
        f.write_str(&self.name)
    }
}

/// Finds a key by its lowercase name.
fn key_named(name: &str) -> Option<(String, VIRTUAL_KEY)> {
    let name = match name {
        "escape" => "esc",
        "return" => "enter",
        "del" => "delete",
        other => other,
    };
    if let Some((n, key)) = NAMED_KEYS.iter().find(|(n, _)| n.to_lowercase() == name) {
        return Some((n.to_string(), *key));
    }
    if let [letter] = name.as_bytes()
        && letter.is_ascii_alphanumeric()
    {
        // Letter and digit keys use their capital ASCII code.
        let letter = letter.to_ascii_uppercase();
        return Some((char::from(letter).to_string(), VIRTUAL_KEY(letter.into())));
    }
    let number: u16 = name.strip_prefix('f')?.parse().ok()?;
    (1..=24)
        .contains(&number)
        .then(|| (format!("F{number}"), VIRTUAL_KEY(VK_F1.0 + number - 1)))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mouse {
    Click,
    DoubleClick,
    RightClick,
    /// Notches down, or up if negative.
    Wheel(i32),
    /// Notches right, or left if negative.
    SideWheel(i32),
}

/// The window itself, or the dialog it has open, which gets its keys. Dialogs
/// of another program, such as a Windows sign-in, do not count.
pub fn active_part(window: HWND) -> HWND {
    let popup = unsafe { GetLastActivePopup(window) };
    if process_of(popup) == process_of(window) {
        popup
    } else {
        window
    }
}

fn process_of(window: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

/// Windows may refuse this. Returns whether the window really is in front.
pub fn bring_to_front(window: HWND) -> bool {
    if is_in_front(window) {
        return true;
    }
    unsafe {
        if IsIconic(window).as_bool() {
            let _ = ShowWindow(window, SW_RESTORE);
        }
        let _ = SetForegroundWindow(window);
    }
    let started = Instant::now();
    while !is_in_front(window) {
        if started.elapsed() > Duration::from_millis(500) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

fn is_in_front(window: HWND) -> bool {
    unsafe { GetForegroundWindow() == window }
}

/// Refuses unless keys would reach this window exactly as intended.
fn check_keyboard(window: HWND) -> Result<()> {
    if !is_in_front(window) {
        bail!("that window is not in front, so no keys were sent; ask the person to click on it");
    }
    check_modifiers()
}

/// A key the person is holding would turn Tab into Ctrl+Tab, and so on.
fn check_modifiers() -> Result<()> {
    let held = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
        .iter()
        .any(|key| unsafe { GetAsyncKeyState(key.0 as i32) < 0 });
    if held {
        bail!("the person is holding Ctrl, Alt, Shift or Win; try again in a moment");
    }
    Ok(())
}

pub fn press_keys(window: HWND, keys: &Keys) -> Result<()> {
    check_keyboard(window)?;
    let mut order: Vec<VIRTUAL_KEY> = keys.modifiers.iter().map(|(_, key)| *key).collect();
    order.push(keys.key);
    let down = order.iter().map(|key| key_event(*key, false));
    let up = order.iter().rev().map(|key| key_event(*key, true));
    // One call, so the person's own typing cannot land in between.
    send(&down.chain(up).collect::<Vec<_>>())
}

/// Types in small pieces and stops as soon as `check` fails, so a long text
/// does not spill into another window or field.
pub fn type_text(window: HWND, text: &str, mut check: impl FnMut() -> Result<()>) -> Result<()> {
    let characters: Vec<char> = text.chars().filter(|c| *c != '\r').collect();
    for piece in characters.chunks(20) {
        check_keyboard(window)?;
        check()?;
        let mut events = Vec::new();
        for c in piece {
            if *c == '\n' {
                events.extend([key_event(VK_RETURN, false), key_event(VK_RETURN, true)]);
                continue;
            }
            for unit in c.encode_utf16(&mut [0; 2]) {
                for up in [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP] {
                    events.push(keyboard(VIRTUAL_KEY(0), *unit, KEYEVENTF_UNICODE | up));
                }
            }
        }
        send(&events)?;
        std::thread::sleep(Duration::from_millis(30));
    }
    Ok(())
}

/// Whether a click there would reach this very window.
pub fn is_on_top(window: HWND, x: i32, y: i32) -> bool {
    unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) == window }
}

pub fn mouse(window: HWND, x: i32, y: i32, action: Mouse) -> Result<()> {
    check_modifiers()?;
    // Another window may be on top, even when this one is in front.
    let part = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    let owner = unsafe { GetAncestor(part, GA_ROOTOWNER) };
    if part != window && owner != window {
        bail!("something else covers that spot, so nothing was clicked; ask the person to move it");
    }
    let (mut main, mut other) = (
        (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
    );
    // Left-handed people can swap the buttons.
    if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 {
        std::mem::swap(&mut main, &mut other);
    }
    let notch = WHEEL_DELTA as i32;
    let steps = match action {
        Mouse::Click => vec![(main.0, 0), (main.1, 0)],
        Mouse::DoubleClick => vec![(main.0, 0), (main.1, 0), (main.0, 0), (main.1, 0)],
        Mouse::RightClick => vec![(other.0, 0), (other.1, 0)],
        Mouse::Wheel(notches) => vec![(MOUSEEVENTF_WHEEL, -notches * notch)],
        Mouse::SideWheel(notches) => vec![(MOUSEEVENTF_HWHEEL, notches * notch)],
    };
    // Moving is part of the same call, so the person cannot shift the click.
    let mut events = vec![move_to(x, y)];
    events.extend(steps.into_iter().map(|(flags, data)| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                mouseData: data as u32,
                ..Default::default()
            },
        },
    }));
    send(&events)
}

fn move_to(x: i32, y: i32) -> INPUT {
    // Windows wants the position as a share of 65536 across all monitors.
    let share = |position: i32, start, size| unsafe {
        let size = GetSystemMetrics(size).max(1) as i64;
        let offset = (position - GetSystemMetrics(start)) as i64;
        ((offset * 65536 + size - 1) / size) as i32
    };
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: share(x, SM_XVIRTUALSCREEN, SM_CXVIRTUALSCREEN),
                dy: share(y, SM_YVIRTUALSCREEN, SM_CYVIRTUALSCREEN),
                dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                ..Default::default()
            },
        },
    }
}

fn key_event(key: VIRTUAL_KEY, up: bool) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    // Without this they count as number pad keys.
    let extended = [
        VK_INSERT, VK_DELETE, VK_HOME, VK_END, VK_PRIOR, VK_NEXT, VK_UP, VK_DOWN, VK_LEFT,
        VK_RIGHT, VK_LWIN,
    ];
    if extended.contains(&key) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    let scan = unsafe { MapVirtualKeyW(key.0.into(), MAPVK_VK_TO_VSC) };
    keyboard(key, scan as u16, flags)
}

fn keyboard(key: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                wScan: scan,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

fn send(events: &[INPUT]) -> Result<()> {
    let sent = unsafe { SendInput(events, size_of::<INPUT>() as i32) };
    if sent as usize != events.len() {
        bail!("Windows blocked the input; the app may be running as administrator");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(text: &str) -> String {
        Keys::parse(text).unwrap().to_string()
    }

    #[test]
    fn one_shortcut_has_one_name() {
        assert_eq!(name("shift + CTRL+tab"), "Ctrl+Shift+Tab");
        assert_eq!(name("control+s"), "Ctrl+S");
        assert_eq!(name("escape"), "Esc");
        assert_eq!(name("ALT+f4"), "Alt+F4");
        assert_eq!(name("ctrl+ctrl+c"), "Ctrl+C");
    }

    #[test]
    fn unknown_keys_are_refused() {
        for text in ["", "Ctrl", "Ctrl++", "F25", "F0", "S+Ctrl", "hello", "ক"] {
            assert!(Keys::parse(text).is_err(), "{text} should be refused");
        }
    }

    #[test]
    fn every_harmless_shortcut_can_be_typed() {
        for (text, _) in HARMLESS {
            assert_eq!(name(text), *text);
        }
    }

    fn focus(kind: &str) -> Focus {
        Focus {
            kind: kind.into(),
            parent: "Pane".into(),
            has_selected_text: false,
        }
    }

    fn harmless(keys: &str, focus: &Focus) -> bool {
        let keys = Keys::parse(keys).unwrap();
        keys.harmless_in("demo.exe", Some(focus))
    }

    #[test]
    fn only_listed_keys_are_harmless() {
        let field = focus("Edit");
        for text in ["Tab", "down", "Ctrl+F", "ctrl+a"] {
            assert!(harmless(text, &field), "{text} should be free");
        }
        for text in [
            "Enter",
            "Space",
            "Esc",
            "Delete",
            "Shift+Delete",
            "Alt+F4",
            "Ctrl+S",
            "Ctrl+V",
            "Win+R",
            "Win+Tab",
            "Alt+Tab",
            "Ctrl+Alt+C",
            "A",
        ] {
            for kind in ["Edit", "ListItem", "Button"] {
                assert!(!harmless(text, &focus(kind)), "{text} should need approval");
            }
        }
    }

    #[test]
    fn keys_that_would_change_a_value_need_approval() {
        for kind in ["RadioButton", "Slider", "Spinner", "ComboBox"] {
            for keys in ["Up", "Down", "Left", "Right", "Home", "End", "PageDown"] {
                assert!(!harmless(keys, &focus(kind)), "{keys} on {kind}");
            }
            // Leaving it changes nothing.
            assert!(harmless("Tab", &focus(kind)), "{kind}");
        }
        let mut box_of_combo = focus("Edit");
        box_of_combo.parent = "ComboBox".into();
        assert!(!harmless("Down", &box_of_combo));
        let mut box_of_spinner = focus("Edit");
        box_of_spinner.parent = "Spinner".into();
        assert!(!harmless("Up", &box_of_spinner));
    }

    #[test]
    fn arrows_from_a_button_may_land_on_an_option() {
        // In a dialog the arrow keys walk on to the next control, and
        // arriving at a radio button selects it.
        for kind in ["Button", "CheckBox", "Group"] {
            assert!(!harmless("Down", &focus(kind)), "{kind}");
        }
    }

    #[test]
    fn unknown_focus_needs_approval() {
        for (keys, _) in HARMLESS {
            let keys = Keys::parse(keys).unwrap();
            assert!(!keys.harmless_in("demo.exe", None), "{keys}");
            // What games, canvases and most terminals report.
            for kind in ["Pane", "Custom", "Window", "Text", "Group", ""] {
                let drawn = focus(kind);
                assert!(!keys.harmless_in("demo.exe", Some(&drawn)), "{keys} {kind}");
            }
        }
    }

    #[test]
    fn tab_in_a_document_writes_a_tab() {
        assert!(!harmless("Tab", &focus("Document")));
        assert!(harmless("Down", &focus("Document")));
        assert!(harmless("Ctrl+Tab", &focus("Document")));
    }

    #[test]
    fn copying_is_free_only_with_something_selected() {
        // With nothing selected, Ctrl+C stops the program in any terminal,
        // whatever it is called and wherever it is embedded.
        let mut text = focus("Document");
        assert!(!harmless("Ctrl+C", &text));
        text.has_selected_text = true;
        assert!(harmless("Ctrl+C", &text));
        assert!(harmless("Ctrl+C", &focus("ListItem")));
        assert!(!harmless("Ctrl+C", &focus("Button")));
    }

    #[test]
    fn nothing_is_harmless_in_a_known_terminal() {
        let mut text = focus("Document");
        text.has_selected_text = true;
        for program in [
            "windowsterminal.exe",
            "wsl.exe",
            "mintty.exe",
            "alacritty.exe",
        ] {
            for (keys, _) in HARMLESS {
                let keys = Keys::parse(keys).unwrap();
                assert!(
                    !keys.harmless_in(program, Some(&text)),
                    "{keys} in {program}"
                );
            }
        }
    }

    #[test]
    fn password_fields_can_only_be_left() {
        let safe = |text| Keys::parse(text).unwrap().safe_in_password_field();
        assert!(safe("Tab") && safe("Esc"));
        assert!(!safe("A") && !safe("Ctrl+V") && !safe("Ctrl+C") && !safe("Enter"));
    }

    #[test]
    fn keys_for_a_window_behind_are_refused() {
        // No window has this handle, so it can never be in front.
        let nowhere = HWND(1 as _);
        assert!(press_keys(nowhere, &Keys::parse("Tab").unwrap()).is_err());
        assert!(type_text(nowhere, "hello", || Ok(())).is_err());
        assert!(mouse(nowhere, 0, 0, Mouse::Click).is_err());
    }
}
