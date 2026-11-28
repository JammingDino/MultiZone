//! The OS screen locking closes the chat unlocks made at this machine — the
//! window's and its browser tabs' — as hiding the window to the tray does
//! (`chat_lock::screen_locked`). Whoever unlocks the screen next meets the
//! chat locks again. A paired phone keeps its own unlocks: it is not this
//! screen, and it has its own idle time.
//!
//! - macOS: the `com.apple.screenIsLocked` distributed notification, observed
//!   through CoreFoundation (already linked; no crate added).
//! - Windows: `WM_WTSSESSION_CHANGE` / `WTS_SESSION_LOCK`, after
//!   `WTSRegisterSessionNotification` on the main window, read by a subclass of
//!   its window procedure (comctl32), so wry's own procedure is left as it is.
//! - Linux: not yet; there is no one signal across desktops (logind's `Lock`
//!   over D-Bus is the nearest).

use tauri::AppHandle;

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::{c_char, c_void};
    use std::sync::OnceLock;
    use tauri::AppHandle;

    type CFRef = *const c_void;
    type Callback = extern "C" fn(CFRef, *mut c_void, CFRef, CFRef, CFRef);

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFNotificationCenterGetDistributedCenter() -> CFRef;
        fn CFNotificationCenterAddObserver(
            center: CFRef,
            observer: *const c_void,
            callback: Callback,
            name: CFRef,
            object: CFRef,
            suspension: isize,
        );
        fn CFStringCreateWithCString(alloc: CFRef, s: *const c_char, encoding: u32) -> CFRef;
    }
    const UTF8: u32 = 0x0800_0100;
    /// Delivered even while the app is in the background, which it usually
    /// is when the screen locks.
    const DELIVER_IMMEDIATELY: isize = 4;

    static APP: OnceLock<AppHandle> = OnceLock::new();

    extern "C" fn on_locked(_: CFRef, _: *mut c_void, _: CFRef, _: CFRef, _: CFRef) {
        if let Some(app) = APP.get() {
            crate::chat_lock::screen_locked(app);
        }
    }

    fn observe(name: &std::ffi::CStr) {
        // SAFETY: CoreFoundation calls with a static C string; the CFString is
        // kept for the life of the process, as the observer is.
        unsafe {
            let name = CFStringCreateWithCString(std::ptr::null(), name.as_ptr(), UTF8);
            CFNotificationCenterAddObserver(
                CFNotificationCenterGetDistributedCenter(),
                std::ptr::null(),
                on_locked,
                name,
                std::ptr::null(),
                DELIVER_IMMEDIATELY,
            );
        }
    }

    /// Called from `setup`, on the main thread, whose run loop delivers the
    /// notification.
    pub fn init(app: &AppHandle) {
        if APP.set(app.clone()).is_err() {
            return;
        }
        observe(c"com.apple.screenIsLocked");
        // A dev build also answers a name of its own, so the harness can post
        // it without telling every app on the machine the screen locked.
        #[cfg(debug_assertions)]
        observe(c"dev.multizone.test.screenIsLocked");
    }
}

#[cfg(windows)]
mod imp {
    use std::sync::OnceLock;
    use tauri::{AppHandle, Manager};

    type SubclassProc = unsafe extern "system" fn(isize, u32, usize, isize, usize, usize) -> isize;

    #[link(name = "wtsapi32")]
    extern "system" {
        fn WTSRegisterSessionNotification(hwnd: isize, flags: u32) -> i32;
    }
    #[link(name = "comctl32")]
    extern "system" {
        fn SetWindowSubclass(hwnd: isize, proc_: SubclassProc, id: usize, data: usize) -> i32;
        fn DefSubclassProc(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
    }
    const NOTIFY_FOR_THIS_SESSION: u32 = 0;
    const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
    const WTS_SESSION_LOCK: usize = 0x7;
    const SUBCLASS_ID: usize = 0x4D5A_4C4B; // "MZLK"

    static APP: OnceLock<AppHandle> = OnceLock::new();

    unsafe extern "system" fn proc_(hwnd: isize, msg: u32, wparam: usize, lparam: isize, _: usize, _: usize) -> isize {
        if msg == WM_WTSSESSION_CHANGE && wparam == WTS_SESSION_LOCK {
            if let Some(app) = APP.get() {
                crate::chat_lock::screen_locked(app);
            }
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }

    /// Called from `setup`, on the thread that owns the main window, as
    /// `SetWindowSubclass` requires.
    pub fn init(app: &AppHandle) {
        let Some(hwnd) = app.get_webview_window("main").and_then(|w| w.hwnd().ok()).map(|h| h.0 as isize) else {
            return;
        };
        if APP.set(app.clone()).is_err() {
            return;
        }
        // SAFETY: the main window's own handle, on its own thread; the
        // subclass lives as long as the window does.
        unsafe {
            if SetWindowSubclass(hwnd, proc_, SUBCLASS_ID, 0) == 0
                || WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) == 0
            {
                tracing::warn!("no screen-lock relock: the session notification could not be registered");
            }
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
    pub fn init(_: &tauri::AppHandle) {}
}

pub fn init(app: &AppHandle) {
    imp::init(app);
}
