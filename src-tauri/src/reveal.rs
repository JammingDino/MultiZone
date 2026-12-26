//! A window appears once its page has drawn something, so it never stands there as an empty colour.
//!
//! It is open from the start and only can't be seen: alpha 0 on macOS, cloaked by the window manager on Windows. Leaving
//! it hidden would not do. WebKit gives the page of a hidden window no frames and a ninth of its timers, so the first
//! picture would still come after the window; and on Windows, putting a hidden window back to maximised shows it.

use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Manager, Runtime, WebviewWindow};

/// A page that never says it has drawn (a broken bundle, a very slow machine) gets its window anyway.
const LATEST: Duration = Duration::from_secs(3);

/// The windows open but not to be seen yet, by label.
static WAITING: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn wait(label: &str) {
    WAITING.lock().unwrap().push(label.into());
}

/// Whether the window was still waiting; it isn't any more.
fn done(label: &str) -> bool {
    let mut all = WAITING.lock().unwrap();
    let before = all.len();
    all.retain(|l| l != label);
    all.len() < before
}

async fn never_drawn(label: &str, latest: Duration) -> bool {
    tokio::time::sleep(latest).await;
    done(label)
}

/// Keep Edge from acting on its own keys in `w`: load the page again, find, print, move by a text cursor. The page still gets the key.
/// The page holds them too (src/lib/keyboard.ts), but hears nothing of a key pressed inside a previewed file's frame. A developer keeps them.
pub fn hold_browser_keys<R: Runtime>(w: &WebviewWindow<R>) {
    #[cfg(windows)]
    if !cfg!(debug_assertions) {
        use webview2_com::{AcceleratorKeyPressedEventHandler, Microsoft::Web::WebView2::Win32::ICoreWebView2AcceleratorKeyPressedEventArgs2};
        use windows_core::Interface;
        let _ = w.with_webview(|platform| {
            let handler = AcceleratorKeyPressedEventHandler::create(Box::new(|_, args| {
                let Some(args) = args else { return Ok(()) };
                let mut key = 0u32;
                // SAFETY: plain COM calls on the arguments WebView2 handed this callback, on its own thread, filling in a local of ours.
                unsafe {
                    args.VirtualKey(&mut key)?;
                    // F3, F5, F7, and F, G, P and R: a letter comes here only with Ctrl or Alt. An older WebView2 can't be asked.
                    if [0x72, 0x74, 0x76, 0x46, 0x47, 0x50, 0x52].contains(&key) {
                        if let Ok(args) = args.cast::<ICoreWebView2AcceleratorKeyPressedEventArgs2>() {
                            args.SetIsBrowserAcceleratorKeyEnabled(false)?;
                        }
                    }
                }
                Ok(())
            }));
            let mut token = 0i64;
            // SAFETY: as above, on the controller wry made.
            let _ = unsafe { platform.controller().add_AcceleratorKeyPressed(&handler, &mut token) };
        });
    }
    #[cfg(not(windows))]
    let _ = w;
}

/// Keep `w` out of sight until its page has drawn. Call it before the window is shown.
pub fn veil<R: Runtime>(w: &WebviewWindow<R>) {
    wait(w.label());
    if !(w.label() == "main" && crate::updating::in_window()) {
        see(w, false);
    }
    let w = w.clone();
    tauri::async_runtime::spawn(async move {
        if never_drawn(w.label(), LATEST).await {
            tracing::warn!("window {} never said it had drawn; showing it as it is", w.label());
            appear(&w);
        }
    });
}

/// Let the window be seen now, if it is still waiting.
pub fn now<R: Runtime>(app: &AppHandle<R>, label: &str) {
    if done(label) {
        if let Some(w) = app.get_webview_window(label) {
            appear(&w);
        }
    }
}

fn appear<R: Runtime>(w: &WebviewWindow<R>) {
    see(w, true);
    if w.label() == "main" {
        crate::updating::over(w.app_handle());
        crate::perf::mark("shown");
    }
}

/// The page has its first picture up (src/lib/bootSplash.ts). Not async, so it is carried out by the time it answers.
#[tauri::command(root = "crate")]
pub fn window_drawn(window: WebviewWindow) {
    now(window.app_handle(), window.label());
}

pub fn see<R: Runtime>(w: &WebviewWindow<R>, seen: bool) {
    let win = w.clone();
    let _ = w.run_on_main_thread(move || {
        #[cfg(target_os = "macos")]
        if let Ok(ns) = win.ns_window() {
            // SAFETY: the window's own NSWindow, on the main thread, alive while `win` is.
            unsafe { &*ns.cast::<objc2_app_kit::NSWindow>() }.setAlphaValue(if seen { 1.0 } else { 0.0 });
        }
        #[cfg(windows)]
        if let Ok(hwnd) = win.hwnd() {
            use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CLOAK};
            let cloak = windows_core::BOOL::from(!seen);
            // SAFETY: one BOOL of ours, whose size is given, for a window of ours.
            let _ = unsafe { DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, std::ptr::from_ref(&cloak).cast(), std::mem::size_of_val(&cloak) as u32) };
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        let _ = (win, seen);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_page_that_never_draws_still_gets_its_window_and_one_that_did_is_left_alone() {
        let soon = Duration::from_millis(5);
        wait("w-never");
        assert!(never_drawn("w-never", soon).await, "nobody reported: the timer shows it");
        assert!(!done("w-never"), "once");
        wait("w-drew");
        assert!(done("w-drew"), "the page reports");
        assert!(!never_drawn("w-drew", soon).await, "then the timer has nothing to do");
    }
}
