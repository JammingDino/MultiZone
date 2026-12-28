//! The `mzfile` URI scheme: local files served to the window by path (0.17.9).
//!
//! The workspace viewer shows an HTML file in an iframe. Handing the webview
//! the file's text as a `srcdoc` was enough to run its scripts, but a
//! `srcdoc` document has no URL, so a report that says `<img src="chart.png">`
//! or `<script src="app.js">` — anything next to the file — finds nothing.
//! Serving the file from a URL of its own fixes that the way a web server
//! does: the page's relative references resolve against the URL, and each one
//! comes back through here.
//!
//! On Windows and Android the webview presents this as
//! `http://mzfile.localhost/<link>`; elsewhere as `mzfile://localhost/<link>`.
//! The link is `<token>/<path from its root>`, given for a file the window is
//! about to show (`allow_preview`, called by `previewUrl` in `lib/tauri.ts`):
//! the token stands for that one opening, so `chart.png` or `../shared/s.css`
//! in the page resolves to a link with the same token.
//!
//! The scheme's origin is its own, distinct from the app's, so a served page cannot reach the app's DOM or IPC — the
//! same isolation the sandboxed `srcdoc` had — and it is not registered for
//! the remote client, which is a browser on another machine and gets the
//! `srcdoc` fallback.
//!
//! The window may show any file the user opens: it already reads any file
//! they point it at (`read_workspace_file`). A served page may not reach
//! further than its own folder: its scripts run and the app sets no CSP, so
//! what it can read it can also post anywhere. So a link reaches the page's own
//! folder and below, or, opened from inside a project, the whole project folder
//! (30 Nov review: a report's `../shared/style.css` works); never a dot-folder,
//! so `.git` and `.env` stay out. Without a link nothing is served.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use crate::util::temp_file::TempFile;
use percent_encoding::percent_decode_str;
use tauri::http::{header, Request, Response, StatusCode};

pub const SCHEME: &str = "mzfile";

/// The handler `register_uri_scheme_protocol` is given.
pub fn serve(request: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let referer = request.headers().get(header::REFERER).and_then(|v| v.to_str().ok()).unwrap_or("");
    let Some(path) = file_for(request.uri().path(), referer) else {
        tracing::warn!("mzfile refused {} (referer {referer:?})", request.uri().path());
        return status(StatusCode::NOT_FOUND, "not found: a served page can only load files beside it");
    };
    match std::fs::read(&path) {
        Ok(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, content_type(&path))
            // The viewer's frame reloads the file after every save; a stale
            // copy from the webview's cache would make Save look like a no-op.
            .header(header::CACHE_CONTROL, "no-store")
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(Cow::Owned(bytes))
            .unwrap_or_else(|_| status(StatusCode::INTERNAL_SERVER_ERROR, "response")),
        Err(e) => status(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

/// The file a request is for: by its own link, or, for a page that names a file beside it by its whole path
/// (`<img src="/Users/me/site/chart.png">`), by the link of the page that asks.
fn file_for(uri_path: &str, referer: &str) -> Option<PathBuf> {
    let split = |path: &str| -> Option<(String, String)> {
        let decoded = percent_decode_str(path).decode_utf8().ok()?;
        let (token, rel) = decoded.trim_start_matches('/').split_once('/')?;
        Some((token.to_string(), rel.to_string()))
    };
    if let Some(file) = split(uri_path).and_then(|(token, rel)| linked_file(&token, &rel)) {
        return Some(file);
    }
    let asking = ["mzfile://localhost", "http://mzfile.localhost", "https://mzfile.localhost"].iter().find_map(|o| referer.strip_prefix(o))?;
    let (token, _) = split(asking.split(['?', '#']).next()?)?;
    linked_file(&token, &path_of(uri_path)?.to_string_lossy())
}

/// The filesystem path a request URI names.
///
/// The URI path is `/` + the percent-encoded file path. On Windows that path
/// begins with a drive letter (`/C:/Users/...`), so the leading slash is
/// dropped; a POSIX path keeps it.
pub fn path_of(uri_path: &str) -> Option<PathBuf> {
    let decoded = percent_decode_str(uri_path).decode_utf8().ok()?;
    let trimmed = decoded.trim_start_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let is_windows_drive = trimmed.len() >= 2
        && trimmed.as_bytes()[1] == b':'
        && trimmed.as_bytes()[0].is_ascii_alphabetic();
    Some(if is_windows_drive { PathBuf::from(trimmed) } else { PathBuf::from(format!("/{trimmed}")) })
}

/// The window is about to show `path`: the link that serves it, and what is beside it, from now on. `project` is the
/// folder of the project it was opened from; ignored unless it holds `path`.
#[tauri::command(root = "crate")]
pub fn allow_preview(path: String, project: Option<String>) -> Option<String> {
    link(&path, project.as_deref())
}

/// Files opened in a viewer: token, the page, and the folder its relative
/// references may load from. For the window's `mzfile` scheme, and for a local
/// browser tab (2 Dec), which has no such scheme, and whose `srcdoc` frame
/// inherits the served UI's CSP, so a page's own scripts did not run there;
/// `/api/local/file/<token>/…` serves it from a URL of its own instead.
static LINKS: std::sync::Mutex<Vec<(String, PathBuf, PathBuf)>> = std::sync::Mutex::new(Vec::new());

/// The URL a local browser tab loads `path` from, relative to the UI's origin: `/api/local/file/<link>`.
pub fn preview_link(path: &str, project: Option<&str>) -> Option<String> {
    link(path, project).map(|l| format!("/api/local/file/{l}"))
}

/// `<token>/<path from its root>`. The root is `project` when it holds the page, else the page's own folder.
fn link(path: &str, project: Option<&str>) -> Option<String> {
    use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
    // As encodeURIComponent leaves them.
    const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC.remove(b'.').remove(b'-').remove(b'_').remove(b'~');
    let page = Path::new(path).canonicalize().ok()?;
    let root = project
        .and_then(|r| Path::new(r).canonicalize().ok())
        .filter(|r| page.starts_with(r))
        .or_else(|| page.parent().map(Path::to_path_buf))?;
    let rel: Vec<String> = page
        .strip_prefix(&root)
        .ok()?
        .components()
        .map(|c| utf8_percent_encode(&c.as_os_str().to_string_lossy(), SEGMENT).to_string())
        .collect();
    let mut links = LINKS.lock().unwrap_or_else(|e| e.into_inner());
    let token = match links.iter().find(|(_, p, r)| p == &page && r == &root) {
        Some((t, _, _)) => t.clone(),
        None => {
            let t = uuid::Uuid::new_v4().simple().to_string();
            // shortcut: the oldest links lapse past 200, a page still showing one reloads it.
            if links.len() >= 200 {
                links.remove(0);
            }
            links.push((t.clone(), page, root));
            t
        }
    };
    Some(format!("{token}/{}", rel.join("/")))
}

/// The file `rel` names under a link's root: the page itself, or anything in
/// the root's tree outside dot-folders, symlinks resolved before the check.
pub fn linked_file(token: &str, rel: &str) -> Option<PathBuf> {
    let (page, root) = LINKS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(t, _, _)| t == token)
        .map(|(_, p, r)| (p.clone(), r.clone()))?;
    if crate::own_data::away(Path::new(rel), std::slice::from_ref(&root)) {
        return None;
    }
    let target = root.join(rel).canonicalize().ok()?;
    let inside = target.strip_prefix(&root).ok()?;
    let ok = target == page || !inside.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.'));
    (ok && target.is_file()).then_some(target)
}

/// Print `html` (a page with no scripts of its own: a cheat sheet's frame
/// document) from a window of its own (2 Dec). WKWebView ignores a page's
/// `window.print()`, so on a Mac the window could not print a sheet at all, and
/// wry's `print()` prints a whole webview: so the page gets one, served from
/// this scheme like any viewed file, and its print sheet opens when it has
/// loaded. The window stays as the preview until the user closes it.
#[cfg(desktop)]
#[tauri::command(root = "crate")]
pub fn print_html(app: tauri::AppHandle, html: String, title: String) -> crate::error::AppResult<()> {
    use tauri::{webview::PageLoadEvent, Manager, WebviewUrl, WebviewWindowBuilder};
    let id = uuid::Uuid::new_v4().to_string();
    let dir = app.path().app_cache_dir().map_err(|e| crate::error::AppError::Other(e.to_string()))?.join("print");
    std::fs::create_dir_all(&dir)?;
    let file = TempFile::new(&dir, "html", html.as_bytes())?;
    let link = link(&file.path.to_string_lossy(), None).ok_or_else(|| crate::error::AppError::Other("print: the page could not be written".into()))?;
    let base = if cfg!(any(windows, target_os = "android")) { "http://mzfile.localhost/" } else { "mzfile://localhost/" };
    let url = format!("{base}{link}");
    let url = url.parse().map_err(|e| crate::error::AppError::Other(format!("print: {e}")))?;
    let file = std::sync::Mutex::new(Some(file));
    WebviewWindowBuilder::new(&app, format!("print-{id}"), WebviewUrl::External(url))
        .title(format!("Print — {title}"))
        .inner_size(820.0, 1000.0)
        .on_page_load(move |w, load| {
            if load.event() == PageLoadEvent::Finished {
                let _ = w.print();
                // Loaded and handed to the print sheet: the copy on disk has done its job.
                drop(file.lock().unwrap_or_else(|p| p.into_inner()).take());
            }
        })
        .build()
        .map_err(|e| crate::error::AppError::Other(format!("print: {e}")))?;
    Ok(())
}

/// The phone's printing (`PrintPlugin.kt`), registered in mobile.rs.
#[cfg(mobile)]
static PRINTER: std::sync::OnceLock<tauri::plugin::PluginHandle<tauri::Wry>> = std::sync::OnceLock::new();

#[cfg(mobile)]
pub fn plugin() -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new("print")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            {
                let _ = PRINTER.set(_api.register_android_plugin("com.multizone.desktop", "PrintPlugin")?);
            }
            Ok(())
        })
        .build()
}

/// As on the desktop, but the window is a WebView of Android's that is never shown, and the sheet is the phone's print
/// screen, where "Save as PDF" is. The page goes by way of a file, which the plugin deletes as it opens it.
#[cfg(mobile)]
#[tauri::command(root = "crate")]
pub async fn print_html(app: tauri::AppHandle, html: String, title: String) -> crate::error::AppResult<()> {
    use crate::error::AppError;
    use tauri::Manager;
    let printer = PRINTER.get().cloned().ok_or_else(|| AppError::Other("this phone cannot print".into()))?;
    let dir = app.path().app_cache_dir().map_err(|e| AppError::Other(e.to_string()))?.join("print");
    std::fs::create_dir_all(&dir)?;
    let file = TempFile::new(&dir, "html", html.as_bytes())?;
    let args = serde_json::json!({ "path": file.path, "title": title });
    let asked = tauri::async_runtime::spawn_blocking(move || printer.run_mobile_plugin::<serde_json::Value>("print", args)).await;
    drop(file); // still there only if it was never opened
    asked.map_err(|e| AppError::Other(e.to_string()))?.map_err(|e| AppError::Other(e.to_string()))?;
    Ok(())
}

/// The media type by extension — the handful a report is made of. Anything
/// else is a download-shaped octet stream, which the browser handles safely.
pub fn content_type(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "bmp" => "image/bmp",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "pdf" => "application/pdf",
        "txt" | "md" | "csv" | "log" => "text/plain; charset=utf-8",
        "xml" => "application/xml; charset=utf-8",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

fn status(code: StatusCode, why: &str) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(code)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Cow::Owned(why.as_bytes().to_vec()))
        .expect("a plain status response builds")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_link_serves_the_page_and_what_is_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for f in ["proj/site/my report.html", "proj/site/app.js", "proj/shared/s.css", "proj/.env", "outside.txt"] {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "x").unwrap();
        }
        let page = root.join("proj/site/my report.html").to_string_lossy().to_string();
        let link = preview_link(&page, None).unwrap();
        assert!(link.ends_with("/my%20report.html"), "{link}");
        let token = link.split('/').nth(4).unwrap().to_string();
        assert_eq!(preview_link(&page, None).unwrap(), link, "the same page keeps its link");
        assert!(linked_file(&token, "my report.html").is_some());
        assert!(linked_file(&token, "app.js").is_some());
        assert!(linked_file(&token, "../shared/s.css").is_none(), "outside the page's folder");
        assert!(linked_file("nope", "app.js").is_none(), "an unknown token");
        // From a project: its whole folder, never a dot-file or above it.
        let link = preview_link(&page, Some(&root.join("proj").to_string_lossy())).unwrap();
        assert!(link.ends_with("/site/my%20report.html"), "{link}");
        let token = link.split('/').nth(4).unwrap().to_string();
        assert!(linked_file(&token, "shared/s.css").is_some());
        assert!(linked_file(&token, ".env").is_none());
        assert!(linked_file(&token, "../outside.txt").is_none());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("outside.txt"), root.join("proj/site/link.txt")).unwrap();
            assert!(linked_file(&token, "site/link.txt").is_none(), "a symlink out");
        }
    }

    fn made(root: &Path, files: &[&str]) {
        for f in files {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "x").unwrap();
        }
    }

    /// What the webview asks for when `page` (a link) refers to `to`, resolved as it does.
    fn asked(page: &str, to: &str) -> StatusCode {
        let page = format!("http://mzfile.localhost/{page}");
        let url = url::Url::parse(&page).unwrap().join(to).unwrap();
        serve(Request::builder().uri(url.as_str()).header(header::REFERER, page).body(Vec::new()).unwrap()).status()
    }

    #[test]
    fn a_served_page_loads_only_what_is_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        made(&root, &["site/my report.html", "site/chart 1.png", "site/assets/app.js", "site/assets/app.css", "site/.env", "secret.txt"]);
        let page = allow_preview(root.join("site/my report.html").to_string_lossy().into(), None).unwrap();
        assert_eq!(asked(&page, ""), StatusCode::OK);
        assert_eq!(asked(&page, "?v=3"), StatusCode::OK);
        for ok in ["chart 1.png", "assets/app.js", "./assets/app.css?x=1"] {
            assert_eq!(asked(&page, ok), StatusCode::OK, "{ok}");
        }
        // A stylesheet's own picture, one folder over.
        assert_eq!(asked(&page.replace("my%20report.html", "assets/app.css"), "../chart 1.png"), StatusCode::OK);
        for no in ["../secret.txt", ".env", "assets", "nothing.png", "%2e%2e/secret.txt", "..%2Fsecret.txt"] {
            assert_eq!(asked(&page, no), StatusCode::NOT_FOUND, "{no}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("secret.txt"), root.join("site/link.txt")).unwrap();
            assert_eq!(asked(&page, "link.txt"), StatusCode::NOT_FOUND, "a symlink out");
        }
        // By its whole path, a file beside it only.
        let whole = |f: &str| format!("/{}", root.join(f).to_string_lossy().replace('\\', "/").trim_start_matches("//?/").trim_start_matches('/'));
        assert_eq!(asked(&page, &whole("site/chart 1.png")), StatusCode::OK);
        assert_eq!(asked(&page, &whole("secret.txt")), StatusCode::NOT_FOUND);
    }

    #[test]
    fn one_opened_page_has_nothing_from_another_ones_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        made(&root, &["a/a.html", "a/a.txt", "b/b.html", "b/b.txt"]);
        let open = |f: &str| allow_preview(root.join(f).to_string_lossy().into(), None).unwrap();
        let (a, b) = (open("a/a.html"), open("b/b.html"));
        assert_ne!(a.split('/').next(), b.split('/').next());
        let whole = |f: &str| format!("/{}", root.join(f).to_string_lossy().replace('\\', "/").trim_start_matches("//?/").trim_start_matches('/'));
        assert_eq!(asked(&b, "b.txt"), StatusCode::OK);
        // Asked for by name, by whole path, and as a page that says it is the other one by its path.
        assert_eq!(asked(&a, "../b/b.txt"), StatusCode::NOT_FOUND);
        assert_eq!(asked(&a, &whole("b/b.txt")), StatusCode::NOT_FOUND);
        assert_eq!(asked(whole("b/b.html").trim_start_matches('/'), &whole("b/b.txt")), StatusCode::NOT_FOUND);
        // Nothing is served without a link, an opened page itself included.
        assert_eq!(asked("", &whole("b/b.html")), StatusCode::NOT_FOUND);
    }

    #[test]
    fn a_page_opened_from_a_project_reaches_the_project_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        made(&root, &["proj/site/index.html", "proj/shared/style.css", "proj/.env", "outside.txt"]);
        let open = |project: Option<&str>| allow_preview(root.join("proj/site/index.html").to_string_lossy().into(), project.map(|p| root.join(p).to_string_lossy().into())).unwrap();
        assert_eq!(asked(&open(None), "../shared/style.css"), StatusCode::NOT_FOUND, "not before it is opened from the project");
        let page = open(Some("proj"));
        assert_eq!(asked(&page, "../shared/style.css"), StatusCode::OK);
        assert_eq!(asked(&page, "../.env"), StatusCode::NOT_FOUND, "a dot-file stays out");
        assert_eq!(asked(&page, "../../outside.txt"), StatusCode::NOT_FOUND, "outside the project");
        // A project that doesn't hold the page grants nothing extra.
        assert_eq!(asked(&open(Some("elsewhere")), "../shared/style.css"), StatusCode::NOT_FOUND);
    }

    #[test]
    fn a_windows_path_loses_the_leading_slash_and_a_posix_one_keeps_it() {
        assert_eq!(
            path_of("/C%3A%2FUsers%2Fme%2Freport.html"),
            Some(PathBuf::from("C:/Users/me/report.html")),
        );
        assert_eq!(path_of("/C:/Users/me/chart.png"), Some(PathBuf::from("C:/Users/me/chart.png")));
        assert_eq!(path_of("/home/me/report.html"), Some(PathBuf::from("/home/me/report.html")));
        assert_eq!(path_of("/"), None);
    }

    #[test]
    fn serves_a_file_with_its_type() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("report.html");
        std::fs::write(&file, "<h1>hi</h1>").unwrap();
        let link = allow_preview(file.to_string_lossy().into(), None).unwrap();
        // The frame's own load: no Referer.
        let res = serve(Request::builder().uri(format!("mzfile://localhost/{link}")).body(Vec::new()).unwrap());
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()[header::CONTENT_TYPE], "text/html; charset=utf-8");
        assert_eq!(&res.body()[..], b"<h1>hi</h1>");
        assert!(allow_preview(dir.path().join("gone.html").to_string_lossy().into(), None).is_none());
    }

    #[test]
    fn media_types_follow_the_extension() {
        assert_eq!(content_type(Path::new("a.html")), "text/html; charset=utf-8");
        assert_eq!(content_type(Path::new("a.PNG")), "image/png");
        assert_eq!(content_type(Path::new("a.bin")), "application/octet-stream");
    }
}
