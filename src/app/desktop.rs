//! What the window needs from Windows itself: the global shortcut, the tray
//! icon, a single running copy, and a status strip that never takes the focus.
//!
//! All of it lives on one thread with one hidden window.

use std::cell::OnceCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicIsize, Ordering};

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use windows::Globalization::DateTimeFormatting::DateTimeFormatter;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
    ReleaseCapture, VIRTUAL_KEY, VK_F1, VK_F12,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::config::is_preview;

/// Other copies find this one by the class of its hidden window.
fn class() -> PCWSTR {
    match is_preview() {
        true => w!("AnyGuidePreview"),
        false => w!("AnyGuideDesktop"),
    }
}

const TRAY: u32 = WM_APP;
const OPEN: u32 = WM_APP + 1;
const SHOW_STRIP: u32 = WM_APP + 2;
const HIDE_STRIP: u32 = WM_APP + 3;
const MENU_OPEN: i32 = 1;
const MENU_QUIT: i32 = 2;

/// The size of the strip before display scaling.
pub const STRIP: (i32, i32) = (500, 230);
/// Space between the strip and the edges of the screen.
const MARGIN: i32 = 16;

const CTRL_SHIFT: HOT_KEY_MODIFIERS = HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_SHIFT.0);
const CTRL_ALT: HOT_KEY_MODIFIERS = HOT_KEY_MODIFIERS(MOD_CONTROL.0 | MOD_ALT.0);

/// F1 already means help. Letters with Ctrl+Alt are avoided because many
/// keyboards use them to type characters.
const HOTKEYS: &[(HOT_KEY_MODIFIERS, VIRTUAL_KEY, &str)] = &[
    (CTRL_SHIFT, VK_F1, "Ctrl + Shift + F1"),
    (CTRL_ALT, VK_F1, "Ctrl + Alt + F1"),
    (CTRL_SHIFT, VK_F12, "Ctrl + Shift + F12"),
];

#[derive(Clone, Copy)]
pub enum Signal {
    Ready {
        hotkey: Option<&'static str>,
        tray: bool,
    },
    Hotkey,
    Open,
    Quit,
}

/// The hidden window, for the threads that send it messages.
static HIDDEN: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    static SIGNALS: OnceCell<UnboundedSender<Signal>> = const { OnceCell::new() };
}

/// A time in the person's own format, with the date if it is not today. Times
/// are in seconds since 1970.
pub fn local_time(time: u64, now: u64) -> String {
    let write = |seconds: u64, what: &DateTimeFormatter| {
        // Windows counts in 100 nanoseconds since 1601.
        let ticks = (seconds as i64 + 11_644_473_600) * 10_000_000;
        what.Format(windows::Foundation::DateTime {
            universal_time: ticks,
        })
    };
    let text = || {
        let clock = write(time, &DateTimeFormatter::ShortTime()?)?.to_string_lossy();
        let day = DateTimeFormatter::ShortDate()?;
        let (its, today) = (
            write(time, &day)?.to_string_lossy(),
            write(now, &day)?.to_string_lossy(),
        );
        windows::core::Result::Ok(match its == today {
            true => clock,
            false => format!("{clock} on {its}"),
        })
    };
    // Windows adds invisible marks for the direction of writing.
    let text: windows::core::Result<String> = text();
    text.unwrap_or_else(|_| "later".into())
        .replace(['\u{200e}', '\u{200f}'], "")
}

/// Brings up the copy that is already running, if there is one.
pub fn wake_running_copy() -> bool {
    if is_preview() {
        return false;
    }
    unsafe {
        let Ok(hidden) = FindWindowW(class(), None) else {
            return false;
        };
        let mut pid = 0;
        GetWindowThreadProcessId(hidden, Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
        PostMessageW(Some(hidden), OPEN, WPARAM(0), LPARAM(0)).is_ok()
    }
}

pub fn signals() -> UnboundedReceiver<Signal> {
    let (sender, receiver) = unbounded();
    std::thread::spawn(move || listen(sender));
    receiver
}

/// The strip appears near the bottom of the screen that `main` is on.
pub fn show_strip(strip: isize, main: isize) {
    tell(SHOW_STRIP, strip, main);
}

pub fn hide_strip(strip: isize) {
    tell(HIDE_STRIP, strip, 0);
}

fn hidden() -> HWND {
    HWND(HIDDEN.load(Ordering::Acquire) as _)
}

fn tell(message: u32, strip: isize, main: isize) {
    let (w, l) = (WPARAM(strip as usize), LPARAM(main));
    unsafe {
        let _ = PostMessageW(Some(hidden()), message, w, l);
    }
}

/// Allowed because the person just used our shortcut, tray icon or window.
pub fn focus(window: isize) {
    unsafe {
        let _ = SetForegroundWindow(HWND(window as _));
    }
}

/// Shows or hides a window of ours.
pub fn show(window: isize, visible: bool) {
    let how = if visible { SW_SHOWNORMAL } else { SW_HIDE };
    unsafe {
        let _ = ShowWindow(HWND(window as _), how);
    }
}

/// Moves a window with the mouse, as its title bar would.
pub fn drag(window: isize) {
    unsafe {
        let _ = ReleaseCapture();
        let caption = WPARAM(HTCAPTION as usize);
        SendMessageW(
            HWND(window as _),
            WM_NCLBUTTONDOWN,
            Some(caption),
            Some(LPARAM(0)),
        );
    }
}

/// Otherwise a dead icon stays in the tray until the mouse passes over it.
pub fn remove_tray_icon() {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &tray_data(hidden()));
    }
}

fn listen(sender: UnboundedSender<Signal>) {
    let Ok(hidden) = hidden_window() else {
        let (hotkey, tray) = (None, false);
        let _ = sender.unbounded_send(Signal::Ready { hotkey, tray });
        return;
    };
    HIDDEN.store(hidden.0 as isize, Ordering::Release);
    let _ = sender.unbounded_send(Signal::Ready {
        hotkey: (!is_preview()).then(|| register_hotkey(hidden)).flatten(),
        tray: !is_preview() && add_tray_icon(hidden),
    });
    SIGNALS.with(|s| s.set(sender).ok());

    let mut message = MSG::default();
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
}

fn hidden_window() -> windows::core::Result<HWND> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: class(),
            ..Default::default()
        });
        let (style, title) = (WS_EX_TOOLWINDOW, w!("AnyGuide"));
        let app = Some(instance);
        CreateWindowExW(
            style,
            class(),
            title,
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            app,
            None,
        )
    }
}

/// Takes the first shortcut that no other app has.
fn register_hotkey(hidden: HWND) -> Option<&'static str> {
    HOTKEYS.iter().find_map(|(modifiers, key, name)| {
        let modifiers = *modifiers | MOD_NOREPEAT;
        let taken = unsafe { RegisterHotKey(Some(hidden), 1, modifiers, key.0 as u32) }.is_err();
        (!taken).then_some(*name)
    })
}

fn tray_data(hidden: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hidden,
        uID: 1,
        ..Default::default()
    }
}

/// The app's icon from the program file, at the given size. The caller
/// destroys it.
fn mark_icon(side: i32) -> Option<HICON> {
    let side = side.max(16);
    let module = unsafe { GetModuleHandleW(None) }.ok()?;
    // The build script stores the icon under number 1.
    let icon = unsafe {
        LoadImageW(
            Some(module.into()),
            PCWSTR(1 as _),
            IMAGE_ICON,
            side,
            side,
            LR_DEFAULTCOLOR,
        )
    }
    .ok()?;
    Some(HICON(icon.0))
}

/// Puts the mark on a window's title bar and taskbar button. The icons stay
/// for as long as the program runs.
pub fn set_icon(window: isize) {
    let hwnd = HWND(window as _);
    for (kind, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
        let Some(icon) = mark_icon(unsafe { GetSystemMetrics(metric) }) else {
            continue;
        };
        unsafe {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(kind as usize)),
                Some(LPARAM(icon.0 as isize)),
            );
        }
    }
}

fn add_tray_icon(hidden: HWND) -> bool {
    let side = unsafe { GetSystemMetrics(SM_CXSMICON) };
    let mut data = tray_data(hidden);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = TRAY;
    for (to, from) in data.szTip.iter_mut().zip("AnyGuide".encode_utf16()) {
        *to = from;
    }
    let Some(icon) = mark_icon(side) else {
        return false;
    };
    unsafe {
        data.hIcon = icon;
        let added = Shell_NotifyIconW(NIM_ADD, &data).as_bool();
        // The tray keeps its own copy.
        let _ = DestroyIcon(icon);
        added
    }
}

extern "system" fn window_proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();
    let taskbar_created =
        *TASKBAR_CREATED.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
    let strip = HWND(w.0 as _);
    match message {
        WM_HOTKEY => send(Signal::Hotkey),
        OPEN => send(Signal::Open),
        TRAY => match l.0 as u32 {
            WM_LBUTTONUP => send(Signal::Open),
            WM_RBUTTONUP => tray_menu(hwnd),
            _ => {}
        },
        SHOW_STRIP => {
            place_strip(strip, HWND(l.0 as _));
            unsafe { SetTimer(Some(hwnd), w.0, 200, None) };
        }
        HIDE_STRIP => unsafe {
            let _ = KillTimer(Some(hwnd), w.0);
            let _ = ShowWindow(strip, SW_HIDE);
        },
        WM_TIMER => keep_clear(strip),
        // Explorer restarted and forgot every tray icon.
        m if m == taskbar_created => {
            add_tray_icon(hwnd);
        }
        _ => return unsafe { DefWindowProcW(hwnd, message, w, l) },
    }
    LRESULT(0)
}

fn send(signal: Signal) {
    SIGNALS.with(|s| {
        if let Some(sender) = s.get() {
            let _ = sender.unbounded_send(signal);
        }
    });
}

fn tray_menu(hidden: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN as usize, w!("Open AnyGuide"));
        let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT as usize, w!("Quit"));
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // Without this the menu stays open when the person clicks elsewhere.
        let _ = SetForegroundWindow(hidden);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let chosen = TrackPopupMenu(menu, flags, at.x, at.y, None, hidden, None).0;
        let _ = DestroyMenu(menu);
        match chosen {
            MENU_OPEN => send(Signal::Open),
            MENU_QUIT => send(Signal::Quit),
            _ => {}
        }
    }
}

fn place_strip(strip: HWND, main: HWND) {
    let scale = unsafe { GetDpiForWindow(main) }.max(96) as i32;
    let (width, height) = (STRIP.0 * scale / 96, STRIP.1 * scale / 96);
    let [first, ..] = corners(work_area(main), width, height, MARGIN * scale / 96);
    let show = SWP_NOACTIVATE | SWP_SHOWWINDOW;
    unsafe {
        let style = GetWindowLongPtrW(strip, GWL_EXSTYLE);
        let never_focus = (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW).0 as isize;
        SetWindowLongPtrW(strip, GWL_EXSTYLE, style | never_focus);
        let top = Some(HWND_TOPMOST);
        let _ = SetWindowPos(strip, top, first.left, first.top, width, height, show);
    }
}

/// Moves the strip to another corner if it covers the control being pointed at.
fn keep_clear(strip: HWND) {
    let (Some(glow), Some(now)) = (glow_area(), area_of(strip)) else {
        return;
    };
    let margin = MARGIN * unsafe { GetDpiForWindow(strip) }.max(96) as i32 / 96;
    let (width, height) = (now.right - now.left, now.bottom - now.top);
    let best = clearest(corners(work_area(strip), width, height, margin), glow);
    // No corner is better when the glow surrounds most of the screen.
    if overlap(best, glow) < overlap(now, glow) {
        let keep = SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER;
        unsafe {
            let _ = SetWindowPos(strip, None, best.left, best.top, 0, 0, keep);
        }
    }
}

/// The glow is the only window of ours that is always on top and lets clicks
/// pass through it.
fn glow_area() -> Option<RECT> {
    extern "system" fn check(hwnd: HWND, found: LPARAM) -> windows::core::BOOL {
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let wanted = (WS_EX_TRANSPARENT | WS_EX_TOPMOST).0;
            if pid == std::process::id()
                && style & wanted == wanted
                && IsWindowVisible(hwnd).as_bool()
            {
                *(found.0 as *mut Option<RECT>) = area_of(hwnd);
                return false.into();
            }
        }
        true.into()
    }
    let mut found: Option<RECT> = None;
    unsafe {
        // Stopping early is reported as an error.
        let _ = EnumWindows(Some(check), LPARAM(&raw mut found as isize));
    }
    found
}

fn area_of(window: HWND) -> Option<RECT> {
    let mut area = RECT::default();
    unsafe { GetWindowRect(window, &mut area) }.ok()?;
    Some(area)
}

/// The screen without the taskbar.
fn work_area(window: HWND) -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(monitor, &mut info);
    }
    info.rcWork
}

/// Bottom right first: the least used part of most apps.
fn corners(work: RECT, width: i32, height: i32, margin: i32) -> [RECT; 4] {
    let left = work.left + margin;
    let right = work.right - margin - width;
    let top = work.top + margin;
    let bottom = work.bottom - margin - height;
    [(right, bottom), (left, bottom), (right, top), (left, top)].map(|(x, y)| RECT {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
    })
}

fn clearest(corners: [RECT; 4], glow: RECT) -> RECT {
    let best = corners.into_iter().min_by_key(|c| overlap(*c, glow));
    best.expect("there are four corners")
}

/// How many pixels two areas share.
fn overlap(a: RECT, b: RECT) -> i64 {
    let width = a.right.min(b.right) - a.left.max(b.left);
    let height = a.bottom.min(b.bottom) - a.top.max(b.top);
    width.max(0) as i64 * height.max(0) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn the_strip_starts_bottom_right_inside_the_screen() {
        let [first, ..] = corners(area(0, 0, 1920, 1040), 440, 250, 16);
        assert_eq!(first, area(1464, 774, 1904, 1024));
    }

    #[test]
    fn the_strip_moves_away_from_the_glow() {
        let all = corners(area(0, 0, 1920, 1040), 440, 250, 16);
        let save_button = area(1700, 960, 1800, 1000);
        assert_eq!(clearest(all, save_button), all[1]);
        let status_bar = area(0, 900, 1920, 1040);
        assert_eq!(clearest(all, status_bar), all[2]);
    }

    #[test]
    fn areas_that_only_touch_do_not_overlap() {
        assert_eq!(overlap(area(0, 0, 10, 10), area(10, 0, 20, 10)), 0);
        assert_eq!(overlap(area(0, 0, 10, 10), area(5, 5, 20, 20)), 25);
    }
}
