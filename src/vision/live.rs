//! Measures reading on real windows with known text at known places. Ignored
//! by default because it opens windows, behind all others, for a few seconds:
//! cargo test --release live -- --ignored --nocapture --test-threads 1

use std::sync::mpsc;
use std::thread::JoinHandle;

use windows::Win32::Foundation::{COLORREF, LPARAM, LRESULT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::OpenGL::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use super::*;

const WIDTH: i32 = 900;
const HEIGHT: i32 = 640;
const MENUS: &[&str] = &["File", "Edit", "Render", "Window", "Help"];
const BUTTONS: &[&str] = &[
    "Save As...",
    "Add Modifier",
    "Viewport Shading",
    "New Game",
    "Options",
    "Cancel",
    "Render Image",
    "Object Mode",
    "Transform",
    "Delete",
    "Import",
    "Material Properties",
    "Wireframe",
    "Load Game",
    "Quit",
    "Export",
];
const SIZES: &[i32] = &[11, 12, 13, 15, 18, 24];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Draw {
    Gdi,
    Direct3D,
    OpenGl,
    /// Draws no text at all.
    Nothing,
}

#[derive(Clone, Copy, Debug)]
struct Look {
    font: &'static str,
    ink: u32,
    paper: u32,
}

const DARK: Look = Look {
    font: "Segoe UI",
    ink: 0xE0E0E0,
    paper: 0x303030,
};
const LIGHT: Look = Look {
    font: "Segoe UI",
    ink: 0x202020,
    paper: 0xF5F5F5,
};
/// Low contrast, as in many creative tools.
const SOFT: Look = Look {
    font: "Arial",
    ink: 0xA0A0A0,
    paper: 0x484848,
};

/// What was drawn: text, its place inside the window, and the font size.
struct Truth {
    text: &'static str,
    area: Area,
    size: i32,
}

/// Draws the scene once in memory, so every kind of window shows the same
/// pixels. Returns them as blue, green, red, unused, from the top row down.
fn scene(look: Look) -> (Vec<u8>, Vec<Truth>) {
    let mut truths = Vec::new();
    let mut pixels = vec![0u8; (WIDTH * HEIGHT * 4) as usize];
    unsafe {
        let dc = CreateCompatibleDC(None);
        let info = bitmap_info(-HEIGHT);
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
        SelectObject(dc, bitmap.into());
        let paper = CreateSolidBrush(COLORREF(look.paper));
        let all = RECT {
            left: 0,
            top: 0,
            right: WIDTH,
            bottom: HEIGHT,
        };
        FillRect(dc, &all, paper);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(look.ink));
        let mut top = 8;
        for &size in SIZES {
            let font = CreateFontW(
                -size,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                &HSTRING::from(look.font),
            );
            let old = SelectObject(dc, font.into());
            let mut put = |text: &'static str, left: i32, top: i32| {
                let wide: Vec<u16> = text.encode_utf16().collect();
                let mut extent = SIZE::default();
                let _ = GetTextExtentPoint32W(dc, &wide, &mut extent);
                let _ = TextOutW(dc, left, top, &wide);
                truths.push(Truth {
                    text,
                    size,
                    area: Area {
                        left,
                        top,
                        right: left + extent.cx,
                        bottom: top + extent.cy,
                    },
                });
                left + extent.cx
            };
            // Menu titles one text size apart, closer than most apps.
            let mut left = 12;
            for menu in MENUS {
                left = put(menu, left, top) + size;
            }
            top += size * 2;
            for row in BUTTONS.chunks(4) {
                for (column, text) in row.iter().enumerate() {
                    put(text, 12 + column as i32 * 220, top);
                }
                top += size + 7;
                if size > 13 {
                    break;
                }
            }
            top += 6;
            SelectObject(dc, old);
            let _ = DeleteObject(font.into());
        }
        assert!(top < HEIGHT, "the scene does not fit: {top}");
        let _ = GdiFlush();
        std::ptr::copy_nonoverlapping(bits.cast(), pixels.as_mut_ptr(), pixels.len());
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteObject(paper.into());
    }
    (pixels, truths)
}

fn bitmap_info(height: i32) -> BITMAPINFO {
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: WIDTH,
        biHeight: height,
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    BITMAPINFO {
        bmiHeader: header,
        ..Default::default()
    }
}

/// A window on its own thread, like another app. Never takes the focus.
struct TestWindow {
    hwnd: HWND,
    thread: Option<JoinHandle<()>>,
    truths: Vec<Truth>,
}

impl TestWindow {
    fn open(draw: Draw, look: Look, style: WINDOW_STYLE, left: i32, top: i32) -> Self {
        crate::system::enable_dpi_awareness();
        let (pixels, truths) = scene(look);
        let (send, receive) = mpsc::channel();
        let thread = std::thread::spawn(move || unsafe {
            let hwnd = create(style, left, top);
            let _keep = present(hwnd, draw, &pixels);
            send.send(hwnd.0 as isize).unwrap();
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).as_bool() {
                if message.message == WM_APP {
                    break;
                }
                DispatchMessageW(&message);
                // GDI windows are repainted from the same pixels.
                if draw == Draw::Gdi {
                    blit(hwnd, &pixels);
                }
            }
            let _ = DestroyWindow(hwnd);
        });
        let hwnd = HWND(receive.recv().unwrap() as *mut _);
        std::thread::sleep(Duration::from_millis(400));
        Self {
            hwnd,
            thread: Some(thread),
            truths,
        }
    }

    /// Where the truths are on screen.
    fn truth_on_screen(&self, truth: &Truth) -> Area {
        let inside = client_area(self.hwnd).unwrap();
        Area {
            left: truth.area.left + inside.left,
            top: truth.area.top + inside.top,
            right: truth.area.right + inside.left,
            bottom: truth.area.bottom + inside.top,
        }
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = PostMessageW(Some(self.hwnd), WM_APP, WPARAM(0), LPARAM(0));
        }
        let _ = self.thread.take().unwrap().join();
    }
}

unsafe extern "system" fn test_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

fn create(style: WINDOW_STYLE, left: i32, top: i32) -> HWND {
    unsafe {
        let class = w!("AnyGuideReadingTest");
        RegisterClassW(&WNDCLASSW {
            style: CS_OWNDC,
            lpfnWndProc: Some(test_proc),
            lpszClassName: class,
            ..Default::default()
        });
        let mut size = RECT {
            left: 0,
            top: 0,
            right: WIDTH,
            bottom: HEIGHT,
        };
        AdjustWindowRect(&mut size, style, false).unwrap();
        let hwnd = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class,
            w!("Reading test"),
            style,
            left,
            top,
            size.right - size.left,
            size.bottom - size.top,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        // Behind everything, so it disturbs nobody and is tested covered.
        let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW;
        SetWindowPos(hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, flags).unwrap();
        hwnd
    }
}

/// Shows the scene in the given way. The result keeps graphics objects alive.
fn present(hwnd: HWND, draw: Draw, pixels: &[u8]) -> Option<IDXGISwapChain> {
    match draw {
        Draw::Gdi => blit(hwnd, pixels),
        Draw::Direct3D => return Some(direct3d(hwnd, pixels)),
        Draw::OpenGl => opengl(hwnd, pixels),
        Draw::Nothing => {}
    }
    None
}

fn blit(hwnd: HWND, pixels: &[u8]) {
    unsafe {
        let dc = GetDC(Some(hwnd));
        SetDIBitsToDevice(
            dc,
            0,
            0,
            WIDTH as u32,
            HEIGHT as u32,
            0,
            0,
            0,
            HEIGHT as u32,
            pixels.as_ptr().cast(),
            &bitmap_info(-HEIGHT),
            DIB_RGB_COLORS,
        );
        ReleaseDC(Some(hwnd), dc);
    }
}

/// The modern "flip" way, which bypasses the window's own surface.
fn direct3d(hwnd: HWND, pixels: &[u8]) -> IDXGISwapChain {
    let description = DXGI_SWAP_CHAIN_DESC {
        BufferDesc: DXGI_MODE_DESC {
            Width: WIDTH as u32,
            Height: HEIGHT as u32,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            ..Default::default()
        },
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 2,
        OutputWindow: hwnd,
        Windowed: true.into(),
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
        ..Default::default()
    };
    let (mut chain, mut device, mut context) = (None, None, None);
    unsafe {
        D3D11CreateDeviceAndSwapChain(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&description),
            Some(&mut chain),
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .unwrap();
        let (chain, context) = (chain.unwrap(), context.unwrap());
        for _ in 0..3 {
            let back: ID3D11Texture2D = chain.GetBuffer(0).unwrap();
            let row = WIDTH as u32 * 4;
            context.UpdateSubresource(&back, 0, None, pixels.as_ptr().cast(), row, 0);
            chain.Present(1, DXGI_PRESENT(0)).ok().unwrap();
        }
        chain
    }
}

fn opengl(hwnd: HWND, pixels: &[u8]) {
    const GL_BGRA: u32 = 0x80E1;
    unsafe {
        let dc = GetDC(Some(hwnd));
        let wanted = PIXELFORMATDESCRIPTOR {
            nSize: size_of::<PIXELFORMATDESCRIPTOR>() as u16,
            nVersion: 1,
            dwFlags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER,
            cColorBits: 32,
            ..Default::default()
        };
        SetPixelFormat(dc, ChoosePixelFormat(dc, &wanted), &wanted).unwrap();
        let context = wglCreateContext(dc).unwrap();
        wglMakeCurrent(dc, context).unwrap();
        for _ in 0..3 {
            glViewport(0, 0, WIDTH, HEIGHT);
            // From the top left corner downwards.
            glRasterPos2f(-1.0, 1.0);
            glPixelZoom(1.0, -1.0);
            glDrawPixels(
                WIDTH,
                HEIGHT,
                GL_BGRA,
                GL_UNSIGNED_BYTE,
                pixels.as_ptr().cast(),
            );
            glFinish();
            SwapBuffers(dc).unwrap();
        }
    }
}

struct Score {
    right: usize,
    total: usize,
    /// Furthest distance between a found centre and the real one.
    worst: f32,
    missed: Vec<String>,
}

/// A label counts only if its text is exact and its centre, where a click
/// would go, is inside the real text.
fn score(window: &TestWindow, spots: &[TextSpot], size: Option<i32>) -> Score {
    let centre = |a: &Area| {
        (
            (a.left + a.right) as f32 / 2.0,
            (a.top + a.bottom) as f32 / 2.0,
        )
    };
    let mut score = Score {
        right: 0,
        total: 0,
        worst: 0.0,
        missed: Vec::new(),
    };
    for truth in window
        .truths
        .iter()
        .filter(|t| size.is_none_or(|s| s == t.size))
    {
        let real = window.truth_on_screen(truth);
        let start = Area {
            right: real.left,
            bottom: real.top,
            ..real
        };
        // Nobody can see text that begins beyond the edge of the screen.
        if !is_on_a_monitor(start) {
            continue;
        }
        score.total += 1;
        let hit = spots.iter().find(|s| {
            let (x, y) = centre(&s.area);
            let inside = x >= real.left as f32
                && x < real.right as f32
                && y >= real.top as f32
                && y < real.bottom as f32;
            inside && s.text == truth.text
        });
        match hit {
            Some(spot) => {
                let ((x, y), (a, b)) = (centre(&spot.area), centre(&real));
                score.worst = score.worst.max((x - a).hypot(y - b));
                score.right += 1;
            }
            None => score
                .missed
                .push(format!("{} {}px", truth.text, truth.size)),
        }
    }
    score
}

fn english() -> OcrEngine {
    engine("en-US").unwrap()
}

#[test]
#[ignore = "opens windows"]
fn live_every_kind_of_window_is_read() {
    for draw in [Draw::Gdi, Draw::Direct3D, Draw::OpenGl] {
        for look in [DARK, LIGHT, SOFT] {
            let window = TestWindow::open(draw, look, WS_OVERLAPPEDWINDOW, 150, 120);
            let started = Instant::now();
            let picture = capture(window.hwnd).unwrap();
            let captured = started.elapsed().as_millis();
            let spots = read(&picture, &english(), ZOOM).unwrap();
            let all = started.elapsed().as_millis();
            let s = score(&window, &spots, None);
            println!(
                "{draw:?} {look:?}: {}/{} right, worst centre {:.1} px, capture {captured} ms, \
                 all {all} ms, missed {:?}",
                s.right, s.total, s.worst, s.missed
            );
            assert!(s.right * 100 >= s.total * 90);
        }
    }
}

#[test]
#[ignore = "opens windows"]
fn live_zoom_is_worth_it() {
    for look in [DARK, LIGHT, SOFT] {
        let window = TestWindow::open(Draw::Gdi, look, WS_OVERLAPPEDWINDOW, 150, 120);
        let picture = capture(window.hwnd).unwrap();
        for zoom in [1.0, 1.5, 2.0, 2.5, 3.0, 4.0] {
            let started = Instant::now();
            let spots = read(&picture, &english(), zoom).unwrap();
            let time = started.elapsed().as_millis();
            let by_size: Vec<String> = SIZES
                .iter()
                .map(|&size| {
                    let s = score(&window, &spots, Some(size));
                    format!("{size}px {}/{}", s.right, s.total)
                })
                .collect();
            let s = score(&window, &spots, None);
            println!(
                "{} ink {:06X} x{zoom}: {}/{} in {time} ms, worst {:.1} px, {}",
                look.font,
                look.ink,
                s.right,
                s.total,
                s.worst,
                by_size.join(", ")
            );
            if zoom == 1.0 || zoom == ZOOM {
                println!("    missed {:?}", s.missed);
            }
        }
    }
}

#[test]
#[ignore = "opens windows"]
fn live_positions_hold_everywhere() {
    // The second monitor, across the edge between two, partly off the left
    // edge at negative coordinates, without a frame, and maximised.
    let places = [
        (WS_OVERLAPPEDWINDOW, 2100, 200),
        (WS_OVERLAPPEDWINDOW, 1500, 100),
        (WS_OVERLAPPEDWINDOW, -300, 150),
        (WS_POPUP, 200, 100),
        (WS_OVERLAPPEDWINDOW | WS_MAXIMIZE, 0, 0),
    ];
    for (style, left, top) in places {
        let window = TestWindow::open(Draw::Gdi, LIGHT, style, left, top);
        let spots = read_text_in(window.hwnd, "en-US").unwrap();
        let s = score(&window, &spots, None);
        println!(
            "{style:?} at {left},{top} {:?}: {}/{} right, worst centre {:.1} px",
            frame_area(window.hwnd).unwrap(),
            s.right,
            s.total,
            s.worst
        );
        assert!(s.right * 100 >= s.total * 90, "missed {:?}", s.missed);
    }
}

#[test]
#[ignore = "opens windows"]
fn live_unreadable_windows_say_why() {
    let window = TestWindow::open(Draw::Nothing, DARK, WS_OVERLAPPEDWINDOW, 150, 120);
    let why = |hwnd| read_text_in(hwnd, "en-US").unwrap_err().to_string();
    let empty = why(window.hwnd);
    println!("{empty}");
    assert!(empty.contains("flat colour"));
    unsafe { SetWindowDisplayAffinity(window.hwnd, WDA_MONITOR) }.unwrap();
    let protected = why(window.hwnd);
    println!("{protected}");
    assert!(protected.contains("does not allow"));
    unsafe {
        SetWindowDisplayAffinity(window.hwnd, WDA_NONE).unwrap();
        let _ = ShowWindow(window.hwnd, SW_SHOWMINNOACTIVE);
    }
    let minimised = why(window.hwnd);
    println!("{minimised}");
    assert!(minimised.contains("minimised"));
    let hwnd = window.hwnd;
    drop(window);
    let closed = why(hwnd);
    println!("{closed}");
    assert!(closed.contains("no longer open"));
}
