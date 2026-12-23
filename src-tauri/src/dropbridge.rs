//! Real filesystem paths for things dropped on the window (0.19.3).
//!
//! The window runs with `dragDropEnabled: false` so the webview keeps its own
//! HTML5 drag-and-drop — the composer, the zone library and the settings import
//! all depend on DOM drop events. The cost is that a DOM `File` carries
//! contents and a name but never a path, and a dropped *folder* arrives as a
//! zero-byte `File` that nothing can use. Turning Tauri's native handler on
//! instead is not a fix: on Windows it replaces WebView2's drop handling
//! outright and every HTML5 drag stops working (tauri#15138, expected
//! behaviour per the maintainers).
//!
//! WebView2 has a supported way across: page script hands the dropped DOM
//! objects to the host with `chrome.webview.postMessageWithAdditionalObjects`,
//! and the host reads each one's path off `ICoreWebView2File` or
//! `ICoreWebView2FileSystemHandle` (WebView2 spec *WebMessageObjects*). This is
//! that host half. It only reports paths for objects the user actually
//! dropped — page script cannot mint a `File` with an arbitrary path — and it
//! grants nothing itself: what a path is *for* is decided by the caller
//! (`src/lib/dropPaths.ts`).
//!
//! Wry listens to the same `WebMessageReceived` event and tries to parse every
//! message as a Tauri IPC call, so each drop also logs one harmless "invalid
//! IPC request" warning from wry. Ours are recognised by their `mz-drop:`
//! prefix and that one line is the whole cost of sharing the channel.

use serde::Serialize;

/// Event the frontend waits on, carrying the token it posted.
#[cfg(windows)]
pub const EVENT: &str = "mz-drop-paths";
/// Prefix of the web message a drop posts; the rest is the drop's token.
#[cfg(any(windows, test))]
const PREFIX: &str = "mz-drop:";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DroppedPath {
    pub path: String,
    /// From the filesystem, not the DOM: the DOM's idea of a directory entry is
    /// exactly the part of a drop that cannot be trusted to carry through.
    pub is_dir: bool,
}

#[cfg(windows)]
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DropPaths {
    token: String,
    paths: Vec<DroppedPath>,
}

/// The token a message carries when it is one of ours.
#[cfg(any(windows, test))]
fn token_of(message: &str) -> Option<&str> {
    message.strip_prefix(PREFIX).filter(|t| !t.is_empty() && t.len() <= 64)
}

fn describe(path: String) -> Option<DroppedPath> {
    let path = path.trim().to_string();
    if path.is_empty() {
        return None;
    }
    let is_dir = std::fs::metadata(&path).map(|m| m.is_dir()).ok()?;
    Some(DroppedPath { path, is_dir })
}

/// Register the bridge on the main window. Once, from `setup`.
#[cfg(windows)]
pub fn init<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri::{Emitter, Manager};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2File, ICoreWebView2FileSystemHandle,
        ICoreWebView2WebMessageReceivedEventArgs2, COREWEBVIEW2_PERMISSION_KIND,
        COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ, COREWEBVIEW2_PERMISSION_STATE_ALLOW,
    };
    use webview2_com::{take_pwstr, PermissionRequestedEventHandler, WebMessageReceivedEventHandler};
    use windows_core::{Interface, PWSTR};

    let Some(window) = app.get_webview_window("main") else { return };
    let emitter = app.clone();
    let _ = window.with_webview(move |platform| {
        let controller = platform.controller();
        let handler = WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            // SAFETY: COM calls on the event args WebView2 handed this callback,
            // on the UI thread it invokes us on. Every failure is swallowed —
            // the frontend times out to an empty list, which is the fallback.
            unsafe {
                let mut raw = PWSTR::null();
                if args.TryGetWebMessageAsString(&mut raw).is_err() {
                    return Ok(());
                }
                let message = take_pwstr(raw);
                let Some(token) = token_of(&message) else { return Ok(()) };

                let mut paths = Vec::new();
                // Runtimes before EventArgs2 have no additional objects: the
                // cast fails and the drop reports nothing.
                if let Ok(args2) = args.cast::<ICoreWebView2WebMessageReceivedEventArgs2>() {
                    if let Ok(objects) = args2.AdditionalObjects() {
                        let mut count = 0u32;
                        let _ = objects.Count(&mut count);
                        for i in 0..count.min(256) {
                            let Ok(obj) = objects.GetValueAtIndex(i) else { continue };
                            let mut p = PWSTR::null();
                            // A DOM `File` first; then a `FileSystemHandle`,
                            // which is how a directory can arrive when its
                            // `File` carries no path.
                            let path = if let Ok(f) = obj.cast::<ICoreWebView2File>() {
                                f.Path(&mut p).ok().map(|_| take_pwstr(p))
                            } else if let Ok(h) = obj.cast::<ICoreWebView2FileSystemHandle>() {
                                h.Path(&mut p).ok().map(|_| take_pwstr(p))
                            } else {
                                None
                            };
                            if let Some(d) = path.and_then(describe) {
                                if !paths.iter().any(|x: &DroppedPath| x.path == d.path) {
                                    paths.push(d);
                                }
                            }
                        }
                    }
                }
                let _ = emitter.emit_to(
                    "main",
                    EVENT,
                    DropPaths { token: token.to_string(), paths },
                );
            }
            Ok(())
        }));
        // SAFETY: as in `background::apply` — the controller wry created, on
        // its own thread. The registration token is dropped deliberately: the
        // handler lives as long as the webview does.
        unsafe {
            if let Ok(core) = controller.CoreWebView2() {
                let mut token = 0i64;
                if let Err(e) = core.add_WebMessageReceived(&handler, &mut token) {
                    tracing::warn!("drop bridge not registered, folder drops will fall back: {e}");
                }
                // A board's "Paste here" reads the clipboard without WebView2 asking first (frames showing other
                // sites are refused before this by the permissions policy). Windows built in Rust use
                // `enable_clipboard_access`; this one comes from tauri.conf.json, which has no such setting.
                let paste = PermissionRequestedEventHandler::create(Box::new(|_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                    args.PermissionKind(&mut kind)?;
                    if kind == COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ {
                        args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW)?;
                    }
                    Ok(())
                }));
                if let Err(e) = core.add_PermissionRequested(&paste, &mut token) {
                    tracing::warn!("the clipboard permission will be asked for: {e}");
                }
            }
        }
    });
}

/// Elsewhere there is no message bridge to register.
#[cfg(not(windows))]
pub fn init<R: tauri::Runtime>(_app: &tauri::AppHandle<R>) {}

/// The macOS half: WebKit hands the page names and contents but no paths,
/// while the drop's own pasteboard (the system drag pasteboard, which keeps
/// the last drag until the next one starts) has them. The page asks during its
/// drop handler with the names it was given, and only paths with those names
/// are answered, so a call outside a drop learns nothing it didn't name.
/// Tauri's own drag-drop event has the paths too, but turning it on takes
/// every drop away from WebKit, HTML5 drag-and-drop included. Elsewhere this
/// answers nothing and the frontend falls back to the picker.
#[tauri::command(root = "crate")]
pub fn drop_paths(names: Vec<String>) -> Vec<DroppedPath> {
    #[cfg(target_os = "macos")]
    return named(drag_pasteboard_paths(), &names);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = names;
        Vec::new()
    }
}

/// The pasteboard's paths whose file name is one of the drop's, once each.
#[cfg(any(target_os = "macos", test))]
fn named(paths: Vec<String>, names: &[String]) -> Vec<DroppedPath> {
    let mut out: Vec<DroppedPath> = Vec::new();
    for path in paths {
        let name = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned());
        if !name.is_some_and(|n| names.contains(&n)) {
            continue;
        }
        if let Some(d) = describe(path) {
            if !out.iter().any(|x| x.path == d.path) {
                out.push(d);
            }
        }
    }
    out
}

#[cfg(target_os = "macos")]
fn drag_pasteboard_paths() -> Vec<String> {
    #[allow(deprecated)] // NSFilenamesPboardType: what wry reads drops with too
    use objc2_app_kit::{NSFilenamesPboardType, NSPasteboard, NSPasteboardNameDrag};
    use objc2_foundation::{NSArray, NSString};
    // SAFETY: AppKit's documented pasteboard calls on its own constants; a
    // missing or odd-shaped list reads as no paths.
    unsafe {
        let pb = NSPasteboard::pasteboardWithName(NSPasteboardNameDrag);
        #[allow(deprecated)]
        let Some(list) = pb.propertyListForType(NSFilenamesPboardType) else { return Vec::new() };
        let Ok(list) = list.downcast::<NSArray>() else { return Vec::new() };
        list.iter().filter_map(|o| o.downcast::<NSString>().ok().map(|s| s.to_string())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_messages_are_read() {
        assert_eq!(token_of("mz-drop:abc-123"), Some("abc-123"));
        assert_eq!(token_of("mz-drop:"), None);
        assert_eq!(token_of("{\"cmd\":\"x\"}"), None);
        assert_eq!(token_of(&format!("mz-drop:{}", "x".repeat(65))), None);
    }

    #[test]
    fn only_paths_the_drop_named_are_answered() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("notes");
        std::fs::create_dir(&folder).unwrap();
        let other = dir.path().join("secret.txt");
        std::fs::write(&other, "x").unwrap();
        let s = |p: &std::path::Path| p.to_string_lossy().to_string();
        let got = named(vec![s(&folder), s(&other), s(&folder)], &["notes".into()]);
        assert_eq!(got.len(), 1);
        assert!(got[0].is_dir && got[0].path == s(&folder));
        assert!(named(vec![s(&other)], &[]).is_empty());
    }

    #[test]
    fn a_path_is_described_from_the_filesystem() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "x").unwrap();
        let d = describe(dir.path().to_string_lossy().to_string()).unwrap();
        assert!(d.is_dir);
        let f = describe(file.to_string_lossy().to_string()).unwrap();
        assert!(!f.is_dir);
        assert!(describe(dir.path().join("nope").to_string_lossy().to_string()).is_none());
        assert!(describe("  ".into()).is_none());
    }
}
