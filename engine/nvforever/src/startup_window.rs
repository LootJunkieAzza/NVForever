//! [design] A native progress window while the startup worker reads game data.
//! The Bevy window takes over after preparation. A save handoff already has a cover.

use crate::crash::{self, StartupCancellation};
use fnv_util::words::tr;
use nvf_play::load_task::LoadTask;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const PUMP_INTERVAL: Duration = Duration::from_millis(16);
const BACKGROUND: [u8; 3] = [17, 21, 29];
const SPINNER_COLOR: [u8; 3] = [242, 186, 102];
const SPINNER_TRACK: [u8; 3] = [49, 55, 65];
const SPINNER_PERIOD: Duration = Duration::from_millis(1100);
const WIDTH: i32 = 420;
const HEIGHT: i32 = 290;

pub(crate) fn prepare<T: Send + 'static>(
    show: bool,
    work: impl FnOnce(Option<StartupCancellation>) -> T + Send + 'static,
) -> Result<Option<T>, String> {
    let window = show.then(StartupWindow::new);
    let cancellation = window.as_ref().map(|_| StartupCancellation::default());
    let worker_cancellation = cancellation.clone();
    let mut task = LoadTask::spawn("nvf-startup", move || work(worker_cancellation))?;
    loop {
        if let Some(window) = &window {
            if !window.dispatch() {
                cancellation.as_ref().expect("visible startup has cancellation").cancel();
                return Ok(None);
            }
        }
        if let Some(result) = task.poll()? {
            // Once the splash is gone, the worker can mark the log as an accepted
            // startup. It is safe to wait here because there is no window to pump.
            if window.is_some() {
                drop(window);
                std::thread::Builder::new().name("nvf-startup-log".into()).spawn(crash::accept_startup)
                    .map_err(|err| err.to_string())?.join().map_err(|_| "startup log writer failed".to_string())?;
            }
            return Ok(Some(result));
        }
        std::thread::sleep(PUMP_INTERVAL);
    }
}

struct StartupWindow(HWND);

impl StartupWindow {
    fn new() -> Self {
        let class = wide("NVForeverStartup");
        let title = splash_text();
        // Decode once, before the first paint.
        LOGO.get_or_init(Logo::decode);
        STARTED.get_or_init(Instant::now);
        // SAFETY: the buffers are terminated UTF-16 and all windows are used and
        // destroyed on their creating thread. Registered classes copy their name.
        let window = unsafe {
            let instance = GetModuleHandleW(null());
            // The executable's existing icon group, embedded by build.rs.
            let icon = LoadIconW(instance, std::ptr::without_provenance(1));
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                hIcon: icon,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                lpszClassName: class.as_ptr(),
                ..Default::default()
            };
            RegisterClassW(&wc);
            let mut work = RECT { left: 0, top: 0, right: GetSystemMetrics(SM_CXSCREEN), bottom: GetSystemMetrics(SM_CYSCREEN) };
            SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut work).cast(), 0);
            let style = WS_POPUP | WS_SYSMENU;
            CreateWindowExW(
                WS_EX_APPWINDOW,
                class.as_ptr(),
                title.as_ptr(),
                style | WS_VISIBLE,
                work.left + (work.right - work.left - WIDTH) / 2,
                work.top + (work.bottom - work.top - HEIGHT) / 2,
                WIDTH,
                HEIGHT,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };
        Self(window)
    }

    fn dispatch(&self) -> bool {
        if self.0.is_null() {
            return true;
        }
        // SAFETY: all Win32 calls are on the creating thread. PeekMessageW initializes
        // the message when it succeeds. Bound the batch so input cannot starve polling.
        unsafe {
            InvalidateRect(self.0, null(), 0);
            let mut message = MSG::default();
            for _ in 0..64 {
                if PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) == 0 {
                    break;
                }
                if message.message == WM_QUIT || (message.hwnd == self.0 && message.message == WM_CLOSE) {
                    return false;
                }
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            IsWindow(self.0) != 0
        }
    }
}

impl Drop for StartupWindow {
    fn drop(&mut self) {
        // SAFETY: this thread created the window and owns its lifetime.
        unsafe {
            if IsWindow(self.0) != 0 {
                DestroyWindow(self.0);
            }
        }
    }
}

fn splash_text() -> &'static [u16] {
    static TEXT: OnceLock<Vec<u16>> = OnceLock::new();
    TEXT.get_or_init(|| wide(tr("Loading NVForever...")))
}

static STARTED: OnceLock<Instant> = OnceLock::new();
static LOGO: OnceLock<Option<Logo>> = OnceLock::new();

struct Logo {
    width: i32,
    height: i32,
    bgra: Vec<u8>,
}

impl Logo {
    fn decode() -> Option<Self> {
        let (mut rgba, width, height) = crate::window_icon::icon_pixels().ok()?;
        for pixel in rgba.as_chunks_mut::<4>().0 {
            let alpha = u16::from(pixel[3]);
            for (channel, background) in pixel[..3].iter_mut().zip(BACKGROUND) {
                *channel = ((u16::from(*channel) * alpha + u16::from(background) * (255 - alpha) + 127) / 255) as u8;
            }
            pixel.swap(0, 2);
            pixel[3] = 0;
        }
        Some(Self { width: width.try_into().ok()?, height: height.try_into().ok()?, bgra: rgba })
    }
}

fn spinner_phase(elapsed: Duration) -> f32 {
    (elapsed.as_secs_f64() / SPINNER_PERIOD.as_secs_f64()).fract() as f32 * std::f32::consts::TAU
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

const fn rgb([r, g, b]: [u8; 3]) -> COLORREF {
    r as u32 | ((g as u32) << 8) | ((b as u32) << 16)
}

fn close_hitbox(width: i32) -> RECT {
    RECT { left: width - 48, top: 0, right: width, bottom: 44 }
}

unsafe extern "system" fn window_proc(hwnd: HWND, kind: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: Win32 supplied this HWND and the arguments for its message.
    unsafe {
        match kind {
            WM_ERASEBKGND => 1,
            WM_PAINT => { paint(hwnd); 0 }
            WM_LBUTTONUP => {
                let mut client = RECT::default();
                GetClientRect(hwnd, &mut client);
                let x = lparam as i16 as i32;
                let y = (lparam >> 16) as i16 as i32;
                let close = close_hitbox(client.right);
                if x >= close.left && x < close.right && y >= close.top && y < close.bottom {
                    DestroyWindow(hwnd);
                }
                0
            }
            WM_KEYDOWN if wparam == 0x1b => { DestroyWindow(hwnd); 0 }
            WM_CLOSE => { DestroyWindow(hwnd); 0 }
            _ => DefWindowProcW(hwnd, kind, wparam, lparam),
        }
    }
}

unsafe fn paint(hwnd: HWND) {
    // SAFETY: all DCs are used within this paint and GDI selections are restored
    // before deleting an owned bitmap or font.
    unsafe {
        let mut paint = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut paint);
        let mut client = RECT::default();
        GetClientRect(hwnd, &mut client);
        if !dc.is_null() && client.right > 0 && client.bottom > 0 {
            let buffer = CreateCompatibleDC(dc);
            let bitmap = CreateCompatibleBitmap(dc, client.right, client.bottom);
            if !buffer.is_null() && !bitmap.is_null() {
                let previous = SelectObject(buffer, bitmap);
                draw(buffer, client);
                BitBlt(dc, 0, 0, client.right, client.bottom, buffer, 0, 0, SRCCOPY);
                SelectObject(buffer, previous);
            } else {
                draw(dc, client);
            }
            if !bitmap.is_null() {
                DeleteObject(bitmap);
            }
            if !buffer.is_null() {
                DeleteDC(buffer);
            }
        }
        EndPaint(hwnd, &paint);
    }
}

unsafe fn draw(dc: HDC, client: RECT) {
    // SAFETY: the DC is owned by the current paint operation. Bitmap data and UTF-16
    // strings remain valid until the called GDI functions have copied or drawn them.
    unsafe {
        let center = client.right / 2;
        let brush = GetStockObject(DC_BRUSH);
        SetDCBrushColor(dc, rgb(BACKGROUND));
        FillRect(dc, &client, brush);

        if let Some(logo) = LOGO.get().and_then(Option::as_ref) {
            let size = 136;
            let longest = logo.width.max(logo.height);
            let width = logo.width * size / longest;
            let height = logo.height * size / longest;
            let bitmap = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: logo.width,
                    biHeight: -logo.height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            SetStretchBltMode(dc, HALFTONE);
            StretchDIBits(dc, center - width / 2, 37 + (size - height) / 2, width, height, 0, 0,
                logo.width, logo.height, logo.bgra.as_ptr().cast(), &bitmap, DIB_RGB_COLORS, SRCCOPY);
        }

        let old_brush = SelectObject(dc, brush);
        let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
        let angle = spinner_phase(STARTED.get().map_or(Duration::ZERO, Instant::elapsed));
        let count = 24;
        for i in (0..count).rev() {
            let turn = i as f32 / count as f32;
            let radians = angle - turn * std::f32::consts::TAU;
            let strength = (1.0 - turn * 1.6).max(0.0).powi(2);
            let color = std::array::from_fn(|channel| {
                let base = f32::from(SPINNER_TRACK[channel]);
                (base + (f32::from(SPINNER_COLOR[channel]) - base) * strength) as u8
            });
            let x = center + (radians.cos() * 15.0).round() as i32;
            let y = 199 + (radians.sin() * 15.0).round() as i32;
            SetDCBrushColor(dc, rgb(color));
            Ellipse(dc, x - 2, y - 2, x + 3, y + 3);
        }
        SelectObject(dc, old_pen);
        SelectObject(dc, old_brush);

        let font_name = wide("Segoe UI");
        let font = CreateFontW(-18, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0,
            CLEARTYPE_QUALITY as u32, 0, font_name.as_ptr());
        let previous = if font.is_null() { null_mut() } else { SelectObject(dc, font) };
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, rgb([235, 238, 244]));
        let line = splash_text();
        let mut label = RECT { left: 16, top: 230, right: client.right - 16, bottom: client.bottom - 17 };
        DrawTextW(dc, line.as_ptr(), -1, &mut label, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        SetTextColor(dc, rgb([168, 177, 193]));
        let mut close = close_hitbox(client.right);
        let cross = wide("\u{00d7}");
        DrawTextW(dc, cross.as_ptr(), -1, &mut close, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        if !font.is_null() {
            SelectObject(dc, previous);
            DeleteObject(font);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fnv_esm::{edit, LoadOrder, Schema};

    #[test]
    fn embedded_logo_decodes_to_opaque_dib_pixels() {
        let logo = Logo::decode().expect("the embedded project logo must decode");
        assert!(logo.width > 32 && logo.height > 32);
        assert_eq!(logo.bgra.len(), (logo.width * logo.height * 4) as usize);
        let pixels = logo.bgra.as_chunks::<4>().0;
        assert!(pixels.iter().all(|pixel| pixel[3] == 0));
        let [r, g, b] = BACKGROUND;
        assert!(pixels.contains(&[b, g, r, 0]), "transparent pixels match the splash backdrop");
        assert!(pixels.iter().any(|pixel| *pixel != [b, g, r, 0]), "the logo remains visible");
    }

    #[test]
    fn spinner_rotates_smoothly_and_wraps() {
        assert_eq!(spinner_phase(Duration::ZERO), 0.0);
        assert!((spinner_phase(SPINNER_PERIOD / 4) - std::f32::consts::FRAC_PI_2).abs() < 0.0001);
        assert!(spinner_phase(PUMP_INTERVAL) > 0.0);
        assert_eq!(spinner_phase(SPINNER_PERIOD), 0.0);
    }

    #[test]
    fn startup_worker_preserves_plugin_order_and_reports_skipped_files() {
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("nvf-startup-{}-{stamp}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let schema = Schema::default();
        let empty = LoadOrder::new(&[]).unwrap();
        for name in ["Base.esm", "Addon.esp"] {
            let authored = edit::NewPlugin { name: name.into(), ..Default::default() };
            let bytes = edit::write_plugin(&empty, &schema, &authored, &[], &[]).unwrap().bytes;
            std::fs::write(dir.join(name), bytes).unwrap();
        }
        let read = move |root: &std::path::Path| {
            let names = ["Base.esm".into(), "Absent.esp".into(), "Addon.esp".into()];
            let opened = crate::world::open_plugins(&names, |name| root.join(name));
            let order = LoadOrder::new(&opened.plugins).unwrap();
            let index = fnv_world::WorldIndex::build(&order, &schema);
            let names: Vec<_> = order.plugins.iter().map(|plugin| plugin.name.clone()).collect();
            (names, opened.dropped, index.cells.len())
        };
        let expected = read(&dir);
        let root = dir.clone();
        let actual = prepare(false, move |_| read(&root)).unwrap().unwrap();
        std::fs::remove_dir_all(dir).unwrap();

        assert_eq!(expected.0, ["Base.esm", "Addon.esp"]);
        assert_eq!(expected.1.len(), 1);
        assert!(expected.1[0].contains("Absent.esp"));
        assert_eq!(actual, expected);
    }
}
