//! A window nobody can see costs nothing to draw.
//!
//! Hiding to the tray (0.18) and minimising both hide the *window*, but on
//! Windows nothing tells WebView2: wry skips the resize on a minimise and Tauri's
//! `hide()` is a plain `ShowWindow`. So the page went on believing it was on
//! screen — `document.hidden` false, animation frames at the monitor's refresh
//! rate, CSS animations composited — and an app left in the tray overnight spent
//! the night drawing a background effect for nobody.
//!
//! Here the webview is told directly: invisible while the window is hidden or
//! minimised, which stops rendering and lets Chromium throttle the page's timers,
//! and asked to keep its memory low while it is. Nothing the backend does lives in
//! the page — streams, tools and scheduled runs carry on — and the page itself
//! still runs, just slowly: stream events drain within a second, which nobody is
//! there to see anyway.
//!
//! The failure to avoid is the opposite one: a window on screen with its webview
//! still marked invisible is a blank window. So every way back — the tray, a
//! second launch, the taskbar, any focus — marks it visible again, and a redundant
//! "visible" is free.

//! Between the two is a window covered by another one. macOS tells the page it can't be seen; Windows does not. There the
//! page is only told (`window-covered`), so that what moves for show stops, and never made invisible: one that is wrongly
//! thought covered then has a still background, not a blank window.

use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Manager, Runtime, Window, WindowEvent};

static HIDDEN: AtomicBool = AtomicBool::new(false);

/// Follow the main window's visibility from its events.
pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if window.label() != "main" {
        return;
    }
    match event {
        WindowEvent::Resized(_) => {
            let minimized = window.is_minimized().unwrap_or(false);
            let visible = window.is_visible().unwrap_or(true);
            let hidden = minimized || !visible;
            // A drag of the window's edge is a stream of these; only a change
            // of state is worth a call into the webview.
            if hidden || HIDDEN.load(Ordering::Relaxed) {
                set_hidden(window.app_handle(), hidden);
            }
        }
        WindowEvent::Focused(true) => set_hidden(window.app_handle(), false),
        #[cfg(windows)]
        WindowEvent::Focused(false) => watch_cover(window),
        _ => {}
    }
}

/// While the window is not the one being worked in, look once a second whether any of it shows, and tell the page when that changes.
#[cfg(windows)]
fn watch_cover<R: Runtime>(window: &Window<R>) {
    use tauri::Emitter;
    static WATCHING: AtomicBool = AtomicBool::new(false);
    if WATCHING.swap(true, Ordering::Relaxed) {
        return;
    }
    let window = window.clone();
    tauri::async_runtime::spawn(async move {
        let mut said = false;
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            let focused = window.is_focused().unwrap_or(true);
            let now = !focused && (HIDDEN.load(Ordering::Relaxed) || covered(&window));
            if now != said {
                said = now;
                let _ = window.emit_to(window.label(), "window-covered", now);
            }
            if focused {
                break;
            }
        }
        WATCHING.store(false, Ordering::Relaxed);
    });
}

/// Whether other windows lie over every one of 64 points spread across this one.
#[cfg(windows)]
fn covered<R: Runtime>(window: &Window<R>) -> bool {
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetWindowRect, WindowFromPoint, GA_ROOT};
    const N: i32 = 8;
    let Ok(hwnd) = window.hwnd() else { return false };
    let mut r = RECT::default();
    // SAFETY: plain queries about windows, with a rectangle of ours to fill in; a window that has gone answers with an error or none.
    unsafe {
        GetWindowRect(hwnd, &mut r).is_ok()
            && (0..N * N).all(|i| {
                let at = |from: i32, to: i32, k: i32| from + (to - from) * (2 * k + 1) / (2 * N);
                GetAncestor(WindowFromPoint(POINT { x: at(r.left, r.right, i % N), y: at(r.top, r.bottom, i / N) }), GA_ROOT) != hwnd
            })
    }
}

/// Mark the main window's webview hidden or shown. Cheap to repeat.
pub fn set_hidden<R: Runtime>(app: &AppHandle<R>, hidden: bool) {
    // Showing is always applied, even when we think it already is: the cost of
    // a stale flag the wrong way round is a blank window. The flag is only
    // recorded once there is a webview to apply it to: a window created hidden
    // (browser mode, 0.21) reports itself hidden before its webview exists, and
    // recording that would skip the call that later could have applied it.
    let Some(webview) = app.get_webview_window("main") else { return };
    if HIDDEN.swap(hidden, Ordering::Relaxed) == hidden && hidden {
        return;
    }
    apply(&webview, hidden);
    if hidden {
        give_back();
    }
}

/// Hand memory the app has freed back to the system. Opening a big board or a long chat leaves the allocator holding tens
/// of MB it no longer uses; macOS takes it back only under pressure, so it showed as the app's own for good.
/// shortcut: macOS only; Windows' process heap (`HeapCompact`) was not tried, because it could not be measured here.
fn give_back() {
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
        }
        // SAFETY: libSystem's own call; a null zone means every zone, and a goal of 0 means as much as it can.
        let freed = unsafe { malloc_zone_pressure_relief(std::ptr::null_mut(), 0) };
        tracing::debug!("gave back {} KB on hiding", freed / 1024);
    }
}

#[cfg(windows)]
fn apply<R: Runtime>(webview: &tauri::WebviewWindow<R>, hidden: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows_core::Interface;

    let _ = webview.with_webview(move |platform| {
        let controller = platform.controller();
        // SAFETY: plain COM calls on the controller wry created, made on the
        // thread `with_webview` runs us on (the one that owns it).
        unsafe {
            if let Err(e) = controller.SetIsVisible(!hidden) {
                tracing::debug!("webview visibility: {e}");
            }
            // The memory hint arrived in a later runtime (ICoreWebView2_19);
            // an older one simply does not get it.
            if let Ok(core) = controller.CoreWebView2() {
                if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                    let level = if hidden {
                        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
                    } else {
                        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
                    };
                    let _ = core19.SetMemoryUsageTargetLevel(level);
                }
            }
        }
    });
}

/// Elsewhere the platform webview already follows its window.
#[cfg(not(windows))]
fn apply<R: Runtime>(_webview: &tauri::WebviewWindow<R>, _hidden: bool) {}
