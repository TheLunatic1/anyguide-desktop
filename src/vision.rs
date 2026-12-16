//! Eyes for apps that draw their own interface and tell UI Automation nothing.
//!
//! Takes a picture of one window and reads the text in it with the recogniser
//! built into Windows. Pictures stay in memory and nothing read is logged.

use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use windows::Foundation::Rect;
use windows::Globalization::Language;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{Buffer, DataReader, DataWriter};
use windows::Win32::Foundation::{HMODULE, HWND, POINT, RECT};
use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice,
};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{ClientToScreen, MONITOR_DEFAULTTONULL, MonitorFromPoint};
use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11DeviceFromDXGIDevice;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowDisplayAffinity, IsIconic, IsWindow, IsWindowVisible,
};
use windows::core::{HSTRING, Interface, PWSTR, factory};

use crate::overlay::Area;

#[cfg(test)]
mod live;

/// Interface text is small, and the recogniser reads it better enlarged.
const ZOOM: f32 = 2.0;

/// A gap wider than this share of the text height separates two labels.
/// A space is about a third of the height, menu titles are a full height apart.
const LABEL_GAP: f32 = 0.8;

/// A piece of text and where it is on screen, in physical pixels.
#[derive(Clone, PartialEq, Debug)]
pub struct TextSpot {
    pub text: String,
    pub area: Area,
}

/// Reads the text a window shows now, in the language Windows is shown in.
pub fn read_text(hwnd: HWND) -> Result<Vec<TextSpot>> {
    read_text_in(hwnd, &display_language()?)
}

/// The same for a chosen language, such as "en-US", for apps that do not
/// follow the language of Windows.
pub fn read_text_in(hwnd: HWND, language: &str) -> Result<Vec<TextSpot>> {
    // Checked first, so no picture is taken that cannot be read.
    let engine = engine(language)?;
    read(&capture(hwnd)?, &engine, ZOOM)
}

/// Languages this PC can read text in, such as "en-US".
pub fn available_languages() -> Vec<String> {
    let Ok(languages) = OcrEngine::AvailableRecognizerLanguages() else {
        return Vec::new();
    };
    let tags = languages.into_iter().filter_map(|l| l.LanguageTag().ok());
    tags.map(|tag| tag.to_string_lossy()).collect()
}

pub fn can_read(tag: &str) -> bool {
    Language::CreateLanguage(&HSTRING::from(tag))
        .and_then(|language| OcrEngine::IsLanguageSupported(&language))
        .unwrap_or(false)
}

fn engine(tag: &str) -> Result<OcrEngine> {
    let language = Language::CreateLanguage(&HSTRING::from(tag))
        .with_context(|| format!("\"{tag}\" is not a language tag"))?;
    if !OcrEngine::IsLanguageSupported(&language)? {
        let known = available_languages();
        let known = match known.is_empty() {
            true => "nothing".into(),
            false => known.join(", "),
        };
        bail!(
            "this PC cannot read {} ({tag}) text in pictures. It can read: {known}. Windows \
             offers text recognition for some languages only; if it has this one, it is under \
             Language in Windows Settings",
            language.DisplayName()?.to_string_lossy()
        );
    }
    OcrEngine::TryCreateFromLanguage(&language).context("text recognition did not start")
}

/// The first language Windows itself is shown in, which most apps follow.
pub fn display_language() -> Result<String> {
    let mut buffer = [0u16; 512];
    let (mut count, mut length) = (0, buffer.len() as u32);
    let list = PWSTR(buffer.as_mut_ptr());
    unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(list), &mut length) }
        .context("Windows did not say which language it uses")?;
    let first = buffer.split(|c| *c == 0).next().unwrap_or_default();
    Ok(String::from_utf16_lossy(first))
}

/// A grey picture of a window and the part of the screen it covers.
struct Picture {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
    screen: Area,
}

/// Takes the window's own pixels, even where other windows cover it.
fn capture(hwnd: HWND) -> Result<Picture> {
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() || !IsWindowVisible(hwnd).as_bool() {
            bail!("that window is no longer open");
        }
        if IsIconic(hwnd).as_bool() {
            bail!("the window is minimised, so it shows nothing to read; restore it first");
        }
        let mut protection = 0;
        if GetWindowDisplayAffinity(hwnd, &mut protection).is_ok() && protection != 0 {
            bail!("this app does not allow pictures of its window");
        }
    }
    if !is_capture_supported() {
        bail!("this version of Windows cannot take a picture of a single window");
    }
    let item: GraphicsCaptureItem = unsafe {
        factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForWindow(hwnd)
    }
    .context("Windows did not allow a picture of this window")?;
    let format = DirectXPixelFormat::B8G8R8A8UIntNormalized;
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&gpu()?, format, 1, item.Size()?)?;
    let session = pool.CreateCaptureSession(&item)?;
    // Windows 10 lacks the second setting and shows a thin border meanwhile.
    let _ = session.SetIsCursorCaptureEnabled(false);
    let _ = session.SetIsBorderRequired(false);
    session.StartCapture()?;
    let picture = first_frame(&pool).and_then(|frame| picture(hwnd, &frame));
    let _ = session.Close();
    let _ = pool.Close();
    let picture = picture?;

    if is_flat(&picture, client_area(hwnd)?) {
        bail!(
            "the picture of this window came out as one flat colour. The app may still be \
             loading, be empty, or block pictures"
        );
    }
    Ok(picture)
}

fn is_capture_supported() -> bool {
    windows::Graphics::Capture::GraphicsCaptureSession::IsSupported().unwrap_or(false)
}

fn gpu() -> Result<IDirect3DDevice> {
    // The second one draws without a graphics card, as in virtual machines.
    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
        let mut device = None;
        let created = unsafe {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
        };
        if let (Ok(()), Some(device)) = (created, device) {
            let device: IDXGIDevice = device.cast()?;
            return Ok(unsafe { CreateDirect3D11DeviceFromDXGIDevice(&device)? }.cast()?);
        }
    }
    bail!("Direct3D is not available")
}

fn first_frame(pool: &Direct3D11CaptureFramePool) -> Result<Direct3D11CaptureFrame> {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(2) {
        if let Ok(frame) = pool.TryGetNextFrame() {
            return Ok(frame);
        }
        std::thread::sleep(Duration::from_millis(3));
    }
    bail!("Windows gave no picture of this window; it may be on another virtual desktop")
}

fn picture(hwnd: HWND, frame: &Direct3D11CaptureFrame) -> Result<Picture> {
    let screen = frame_area(hwnd)?;
    let bitmap = SoftwareBitmap::CreateCopyFromSurfaceAsync(&frame.Surface()?)?.join()?;
    let (width, height) = (
        bitmap.PixelWidth()? as usize,
        bitmap.PixelHeight()? as usize,
    );
    let buffer = Buffer::Create((width * height * 4) as u32)?;
    bitmap.CopyToBuffer(&buffer)?;
    let mut colours = vec![0; buffer.Length()? as usize];
    DataReader::FromBuffer(&buffer)?.ReadBytes(&mut colours)?;
    Ok(Picture {
        width,
        height,
        pixels: colours.as_chunks().0.iter().map(grey).collect(),
        screen,
    })
}

/// Brightness as the eye sees it.
fn grey(&[b, g, r, _]: &[u8; 4]) -> u8 {
    let [b, g, r] = [b, g, r].map(u32::from);
    ((b * 29 + g * 150 + r * 77) >> 8) as u8
}

/// What the picture covers: the visible frame, without the invisible edges
/// that GetWindowRect includes.
fn frame_area(hwnd: HWND) -> Result<Area> {
    let mut r = RECT::default();
    let size = size_of::<RECT>() as u32;
    let out = (&raw mut r).cast();
    unsafe { DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, out, size)? };
    Ok(area(r))
}

/// The inside of the window, without its title bar and frame.
fn client_area(hwnd: HWND) -> Result<Area> {
    let (mut r, mut corner) = (RECT::default(), POINT::default());
    unsafe {
        GetClientRect(hwnd, &mut r)?;
        ClientToScreen(hwnd, &mut corner).ok()?;
    }
    Ok(Area {
        left: corner.x,
        top: corner.y,
        right: corner.x + r.right,
        bottom: corner.y + r.bottom,
    })
}

fn area(r: RECT) -> Area {
    Area {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

/// Whether nothing at all is drawn in this part of the screen.
fn is_flat(picture: &Picture, part: Area) -> bool {
    // Windows 11 rounds the corners of every window, even an empty one.
    const EDGE: i32 = 10;
    let clamp = |v: i32, max: usize| (v.max(0) as usize).min(max);
    let left = clamp(part.left + EDGE - picture.screen.left, picture.width);
    let right = clamp(part.right - EDGE - picture.screen.left, picture.width);
    let top = clamp(part.top + EDGE - picture.screen.top, picture.height);
    let bottom = clamp(part.bottom - EDGE - picture.screen.top, picture.height);
    let (mut low, mut high) = (u8::MAX, u8::MIN);
    for row in picture
        .pixels
        .chunks_exact(picture.width)
        .take(bottom)
        .skip(top)
    {
        for &pixel in &row[left.min(right)..right] {
            low = low.min(pixel);
            high = high.max(pixel);
        }
    }
    high.saturating_sub(low) < 8
}

fn read(picture: &Picture, engine: &OcrEngine, zoom: f32) -> Result<Vec<TextSpot>> {
    let zoom = fit(zoom, picture, OcrEngine::MaxImageDimension()?);
    let (width, height, pixels) = enlarge(picture, zoom);
    let writer = DataWriter::new()?;
    writer.WriteBytes(&pixels)?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &writer.DetachBuffer()?,
        BitmapPixelFormat::Gray8,
        width as i32,
        height as i32,
    )?;
    let result = engine.RecognizeAsync(&bitmap)?.join()?;
    let mut spots = Vec::new();
    for line in result.Lines()? {
        let mut words = Vec::new();
        for word in line.Words()? {
            words.push(Word::new(
                word.Text()?.to_string_lossy(),
                word.BoundingRect()?,
            ));
        }
        for label in labels(words) {
            let area = on_screen(&label, picture, width, height);
            // A window can hang over the edge, where nobody can click.
            if is_on_a_monitor(area) {
                let text = label.text;
                spots.push(TextSpot { text, area });
            }
        }
    }
    Ok(spots)
}

/// The wanted zoom, or the largest that the recogniser accepts. Very large
/// windows are shrunk rather than cut, which would split labels.
fn fit(zoom: f32, picture: &Picture, limit: u32) -> f32 {
    zoom.min(limit as f32 / picture.width.max(picture.height) as f32)
}

/// Resizes smoothly, blending the four nearest pixels.
fn enlarge(picture: &Picture, zoom: f32) -> (usize, usize, Vec<u8>) {
    if zoom == 1.0 {
        return (picture.width, picture.height, picture.pixels.clone());
    }
    let size = |v: usize| ((v as f32 * zoom) as usize).max(1);
    let (width, height) = (size(picture.width), size(picture.height));
    // For each new pixel: the two old ones around it, and the share (of 256)
    // that the second one gets.
    let blend = |new: usize, old: usize| -> Vec<(usize, usize, u32)> {
        let step = old as f32 / new as f32;
        let last = old - 1;
        let at = |i: usize| ((i as f32 + 0.5) * step - 0.5).clamp(0.0, last as f32);
        (0..new)
            .map(|i| (at(i) as usize, (at(i).fract() * 256.0) as u32))
            .map(|(first, share)| (first, (first + 1).min(last), share))
            .collect()
    };
    let columns = blend(width, picture.width);
    let row = |y: usize| &picture.pixels[y * picture.width..][..picture.width];
    let mut pixels = Vec::with_capacity(width * height);
    for (above, below, down) in blend(height, picture.height) {
        let (above, below) = (row(above), row(below));
        pixels.extend(columns.iter().map(|&(a, b, across)| {
            let mix = |row: &[u8]| row[a] as u32 * (256 - across) + row[b] as u32 * across;
            ((mix(above) * (256 - down) + mix(below) * down) >> 16) as u8
        }));
    }
    (width, height, pixels)
}

/// Where a label in the enlarged picture is on the real screen. Goes by
/// proportion, so it also holds when Windows itself stretches an old app.
fn on_screen(word: &Word, picture: &Picture, width: usize, height: usize) -> Area {
    let screen = picture.screen;
    let across = (screen.right - screen.left) as f32 / width as f32;
    let down = (screen.bottom - screen.top) as f32 / height as f32;
    Area {
        left: screen.left + (word.left * across).floor() as i32,
        top: screen.top + (word.top * down).floor() as i32,
        right: screen.left + (word.right * across).ceil() as i32,
        bottom: screen.top + (word.bottom * down).ceil() as i32,
    }
}

fn is_on_a_monitor(a: Area) -> bool {
    let centre = POINT {
        x: (a.left + a.right) / 2,
        y: (a.top + a.bottom) / 2,
    };
    !unsafe { MonitorFromPoint(centre, MONITOR_DEFAULTTONULL) }.is_invalid()
}

/// Text and its place in the picture.
#[derive(Clone, PartialEq, Debug)]
struct Word {
    text: String,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Word {
    fn new(text: String, r: Rect) -> Self {
        Self {
            text,
            left: r.X,
            top: r.Y,
            right: r.X + r.Width,
            bottom: r.Y + r.Height,
        }
    }

    fn height(&self) -> f32 {
        self.bottom - self.top
    }

    /// The empty space between two words, whichever comes first, so that
    /// right-to-left scripts work too.
    fn gap(&self, other: &Self) -> f32 {
        (other.left - self.right).max(self.left - other.right)
    }

    fn join(&mut self, next: Self) {
        // The recogniser returns each Chinese or Japanese character as a word.
        let spaced = !(self.text.ends_with(is_unspaced) && next.text.starts_with(is_unspaced));
        if spaced {
            self.text.push(' ');
        }
        self.text.push_str(&next.text);
        self.left = self.left.min(next.left);
        self.top = self.top.min(next.top);
        self.right = self.right.max(next.right);
        self.bottom = self.bottom.max(next.bottom);
    }
}

/// Scripts written without spaces: kana and Chinese characters.
fn is_unspaced(c: char) -> bool {
    matches!(c, '\u{3000}'..='\u{30FF}' | '\u{3400}'..='\u{9FFF}' | '\u{F900}'..='\u{FAFF}')
}

/// Splits one line of words into labels. The recogniser puts a whole menu bar
/// on one line, but "File", "Edit" and "Save As" are three things to click.
fn labels(line: Vec<Word>) -> Vec<Word> {
    let mut labels: Vec<Word> = Vec::new();
    for word in line {
        match labels.last_mut() {
            Some(label) if label.gap(&word) <= label.height().max(word.height()) * LABEL_GAP => {
                label.join(word);
            }
            _ => labels.push(word),
        }
    }
    // Icons and lines come out as stray punctuation.
    labels.retain(|l| l.text.contains(char::is_alphanumeric));
    labels
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Words 20 high, from (text, left, right).
    fn split(line: &[(&str, f32, f32)]) -> Vec<String> {
        let word = |&(text, left, right): &(&str, f32, f32)| Word {
            text: text.into(),
            left,
            top: 0.0,
            right,
            bottom: 20.0,
        };
        let labels = labels(line.iter().map(word).collect());
        labels.into_iter().map(|l| l.text).collect()
    }

    fn picture(width: usize, height: usize, screen: Area) -> Picture {
        Picture {
            width,
            height,
            pixels: vec![0; width * height],
            screen,
        }
    }

    const SCREEN: Area = Area {
        left: -1920,
        top: -200,
        right: -1820,
        bottom: -150,
    };

    #[test]
    fn menu_titles_stay_apart() {
        let line = [
            ("File", 0.0, 30.0),
            ("Edit", 50.0, 80.0),
            ("Render", 100.0, 160.0),
        ];
        assert_eq!(split(&line), ["File", "Edit", "Render"]);
    }

    #[test]
    fn words_of_one_label_are_joined() {
        let line = [
            ("Save", 0.0, 40.0),
            ("As...", 47.0, 80.0),
            ("Ctrl+S", 200.0, 260.0),
        ];
        assert_eq!(split(&line), ["Save As...", "Ctrl+S"]);
    }

    #[test]
    fn chinese_and_japanese_get_no_spaces() {
        let line = [("保", 0.0, 20.0), ("存", 22.0, 42.0), ("PDF", 48.0, 80.0)];
        assert_eq!(split(&line), ["保存 PDF"]);
    }

    #[test]
    fn korean_keeps_its_spaces() {
        assert_eq!(
            split(&[("다른", 0.0, 40.0), ("이름", 46.0, 86.0)]),
            ["다른 이름"]
        );
    }

    #[test]
    fn right_to_left_lines_work() {
        let line = [
            ("حفظ", 200.0, 240.0),
            ("باسم", 150.0, 193.0),
            ("ملف", 60.0, 100.0),
        ];
        assert_eq!(split(&line), ["حفظ باسم", "ملف"]);
    }

    #[test]
    fn stray_marks_are_dropped() {
        assert_eq!(
            split(&[("|", 0.0, 2.0), ("7", 50.0, 60.0), ("—", 90.0, 99.0)]),
            ["7"]
        );
        assert!(split(&[]).is_empty());
    }

    #[test]
    fn a_label_covers_all_its_words() {
        let word = |left, top, right, bottom| Word {
            text: "a".into(),
            left,
            top,
            right,
            bottom,
        };
        let joined = labels(vec![
            word(0.0, 5.0, 10.0, 20.0),
            word(14.0, 2.0, 30.0, 18.0),
        ]);
        assert_eq!(
            (
                joined[0].left,
                joined[0].top,
                joined[0].right,
                joined[0].bottom
            ),
            (0.0, 2.0, 30.0, 20.0)
        );
    }

    #[test]
    fn positions_hold_left_of_and_above_the_main_monitor() {
        let word = Word::new(
            "a".into(),
            Rect {
                X: 20.0,
                Y: 10.0,
                Width: 40.0,
                Height: 20.0,
            },
        );
        // The picture was enlarged twice.
        let found = on_screen(&word, &picture(100, 50, SCREEN), 200, 100);
        let expected = Area {
            left: -1910,
            top: -195,
            right: -1890,
            bottom: -185,
        };
        assert_eq!(found, expected);
    }

    #[test]
    fn positions_hold_when_windows_stretches_the_app() {
        let word = Word::new(
            "a".into(),
            Rect {
                X: 10.0,
                Y: 10.0,
                Width: 10.0,
                Height: 10.0,
            },
        );
        // Half as many pixels as the window takes up on screen.
        let found = on_screen(&word, &picture(50, 25, SCREEN), 50, 25);
        let expected = Area {
            left: -1900,
            top: -180,
            right: -1880,
            bottom: -160,
        };
        assert_eq!(found, expected);
    }

    #[test]
    fn large_windows_are_shrunk_to_the_limit() {
        let wide = picture(300, 10, SCREEN);
        assert_eq!(fit(2.0, &wide, 1000), 2.0);
        assert_eq!(fit(2.0, &wide, 300), 1.0);
        let (width, height, pixels) = enlarge(&wide, fit(2.0, &wide, 150));
        assert_eq!((width, height, pixels.len()), (150, 5, 750));
    }

    #[test]
    fn enlarging_blends_between_pixels() {
        let mut two = picture(2, 1, SCREEN);
        two.pixels = vec![0, 200];
        let (_, _, pixels) = enlarge(&two, 2.0);
        assert_eq!(&pixels[..4], [0, 50, 150, 200]);
    }

    #[test]
    fn an_empty_window_is_noticed_despite_its_title_bar() {
        let mut p = picture(100, 50, SCREEN);
        p.pixels[..1500].fill(255);
        let inside = Area {
            top: SCREEN.top + 15,
            ..SCREEN
        };
        assert!(is_flat(&p, inside));
        assert!(!is_flat(&p, SCREEN));
    }

    #[test]
    fn a_missing_language_is_named() {
        // Windows has no text recognition for Bangla.
        let error = engine("bn-BD").unwrap_err().to_string();
        assert!(error.contains("bn-BD"), "{error}");
    }
}
