//! The PC itself: what it is, what runs on it, and the clipboard.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, HANDLE, HGLOBAL, HWND};
use windows::Win32::Networking::WinInet::InternetGetConnectedState;
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetLogicalDrives};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    SetClipboardData,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowThreadProcessId, IsWindow, PostMessageW, WM_CLOSE,
};
use windows::core::HSTRING;

use super::{NO_ADMIN, files, screen};
use crate::system;
use crate::ui::Window;

/// The number Windows gives to plain text on the clipboard.
const TEXT: u32 = 13;
/// In characters.
const MAX_CLIPBOARD: usize = 20_000;
const MAX_PROGRAMS: usize = 150;

pub fn system_info() -> String {
    let mut lines = vec![windows_version()];
    let drives = unsafe { GetLogicalDrives() };
    for letter in ('A'..='Z').filter(|l| drives & (1 << (*l as u32 - 'A' as u32)) != 0) {
        let (mut total, mut free) = (0, 0);
        let root = HSTRING::from(format!("{letter}:\\"));
        let known =
            unsafe { GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut total), None) }.is_ok();
        if known {
            let (free, total) = (files::size(free), files::size(total));
            lines.push(format!("Disk {letter}: {free} free of {total}"));
        }
    }
    let mut power = SYSTEM_POWER_STATUS::default();
    let known = unsafe { GetSystemPowerStatus(&mut power) }.is_ok();
    // 128 means there is none, and 255 that Windows does not know.
    lines.push(match (known, power.BatteryFlag, power.BatteryLifePercent) {
        (false, ..) | (_, 255, _) => "Battery: unknown".into(),
        (_, flag, _) if flag & 128 != 0 => "Battery: none, this PC runs on mains power".into(),
        (_, _, 101..) => "Battery: unknown".into(),
        (_, _, percent) if power.ACLineStatus == 1 => format!("Battery: {percent}%, plugged in"),
        (_, _, percent) => format!("Battery: {percent}%, not plugged in"),
    });
    let connected = unsafe { InternetGetConnectedState(&mut Default::default(), None) }.is_ok();
    let network = if connected {
        "connected"
    } else {
        "not connected"
    };
    lines.push(format!("Network: {network}"));
    for (number, screen) in screen::screens().iter().enumerate() {
        let (width, height) = screen.area.size();
        let main = if screen.main { ", the main one" } else { "" };
        lines.push(format!("Screen {}: {width} x {height}{main}", number + 1));
    }
    lines.join("\n")
}

fn windows_version() -> String {
    let folder = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let Some(version) = system::file_version(&format!(r"{folder}\System32\kernel32.dll")) else {
        return "Windows, version unknown".into();
    };
    // Windows 11 still calls itself 10 and differs only in this number.
    let build = version
        .split('.')
        .nth(2)
        .and_then(|b| b.parse::<u32>().ok());
    let name = if build >= Some(22000) { "11" } else { "10" };
    // The first two numbers are left over from older versions of Windows.
    let build = version.splitn(3, '.').last().unwrap_or_default();
    format!("Windows {name} (build {build})")
}

/// The programs running now, each with how many times.
pub fn list_processes() -> Result<String> {
    let mut programs: BTreeMap<String, (String, u32)> = BTreeMap::new();
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(all, &mut entry);
        while more.is_ok() {
            let length = entry.szExeFile.iter().take_while(|c| **c != 0).count();
            let name = String::from_utf16_lossy(&entry.szExeFile[..length]);
            programs.entry(name.to_lowercase()).or_insert((name, 0)).1 += 1;
            more = Process32NextW(all, &mut entry);
        }
        let _ = CloseHandle(all);
    }
    let total = programs.len();
    let names = programs
        .into_values()
        .take(MAX_PROGRAMS)
        .map(|(name, count)| match count {
            1 => name,
            count => format!("{name} ({count})"),
        });
    let mut text = names.collect::<Vec<_>>().join(", ");
    if total > MAX_PROGRAMS {
        text += &format!("\n[Only the first {MAX_PROGRAMS} of {total} programs are shown.]");
    }
    Ok(text)
}

/// Asks a window to close, as its X button does, so the app can still ask
/// whether to save.
pub fn close(window: &Window) -> Result<String> {
    let handle = window.handle()?;
    if let Err(e) = unsafe {
        PostMessageW(
            Some(handle),
            WM_CLOSE,
            Default::default(),
            Default::default(),
        )
    } {
        if e.code() == ERROR_ACCESS_DENIED.to_hresult() {
            bail!("\"{}\" runs as administrator. {NO_ADMIN}", window.title);
        }
        return Err(e).context("the window did not take the request to close");
    }
    let asked = Instant::now();
    while asked.elapsed() < Duration::from_secs(3) {
        if !unsafe { IsWindow(Some(handle)) }.as_bool() {
            return Ok(format!("Closed \"{}\"", window.title));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(format!(
        "\"{}\" was asked to close but is still open. It may be asking whether to save: read \
         the window. Force it only if the person wants that.",
        window.title
    ))
}

/// Ends the program without letting it save anything.
pub fn force_close(window: &Window) -> Result<String> {
    let process = process_of(window)?;
    unsafe {
        let process = OpenProcess(PROCESS_TERMINATE, false, process)
            .with_context(|| format!("\"{}\" could not be ended. {NO_ADMIN}", window.title))?;
        let ended = TerminateProcess(process, 1);
        let _ = CloseHandle(process);
        ended.with_context(|| format!("\"{}\" could not be ended", window.title))?;
    }
    Ok(format!(
        "Forced \"{}\" ({}) to close",
        window.title, window.exe
    ))
}

/// The program that really is the app. A Store app's window belongs to a
/// part of Windows that holds other apps too, and must not be ended.
fn process_of(window: &Window) -> Result<u32> {
    let handle: HWND = window.handle()?;
    let mut frame = 0;
    unsafe { GetWindowThreadProcessId(handle, Some(&mut frame)) };
    let inside = system::store_app_process(handle);
    let is_app = |pid: &u32| {
        let path = system::process_path(*pid);
        path.is_some_and(|path| path.eq_ignore_ascii_case(&window.path))
    };
    let found = [Some(frame), inside].into_iter().flatten().find(is_app);
    found.with_context(|| {
        format!(
            "the program behind \"{}\" could not be told apart",
            window.title
        )
    })
}

/// Closes the clipboard again, which no other program can use meanwhile.
struct Clipboard;

impl Clipboard {
    fn open() -> Result<Self> {
        // Another program may be using it for a moment.
        for _ in 0..10 {
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Ok(Self);
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        bail!("another program is using the clipboard; try again")
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

pub fn read_clipboard() -> Result<String> {
    let _open = Clipboard::open()?;
    if unsafe { IsClipboardFormatAvailable(TEXT) }.is_err() {
        bail!("there is no text on the clipboard; it is empty or holds a picture or files");
    }
    let text = unsafe {
        let data = GetClipboardData(TEXT)?;
        let start = GlobalLock(HGLOBAL(data.0)) as *const u16;
        if start.is_null() {
            bail!("the clipboard could not be read");
        }
        // The text ends with a zero, but not past what was given.
        let most = GlobalSize(HGLOBAL(data.0)) / 2;
        let length = (0..most).take_while(|i| *start.add(*i) != 0).count();
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(start, length));
        let _ = GlobalUnlock(HGLOBAL(data.0));
        text
    };
    Ok(match text.char_indices().nth(MAX_CLIPBOARD) {
        Some((end, _)) => format!(
            "{}\n[Cut off: these are the first {MAX_CLIPBOARD} of {} characters.]",
            &text[..end],
            text.chars().count()
        ),
        None => text,
    })
}

pub fn write_clipboard(text: &str) -> Result<String> {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let _open = Clipboard::open()?;
    unsafe {
        EmptyClipboard()?;
        let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2)?;
        let start = GlobalLock(memory) as *mut u16;
        if start.is_null() {
            bail!("the clipboard could not be written");
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), start, wide.len());
        let _ = GlobalUnlock(memory);
        // From here on the memory belongs to Windows.
        SetClipboardData(TEXT, Some(HANDLE(memory.0)))?;
    }
    Ok(format!(
        "Put {} characters on the clipboard",
        text.chars().count()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pc_describes_itself() {
        let info = system_info();
        assert!(info.starts_with("Windows 1"), "{info}");
        for part in [
            "Disk C: ",
            " free of ",
            "Battery: ",
            "Network: ",
            "Screen 1: ",
        ] {
            assert!(info.contains(part), "{part} is missing in:\n{info}");
        }
    }

    #[test]
    fn running_programs_are_listed_once_each() {
        let programs = list_processes().unwrap();
        let own = std::env::current_exe().unwrap();
        let own = own.file_name().unwrap().to_string_lossy().to_lowercase();
        assert!(programs.to_lowercase().contains(&own), "{programs}");
        assert_eq!(programs.to_lowercase().matches("explorer.exe").count(), 1);
    }
}
