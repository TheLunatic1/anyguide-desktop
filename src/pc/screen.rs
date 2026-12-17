//! Pictures of the screen for AI models that can see, and the place in a
//! picture turned back into a place on screen. Pictures stay in memory.

use std::path::Path;

use anyhow::{Context, Result, bail};
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapEncoder, BitmapInterpolationMode, BitmapPixelFormat,
};
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap,
    CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC,
    GetDIBits, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, GetWindowDisplayAffinity, GetWindowThreadProcessId, WindowFromPoint,
};
use windows::core::BOOL;

use crate::overlay::Area;
use crate::system;

/// The longer side of a picture, in pixels. Models see no more detail in
/// larger ones, and they cost more to send.
const MAX_SIDE: u32 = 1568;
/// Makes PrintWindow include what the app draws with the graphics card.
const WITH_ALL_CONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);
/// The number Windows uses for the main screen in MONITORINFO.
const MAIN: u32 = 1;

pub struct Screen {
    pub area: Area,
    pub main: bool,
}

/// The screens, the main one first, the others from left to right.
pub fn screens() -> Vec<Screen> {
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            let r = info.rcMonitor;
            let list = unsafe { &mut *(list.0 as *mut Vec<Screen>) };
            list.push(Screen {
                area: Area {
                    left: r.left,
                    top: r.top,
                    right: r.right,
                    bottom: r.bottom,
                },
                main: info.dwFlags & MAIN != 0,
            });
        }
        true.into()
    }
    let mut list: Vec<Screen> = Vec::new();
    let to_list = LPARAM(&raw mut list as isize);
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), to_list) };
    list.sort_by_key(|screen| (!screen.main, screen.area.left, screen.area.top));
    list
}

/// What the last picture showed, to find a place in it on screen again.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shot {
    /// The window it was taken of, or nothing for a whole screen.
    pub window: Option<isize>,
    pub area: Area,
    pub width: u32,
    pub height: u32,
}

impl Shot {
    /// Where a point of the picture is on screen now.
    pub fn on_screen(&self, x: f64, y: f64) -> Result<(i32, i32)> {
        let (width, height) = (f64::from(self.width), f64::from(self.height));
        if !(0.0..width).contains(&x) || !(0.0..height).contains(&y) {
            bail!("that point is outside the picture, which is {width} x {height} pixels");
        }
        let mut area = self.area;
        if let Some(window) = self.window {
            // The window may have been moved since, but must look the same.
            let now = system::window_area(HWND(window as _));
            area = now.filter(|now| now.size() == area.size()).context(
                "the window was closed, minimized or resized since the picture; take a new one",
            )?;
        }
        let (wide, high) = area.size();
        let across = area.left + (x / width * f64::from(wide)) as i32;
        let down = area.top + (y / height * f64::from(high)) as i32;
        Ok((across, down))
    }
}

/// A picture of one whole screen, as a JPEG.
pub fn of_screen(number: u64) -> Result<(Vec<u8>, Shot)> {
    let screens = screens();
    let place = usize::try_from(number).ok().and_then(|n| n.checked_sub(1));
    let screen = place
        .and_then(|place| screens.get(place))
        .with_context(|| format!("there is no screen {number}; this PC has {}", screens.len()))?;
    let area = screen.area;
    let pixels = grab(area, |to, from| unsafe {
        let (width, height) = area.size();
        let copy = SRCCOPY | CAPTUREBLT;
        BitBlt(
            to,
            0,
            0,
            width,
            height,
            Some(from),
            area.left,
            area.top,
            copy,
        )
        .is_ok()
    })?;
    finish(pixels, area, None)
}

/// A picture of one window, also where other windows cover it.
pub fn of_window(window: HWND) -> Result<(Vec<u8>, Shot)> {
    let area = system::window_area(window)
        .context("the window is closed or minimized, so there is nothing to see")?;
    let mut protection = 0;
    if unsafe { GetWindowDisplayAffinity(window, &mut protection) }.is_ok() && protection != 0 {
        bail!("this app does not allow pictures of its window");
    }
    let pixels = grab(area, |to, _| unsafe {
        PrintWindow(window, to, WITH_ALL_CONTENT).as_bool()
    })?;
    finish(pixels, area, Some(window.0 as isize))
}

fn finish(pixels: Vec<u8>, area: Area, window: Option<isize>) -> Result<(Vec<u8>, Shot)> {
    let (width, height) = area.size();
    let (width, height) = (width as u32, height as u32);
    let (small_width, small_height) = fit(width, height);
    let shot = Shot {
        window,
        area,
        width: small_width,
        height: small_height,
    };
    Ok((
        jpeg(pixels, width, height, small_width, small_height)?,
        shot,
    ))
}

/// The size to send: the same shape, but no side longer than MAX_SIDE.
fn fit(width: u32, height: u32) -> (u32, u32) {
    let longer = width.max(height);
    if longer <= MAX_SIDE {
        return (width, height);
    }
    let scale = |side: u32| (side * MAX_SIDE / longer).max(1);
    (scale(width), scale(height))
}

/// Copies part of the screen, or what `draw` paints, into memory. The pixels
/// are blue, green, red and one unused byte each.
fn grab(area: Area, draw: impl FnOnce(HDC, HDC) -> bool) -> Result<Vec<u8>> {
    let (width, height) = area.size();
    if width <= 0 || height <= 0 {
        bail!("there is nothing to take a picture of");
    }
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    let mut format = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Negative means the first row is the top one.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let copied = unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let before = SelectObject(memory, bitmap.into());
        let drawn = draw(memory, screen);
        SelectObject(memory, before);
        let out = Some(pixels.as_mut_ptr().cast());
        let rows = GetDIBits(
            memory,
            bitmap,
            0,
            height as u32,
            out,
            &mut format,
            DIB_RGB_COLORS,
        );
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        drawn && rows == height
    };
    if !copied {
        bail!("Windows gave no picture; the screen may be locked");
    }
    Ok(pixels)
}

/// Shrinks and packs a picture, all in memory.
fn jpeg(
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    to_width: u32,
    to_height: u32,
) -> Result<Vec<u8>> {
    // Windows wants its picture tools used from a thread prepared for them.
    let packed = std::thread::spawn(move || -> windows::core::Result<Vec<u8>> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        let packed = (|| {
            let memory = InMemoryRandomAccessStream::new()?;
            let encoder = BitmapEncoder::CreateAsync(BitmapEncoder::JpegEncoderId()?, &memory)?;
            let encoder = encoder.join()?;
            let (colours, unused) = (BitmapPixelFormat::Bgra8, BitmapAlphaMode::Ignore);
            encoder.SetPixelData(colours, unused, width, height, 96.0, 96.0, &pixels)?;
            let shrink = encoder.BitmapTransform()?;
            shrink.SetScaledWidth(to_width)?;
            shrink.SetScaledHeight(to_height)?;
            shrink.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
            encoder.FlushAsync()?.join()?;
            let size = memory.Size()? as u32;
            let reader = DataReader::CreateDataReader(&memory.GetInputStreamAt(0)?)?;
            reader.LoadAsync(size)?.join()?;
            let mut bytes = vec![0; size as usize];
            reader.ReadBytes(&mut bytes)?;
            Ok(bytes)
        })();
        unsafe { CoUninitialize() };
        packed
    });
    let packed = packed
        .join()
        .ok()
        .context("the picture could not be packed")?;
    packed.context("the picture could not be packed")
}

/// What is at a point of the screen, for the question to the person.
pub struct Spot {
    pub window: HWND,
    pub title: String,
    pub program: String,
}

impl Spot {
    pub fn at(x: i32, y: i32) -> Result<Self> {
        let window = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
        let path = system::process_path(process).unwrap_or_default();
        let name = Path::new(&path).file_name().unwrap_or_default();
        let program = name.to_string_lossy().to_lowercase();
        // Or an AI could answer AnyGuide's questions itself.
        if process == std::process::id() || program == "anyguide.exe" {
            bail!("that is AnyGuide's own window, which it never clicks or types into");
        }
        Ok(Self {
            window,
            title: system::window_title(window),
            program,
        })
    }

    /// For a question: "Settings" (systemsettings.exe), or the desktop.
    pub fn name(&self) -> String {
        match (self.title.is_empty(), self.program.is_empty()) {
            (true, true) => "the desktop".into(),
            (true, false) => self.program.clone(),
            (false, _) => format!("\"{}\" ({})", self.title, self.program),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(left: i32, top: i32, right: i32, bottom: i32) -> Area {
        Area {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn a_point_in_a_shrunk_picture_is_found_on_screen() {
        // A screen to the left of the main one, shown at half size.
        let shot = Shot {
            window: None,
            area: area(-2560, 0, 0, 1440),
            width: 1280,
            height: 720,
        };
        assert_eq!(shot.on_screen(0.0, 0.0).unwrap(), (-2560, 0));
        assert_eq!(shot.on_screen(640.0, 360.0).unwrap(), (-1280, 720));
        assert_eq!(shot.on_screen(1279.0, 719.0).unwrap(), (-2, 1438));
        for outside in [(1280.0, 10.0), (10.0, 720.0), (-1.0, 10.0), (f64::NAN, 1.0)] {
            assert!(shot.on_screen(outside.0, outside.1).is_err(), "{outside:?}");
        }
    }

    #[test]
    fn a_picture_of_a_window_that_is_gone_points_nowhere() {
        let shot = Shot {
            window: Some(0x7FFF_FFF0),
            area: area(0, 0, 100, 100),
            width: 100,
            height: 100,
        };
        let refused = shot.on_screen(5.0, 5.0).unwrap_err().to_string();
        assert!(refused.contains("take a new one"), "{refused}");
    }

    #[test]
    fn pictures_keep_their_shape_when_shrunk() {
        assert_eq!(fit(1920, 1080), (1568, 882));
        assert_eq!(fit(1080, 1920), (882, 1568));
        assert_eq!(fit(800, 600), (800, 600));
        assert_eq!(fit(30000, 2), (1568, 1));
    }

    #[test]
    fn a_picture_is_packed_as_jpeg_in_memory() {
        let (width, height) = (400u32, 200u32);
        let pixels: Vec<u8> = (0..width * height)
            .flat_map(|i| [i as u8, 80, 200, 0])
            .collect();
        let packed = jpeg(pixels, width, height, 200, 100).unwrap();
        assert_eq!(packed[..3], [0xFF, 0xD8, 0xFF], "not a JPEG");
        assert!(
            packed.len() > 300 && packed.len() < 40_000,
            "{}",
            packed.len()
        );
    }

    #[test]
    fn the_main_screen_comes_first() {
        let screens = screens();
        assert!(screens[0].main && screens.iter().filter(|s| s.main).count() == 1);
        assert_eq!((screens[0].area.left, screens[0].area.top), (0, 0));
    }
}
