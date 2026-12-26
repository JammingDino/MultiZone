//! "Updating your library", while an update of a very large library keeps the app from starting (`db::upgrade_copy`).
//!
//! The page can't say it: its files are served from the main thread, which is busy starting the app. So it is drawn over
//! the main window by the system, on the plain background of the theme, and stays until the page has its first picture up
//! (`reveal`), so nothing goes dark in between. An update that is quick shows nothing.

use std::future::Future;
use std::time::Duration;
use tauri::{AppHandle, Runtime};

const PATIENCE: Duration = Duration::from_secs(1);
#[cfg(any(target_os = "macos", windows))]
const WORDS: &str = "Updating your library";

/// `start`, with the words up from `PATIENCE` on if it is an update that takes the time.
pub async fn told<T>(app: &AppHandle, start: impl Future<Output = T>) -> T {
    slow(start, PATIENCE, crate::db::upgrade_copy::upgrading, show(app)).await
}

async fn slow<T>(start: impl Future<Output = T>, patience: Duration, upgrading: impl Fn() -> bool, show: impl Future<Output = ()>) -> T {
    let mut start = std::pin::pin!(start);
    if let Ok(done) = tokio::time::timeout(patience, &mut start).await {
        return done;
    }
    if upgrading() {
        show.await;
    }
    start.await
}

/// The background and the muted text of the theme `row` (the `theme` setting).
fn colours(row: &serde_json::Value) -> [[u8; 3]; 2] {
    use crate::theme::{DARK_BASE, LIGHT_BASE};
    let light = row["mode"] == "light";
    let (base, own) = if light { (LIGHT_BASE, &row["colorsLight"]) } else { (DARK_BASE, &row["colorsDark"]) };
    let rgb = |hex: &str| {
        let n = u32::from_str_radix(hex.strip_prefix('#').filter(|h| h.len() == 6)?, 16).ok()?;
        Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
    };
    [("bg", base[0]), ("textMuted", base[5])].map(|(k, or)| own[k].as_str().and_then(rgb).or_else(|| rgb(or)).unwrap_or_default())
}

async fn show(app: &AppHandle) {
    // A connection of its own: the app's is not there yet. Not for long, or the copy waits for it.
    let read = async {
        let file = crate::util::data_dir(app).ok()?.join("multizone.db");
        let one = sqlx::sqlite::SqliteConnectOptions::new().filename(file).read_only(true).busy_timeout(Duration::from_millis(200));
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect_with(one).await.ok()?;
        let browser = crate::remote::local::read_mode(&db).await;
        let restore = crate::limit_resume::app_setting(&db, "restoreWindow").await.as_bool().unwrap_or(true);
        let theme: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'theme'").fetch_optional(&db).await.ok()?;
        db.close().await;
        Some((browser, restore, colours(&theme.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default())))
    };
    let Some((false, restore, [bg, ink])) = read.await else { return };
    tracing::info!("the update takes a while: saying so");
    cover::up(app, restore, bg, ink);
}

/// The page has its first picture up, or the app can't start.
pub fn over<R: Runtime>(app: &AppHandle<R>) {
    cover::down(app);
}

/// The words are up in the main window itself, which is in view then and stays so.
pub fn in_window() -> bool {
    cfg!(target_os = "macos") && cover::UP.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(target_os = "macos")]
mod cover {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSColor, NSFont, NSTextField, NSWindow};
    use objc2_foundation::{NSPoint, NSString};
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use tauri::{AppHandle, Manager, Runtime};

    pub static UP: AtomicBool = AtomicBool::new(false);
    // AppKit's, so the main thread's.
    thread_local!(static COVER: RefCell<Vec<objc2::rc::Retained<NSTextField>>> = const { RefCell::new(Vec::new()) });

    /// Called by `setup`, on the main thread, which then goes back to waiting: drawn here and now, or it never is.
    pub fn up(app: &AppHandle, restore: bool, bg: [u8; 3], ink: [u8; 3]) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        crate::window_bounds::restore(app, restore);
        let Some(w) = app.get_webview_window("main") else { return };
        let Ok(ns) = w.ns_window() else { return };
        // SAFETY: the window's own NSWindow, on the main thread, alive while `w` is.
        let ns = unsafe { &*ns.cast::<NSWindow>() };
        let Some(content) = ns.contentView() else { return };
        let colour = |[r, g, b]: [u8; 3]| NSColor::colorWithSRGBRed_green_blue_alpha(f64::from(r) / 255., f64::from(g) / 255., f64::from(b) / 255., 1.);
        let cover = NSTextField::labelWithString(&NSString::new(), mtm);
        cover.setDrawsBackground(true);
        cover.setBackgroundColor(Some(&colour(bg)));
        let all = content.bounds();
        cover.setFrame(all);
        let words = NSTextField::labelWithString(&NSString::from_str(super::WORDS), mtm);
        words.setFont(Some(&NSFont::systemFontOfSize(13.)));
        words.setTextColor(Some(&colour(ink)));
        words.sizeToFit();
        let size = words.frame().size;
        words.setFrameOrigin(NSPoint::new(((all.size.width - size.width) / 2.).round(), ((all.size.height - size.height) / 2.).round()));
        // Side by side: a text field doesn't draw what is put inside it.
        content.addSubview(&cover);
        content.addSubview(&words);
        COVER.set(vec![cover, words]);
        UP.store(true, Relaxed);
        let _ = w.show();
        ns.displayIfNeeded();
        objc2_quartz_core::CATransaction::flush();
    }

    pub fn down<R: Runtime>(app: &AppHandle<R>) {
        if UP.swap(false, Relaxed) {
            let _ = app.run_on_main_thread(|| {
                COVER.take().iter().for_each(|v| v.removeFromSuperview());
            });
        }
    }
}

/// A plain window of its own over where the main one will be, with a thread to keep it alive: the main window has a
/// see-through surface, which what Windows draws by itself does not cover.
#[cfg(windows)]
mod cover {
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
    use std::sync::OnceLock;
    use tauri::{AppHandle, Manager, Runtime};
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Gdi::{BeginPaint, CreateFontIndirectW, CreateSolidBrush, DrawTextW, EndPaint, FillRect, SelectObject, SetBkMode, SetTextColor, DT_CENTER, DT_SINGLELINE, DT_VCENTER, LOGFONTW, PAINTSTRUCT, TRANSPARENT};
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW, PostThreadMessageW, RegisterClassW, MSG, WM_PAINT, WM_QUIT, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE};
    use windows_core::w;

    pub static UP: AtomicBool = AtomicBool::new(false);
    static THREAD: AtomicU32 = AtomicU32::new(0);
    /// Background, ink, and the letters' height in pixels.
    static LOOK: OnceLock<(COLORREF, COLORREF, i32)> = OnceLock::new();

    pub fn up(app: &AppHandle, restore: bool, bg: [u8; 3], ink: [u8; 3]) {
        let Some(main) = app.get_webview_window("main") else { return };
        // Unseen first: putting back a maximised window shows it.
        crate::reveal::see(&main, false);
        crate::window_bounds::restore(app, restore);
        let (Ok(at), Ok(size), Ok(scale)) = (main.inner_position(), main.inner_size(), main.scale_factor()) else { return };
        let colour = |[r, g, b]: [u8; 3]| COLORREF(u32::from_le_bytes([r, g, b, 0]));
        if LOOK.set((colour(bg), colour(ink), (13. * scale).round() as i32)).is_err() {
            return;
        }
        UP.store(true, Relaxed);
        std::thread::spawn(move || {
            // SAFETY: a window class and a window of ours, made, drawn and taken down by this one thread.
            unsafe {
                THREAD.store(windows::Win32::System::Threading::GetCurrentThreadId(), Relaxed);
                let class = WNDCLASSW { lpfnWndProc: Some(draw), lpszClassName: w!("MultiZoneUpdating"), ..Default::default() };
                RegisterClassW(&class);
                let made = CreateWindowExW(WS_EX_TOOLWINDOW, class.lpszClassName, w!("Updating your library"), WS_POPUP | WS_VISIBLE, at.x, at.y, size.width as i32, size.height as i32, None, None, None, None);
                if made.is_err() {
                    return;
                }
                let mut msg = MSG::default();
                // Taken down meanwhile: its message may have come before there was a queue for it.
                while UP.load(Relaxed) && GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    DispatchMessageW(&msg);
                }
            }
        });
    }

    extern "system" fn draw(win: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        // SAFETY: plain GDI calls on the window this procedure is called for, with locals of ours.
        unsafe {
            let (WM_PAINT, Some(&(bg, ink, px))) = (msg, LOOK.get()) else { return DefWindowProcW(win, msg, wp, lp) };
            let mut ps = PAINTSTRUCT::default();
            let mut all = Default::default();
            let dc = BeginPaint(win, &mut ps);
            let _ = GetClientRect(win, &mut all);
            // Drawn once or twice in the life of the app: the brush and the font go with it.
            FillRect(dc, &all, CreateSolidBrush(bg));
            let mut font = LOGFONTW { lfHeight: -px, ..Default::default() };
            for (to, from) in font.lfFaceName.iter_mut().zip("Segoe UI".encode_utf16()) {
                *to = from;
            }
            SelectObject(dc, CreateFontIndirectW(&font).into());
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, ink);
            let mut words: Vec<u16> = super::WORDS.encode_utf16().collect();
            DrawTextW(dc, &mut words, &mut all, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            let _ = EndPaint(win, &ps);
            LRESULT(0)
        }
    }

    pub fn down<R: Runtime>(_: &AppHandle<R>) {
        if UP.swap(false, Relaxed) {
            // SAFETY: a message to a thread of ours; one that is gone is an error, no more.
            let _ = unsafe { PostThreadMessageW(THREAD.load(Relaxed), WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod cover {
    pub static UP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    pub fn up(_: &tauri::AppHandle, _: bool, _: [u8; 3], _: [u8; 3]) {}
    pub fn down<R: tauri::Runtime>(_: &tauri::AppHandle<R>) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[tokio::test]
    async fn only_an_update_that_takes_its_time_says_so() {
        let ms = Duration::from_millis;
        for (takes, upgrading, said) in [(0, true, false), (80, true, true), (80, false, false)] {
            let up = Cell::new(false);
            let start = async { tokio::time::sleep(ms(takes)).await; up.get() };
            assert_eq!(slow(start, ms(20), || upgrading, async { up.set(true) }).await, said, "{takes} ms, an update: {upgrading}");
            assert_eq!(up.get(), said);
        }
    }

    #[test]
    fn the_colours_are_the_themes() {
        let dark = [[0x0b, 0x0d, 0x10], [0x8b, 0x92, 0x9e]];
        assert_eq!(colours(&serde_json::Value::Null), dark);
        assert_eq!(colours(&serde_json::json!({ "mode": "light", "colorsLight": { "bg": "#102030" }, "colorsDark": { "bg": "#ffffff" } })), [[0x10, 0x20, 0x30], [0x5b, 0x65, 0x73]]);
        assert_eq!(colours(&serde_json::json!({ "colorsDark": { "bg": "teal" } })), dark);
    }
}
