//! Small questions for Windows itself: program paths, versions, language.

use std::ffi::c_void;

use windows::Win32::Foundation::{CloseHandle, HWND, RECT};
use windows::Win32::Globalization::GetUserDefaultLocaleName;
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
};
use windows::core::{PCWSTR, PWSTR, w};

use crate::overlay::Area;

/// Prints to the terminal AnyGuide was started from. Output that is already
/// going to a pipe or a file, as for an MCP client, is left alone. Only for
/// the commands: the window would otherwise close with the terminal.
pub fn use_parent_console() {
    use windows::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE,
    };
    unsafe {
        let output = GetStdHandle(STD_OUTPUT_HANDLE);
        if output.is_err() || output.is_ok_and(|h| h.is_invalid()) {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

/// Without this, coordinates are wrong on scaled displays.
pub fn enable_dpi_awareness() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

pub fn process_path(pid: u32) -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let name = PWSTR(buffer.as_mut_ptr());
        let result = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, name, &mut length);
        let _ = CloseHandle(process);
        result.ok()?;
    }
    Some(String::from_utf16_lossy(&buffer[..length as usize]))
}

/// Store apps are drawn inside a frame that belongs to Windows. This finds the
/// process of the app itself.
pub fn store_app_process(frame: HWND) -> Option<u32> {
    let inside = children(Some(frame)).next();
    // A minimized app is taken out of its frame, but keeps the same title.
    // With two such windows there is no telling which one it is.
    let app = inside.or_else(|| {
        let title = window_title(frame);
        let mut same = children(None).filter(|w| window_title(*w) == title);
        same.next().filter(|_| same.next().is_none())
    })?;
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(app, Some(&mut pid)) };
    (pid != 0).then_some(pid)
}

/// The Store app windows directly inside a window, or on the desktop.
fn children(parent: Option<HWND>) -> impl Iterator<Item = HWND> {
    let class = w!("Windows.UI.Core.CoreWindow");
    let next = move |after| unsafe { FindWindowExW(parent, after, class, None).ok() };
    std::iter::successors(next(None), move |last| next(Some(*last)))
}

/// Where a window is, or nothing if it is closed or minimized.
pub fn window_area(window: HWND) -> Option<Area> {
    let mut r = RECT::default();
    unsafe {
        if IsIconic(window).as_bool() {
            return None;
        }
        GetWindowRect(window, &mut r).ok()?;
    }
    Some(Area {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    })
}

pub fn window_title(window: HWND) -> String {
    let mut buffer = [0u16; 512];
    let length = unsafe { GetWindowTextW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

pub fn file_version(path: &str) -> Option<String> {
    let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let path = PCWSTR(wide.as_ptr());
    let info = unsafe {
        let size = GetFileVersionInfoSizeW(path, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(path, None, size, data.as_mut_ptr() as *mut c_void).ok()?;
        let mut value = std::ptr::null_mut();
        let mut length = 0;
        let data = data.as_ptr() as *const c_void;
        let found = VerQueryValueW(data, w!("\\"), &mut value, &mut length);
        if !found.as_bool() || (length as usize) < size_of::<VS_FIXEDFILEINFO>() {
            return None;
        }
        (value as *const VS_FIXEDFILEINFO).read_unaligned()
    };
    let (high, low) = (info.dwFileVersionMS, info.dwFileVersionLS);
    Some(format!(
        "{}.{}.{}.{}",
        high >> 16,
        high & 0xFFFF,
        low >> 16,
        low & 0xFFFF
    ))
}

pub fn user_language() -> String {
    let mut buffer = [0u16; 85];
    // The length includes the closing zero.
    let length = unsafe { GetUserDefaultLocaleName(&mut buffer) };
    String::from_utf16_lossy(&buffer[..(length - 1).max(0) as usize])
}
