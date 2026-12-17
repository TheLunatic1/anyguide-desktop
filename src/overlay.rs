//! The glow: a see-through window around a control that lets clicks pass.

use std::sync::Once;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_ESCAPE, VK_LBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::act::Stop;

const CLASS: PCWSTR = w!("AnyGuideOverlay");
// Colours are 0x00BBGGRR.
/// Painted wherever the overlay should be invisible.
const CLEAR: COLORREF = COLORREF(0x00FF00FF);
const AMBER: COLORREF = COLORREF(0x0000B4FF);
const INK: COLORREF = COLORREF(0x00201810);

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    /// Width and height.
    pub fn size(self) -> (i32, i32) {
        (self.right - self.left, self.bottom - self.top)
    }

    pub fn centre(self) -> (i32, i32) {
        ((self.left + self.right) / 2, (self.top + self.bottom) / 2)
    }

    fn grow(self, by: i32) -> Self {
        Self {
            left: self.left - by,
            top: self.top - by,
            right: self.right + by,
            bottom: self.bottom + by,
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    /// The same area measured from another area's corner.
    pub fn relative_to(self, origin: Self) -> Self {
        Self {
            left: self.left - origin.left,
            top: self.top - origin.top,
            right: self.right - origin.left,
            bottom: self.bottom - origin.top,
        }
    }

    /// The opposite: an area measured from another's corner, back on screen.
    pub fn placed_in(self, origin: Self) -> Self {
        Self {
            left: self.left + origin.left,
            top: self.top + origin.top,
            right: self.right + origin.left,
            bottom: self.bottom + origin.top,
        }
    }

    fn rect(self) -> RECT {
        RECT {
            left: self.left,
            top: self.top,
            right: self.right,
            bottom: self.bottom,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Outcome {
    Clicked,
    Dismissed,
    Gone,
    TimedOut,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Clicked => "clicked: the person clicked the highlighted control",
            Self::Dismissed => "dismissed: the person pressed Esc or Stop",
            Self::Gone => "gone: the control disappeared before a click was seen",
            Self::TimedOut => "timed out: the control was not clicked",
        }
    }
}

/// Glows around an area and follows it. See `watch` for when it ends.
pub fn glow(
    text: &str,
    timeout: Duration,
    stop: &Stop,
    mut locate: impl FnMut() -> Option<Area>,
) -> Result<Outcome> {
    let Some(target) = locate() else {
        return Ok(Outcome::Gone);
    };
    let overlay = Overlay::new()?;
    overlay.pulse(Duration::ZERO);
    overlay.draw(target, text);
    Ok(watch(timeout, stop, locate, |elapsed, moved| {
        overlay.pump();
        overlay.pulse(elapsed);
        if let Some(target) = moved {
            overlay.draw(target, text);
        }
    }))
}

/// Waits until the area is clicked, Esc or Stop is pressed, it vanishes, or
/// time is up. `locate` is asked repeatedly, so the glow follows a moving
/// window, and `show` gets the new place when it changed.
pub fn watch(
    timeout: Duration,
    stop: &Stop,
    mut locate: impl FnMut() -> Option<Area>,
    mut show: impl FnMut(Duration, Option<Area>),
) -> Outcome {
    let Some(mut target) = locate() else {
        return Outcome::Gone;
    };
    // Forget an Esc from before the glow appeared.
    was_pressed(VK_ESCAPE);
    let started = Instant::now();
    let mut located = Instant::now();
    let mut was_down = is_down(VK_LBUTTON);
    while started.elapsed() < timeout {
        let down = is_down(VK_LBUTTON);
        if down && !was_down && cursor().is_some_and(|p| target.contains(p.x, p.y)) {
            return Outcome::Clicked;
        }
        was_down = down;
        if esc_pressed() || stop.requested() {
            return Outcome::Dismissed;
        }
        let mut moved = None;
        if located.elapsed() > Duration::from_millis(150) {
            let Some(now) = locate() else {
                return Outcome::Gone;
            };
            if now != target {
                target = now;
                moved = Some(now);
            }
            located = Instant::now();
        }
        show(started.elapsed(), moved);
        std::thread::sleep(Duration::from_millis(15));
    }
    Outcome::TimedOut
}

struct Overlay(HWND);

impl Overlay {
    fn new() -> Result<Self> {
        static REGISTER: Once = Once::new();
        let style =
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            REGISTER.call_once(|| {
                RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(window_proc),
                    hInstance: instance,
                    lpszClassName: CLASS,
                    ..Default::default()
                });
            });
            let title = w!("AnyGuide");
            let hwnd = CreateWindowExW(
                style,
                CLASS,
                title,
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )
            .context("the glow could not be shown")?;
            Ok(Self(hwnd))
        }
    }

    fn draw(&self, target: Area, text: &str) {
        let monitor = monitor_around(target);
        unsafe {
            // Move there first, so the size matches that monitor's scaling.
            self.place(target);
            let dpi = GetDpiForWindow(self.0).max(96) as i32;
            let px = |v: i32| v * dpi / 96;

            let dc = GetDC(Some(self.0));
            let font = CreateFontW(
                -px(18),
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                NONANTIALIASED_QUALITY,
                0,
                w!("Segoe UI"),
            );
            let old_font = SelectObject(dc, font.into());
            let mut wide: Vec<u16> = text.encode_utf16().collect();
            let mut size = RECT {
                right: px(340),
                ..Default::default()
            };
            let layout = DT_WORDBREAK | DT_NOPREFIX;
            DrawTextW(dc, &mut wide, &mut size, layout | DT_CALCRECT);

            let pad = px(12);
            let ring = target.grow(px(6));
            let bubble = place_bubble(
                ring,
                size.right + pad * 2,
                size.bottom + pad * 2,
                px(6),
                monitor,
            );
            let frame = ring.union(bubble).grow(px(4));
            self.place(frame);

            let clear = CreateSolidBrush(CLEAR);
            let amber = CreateSolidBrush(AMBER);
            let pen = CreatePen(PS_SOLID, px(5), AMBER);
            FillRect(dc, &frame.relative_to(frame).rect(), clear);
            let old_pen = SelectObject(dc, pen.into());
            let old_brush = SelectObject(dc, clear.into());
            round_box(dc, ring.relative_to(frame), px(14));
            SelectObject(dc, amber.into());
            round_box(dc, bubble.relative_to(frame), px(14));

            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, INK);
            let mut inner = bubble.relative_to(frame).grow(-pad).rect();
            DrawTextW(dc, &mut wide, &mut inner, layout);

            SelectObject(dc, old_brush);
            SelectObject(dc, old_pen);
            SelectObject(dc, old_font);
            let _ = DeleteObject(font.into());
            let _ = DeleteObject(pen.into());
            let _ = DeleteObject(amber.into());
            let _ = DeleteObject(clear.into());
            ReleaseDC(Some(self.0), dc);
        }
    }

    fn place(&self, area: Area) {
        unsafe {
            let _ = SetWindowPos(
                self.0,
                Some(HWND_TOPMOST),
                area.left,
                area.top,
                area.right - area.left,
                area.bottom - area.top,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        self.pump();
    }

    /// Fades gently between dim and bright.
    fn pulse(&self, elapsed: Duration) {
        let wave = (elapsed.as_secs_f32() * 4.0).sin() * 0.5 + 0.5;
        let alpha = 175 + (wave * 80.0) as u8;
        unsafe {
            let _ = SetLayeredWindowAttributes(self.0, CLEAR, alpha, LWA_COLORKEY | LWA_ALPHA);
        }
    }

    fn pump(&self) {
        let mut message = MSG::default();
        unsafe {
            while PeekMessageW(&mut message, Some(self.0), 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

/// Below the control if there is room, otherwise above, always on the monitor.
fn place_bubble(ring: Area, width: i32, height: i32, gap: i32, monitor: Area) -> Area {
    let below = ring.bottom + gap;
    let top = if below + height <= monitor.bottom {
        below
    } else {
        ring.top - gap - height
    };
    let top = top.min(monitor.bottom - height).max(monitor.top);
    let left = ring.left.min(monitor.right - width).max(monitor.left);
    Area {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

fn round_box(dc: HDC, a: Area, corner: i32) {
    unsafe {
        let _ = RoundRect(dc, a.left, a.top, a.right, a.bottom, corner, corner);
    }
}

fn monitor_around(target: Area) -> Area {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let monitor = MonitorFromRect(&target.rect(), MONITOR_DEFAULTTONEAREST);
        let _ = GetMonitorInfoW(monitor, &mut info);
    }
    let r = info.rcMonitor;
    Area {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

extern "system" fn window_proc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, message, w, l) }
}

fn is_down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(key.0 as i32) < 0 }
}

/// Whether the person pressed Esc since the glow appeared or this was last asked.
pub fn esc_pressed() -> bool {
    is_down(VK_ESCAPE) || was_pressed(VK_ESCAPE)
}

/// Whether the key was tapped since the last time this was asked. Catches a
/// quick tap that happened while a slow window was being located.
fn was_pressed(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(key.0 as i32) & 1 != 0 }
}

fn cursor() -> Option<POINT> {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) }.ok()?;
    Some(point)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR: Area = Area {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    #[test]
    fn bubble_goes_below_when_there_is_room() {
        let ring = Area {
            left: 100,
            top: 100,
            right: 200,
            bottom: 140,
        };
        assert_eq!(place_bubble(ring, 300, 60, 6, MONITOR).top, 146);
    }

    #[test]
    fn bubble_stays_on_the_monitor() {
        let ring = Area {
            left: 1850,
            top: 1040,
            right: 1920,
            bottom: 1080,
        };
        let bubble = place_bubble(ring, 300, 60, 6, MONITOR);
        assert!(bubble.right <= MONITOR.right && bubble.bottom <= ring.top);
    }
}
