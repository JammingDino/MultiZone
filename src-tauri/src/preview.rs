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
//! `http://mzfile.localhost/<path>`; elsewhere as `mzfile://localhost/<path>`.
//! The frontend builds the URL with the path's slashes kept as slashes
//! (`previewUrl` in `lib/tauri.ts`) — `convertFileSrc` would encode them, and
//! then `chart.png` next to `/C:/x/report.html` would resolve to `/chart.png`.
//!
//! The scheme's origin is its own, distinct from the app's, so a served page cannot reach the app's DOM or IPC — the
//! same isolation the sandboxed `srcdoc` had — and it is not registered for
//! the remote client, which is a browser on another machine and gets the
//! `srcdoc` fallback.
//!
//! The window may show any file the user opens: it already reads any file
//! they point it at (`read_workspace_file`). A served page may not reach
//! further than its own folder. Its scripts run and the app sets no CSP, so a
//! page that could fetch `/Users/me/.ssh/id_rsa` could also post it anywhere.
//! So a file is served when the window opened it (`allow_preview`, before it
//! builds the URL; WebKit sends that navigation with no Referer at all), or
//! when a served page, or a stylesheet or script of its own, asks for
//! something in the folder of a page the window opened, or below, never a
//! dot-folder. Anything else is refused, including a request with no Referer.
//!
//! A page the window opened from inside a project reaches the whole project
//! folder instead (30 Nov review: a report's `../shared/style.css` works), still
//! never a dot-folder — so `.git` and `.env` stay out.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use percent_encoding::percent_decode_str;
use tauri::http::{header, Request, Response, StatusCode};

pub const SCHEME: &str = "mzfile";

/// The handler `register_uri_scheme_protocol` is given.
pub fn serve(request: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let Some(path) = path_of(request.uri().path()) else {
        return status(StatusCode::BAD_REQUEST, "no path");
    };
    if !path.is_file() {
        return status(StatusCode::NOT_FOUND, "not a file");
    }
    let referer = request.headers().get(header::REFERER).and_then(|v| v.to_str().ok()).unwrap_or("");
    if !allowed(referer, &path) {
        tracing::warn!("mzfile refused {} (referer {referer:?})", path.display());
        return status(StatusCode::FORBIDDEN, "a served page can only load files beside it");
    }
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

/// Files the window has opened in the viewer, by canonical path.
static OPENED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
/// Pages opened from inside a project, and that project's folder: what they may load from.
static PROJECT_ROOTS: std::sync::Mutex<Vec<(PathBuf, PathBuf)>> = std::sync::Mutex::new(Vec::new());

/// The window is about to show `path`: serve it from now on. `project` is the
/// folder of the project it was opened from; ignored unless it holds `path`.
#[tauri::command(root = "crate")]
pub fn allow_preview(path: String, project: Option<String>) {
    let Ok(p) = Path::new(&path).canonicalize() else { return };
    if let Some(root) = project.and_then(|r| Path::new(&r).canonicalize().ok()).filter(|r| p.starts_with(r)) {
        let mut roots = PROJECT_ROOTS.lock().unwrap_or_else(|e| e.into_inner());
        roots.retain(|(page, _)| page != &p);
        roots.push((p.clone(), root));
    }
    let mut opened = OPENED.lock().unwrap_or_else(|e| e.into_inner());
    if !opened.contains(&p) {
        opened.push(p);
    }
}

/// Pages a local browser tab opened in the viewer (2 Dec): token, the page,
/// and the folder its relative references may load from. The browser has no
/// `mzfile` scheme, and a `srcdoc` frame inherits the served UI's CSP, so a
/// page's own scripts did not run there; `/api/local/file/<token>/…` serves it
/// from a URL of its own instead, with the same reach as the window's scheme.
static LINKS: std::sync::Mutex<Vec<(String, PathBuf, PathBuf)>> = std::sync::Mutex::new(Vec::new());

/// The URL a local browser tab loads `path` from, relative to the UI's origin:
/// `/api/local/file/<token>/<path from its root>`. The root is `project` when
/// it holds the page, else the page's own folder, as for the window.
pub fn preview_link(path: &str, project: Option<&str>) -> Option<String> {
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
            // shortcut: the oldest links lapse past 200, a tab still showing one reloads it.
            if links.len() >= 200 {
                links.remove(0);
            }
            links.push((t.clone(), page, root));
            t
        }
    };
    Some(format!("/api/local/file/{token}/{}", rel.join("/")))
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
    use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
    use tauri::{webview::PageLoadEvent, Manager, WebviewUrl, WebviewWindowBuilder};
    let id = uuid::Uuid::new_v4().to_string();
    let dir = app.path().app_cache_dir().map_err(|e| crate::error::AppError::Other(e.to_string()))?.join("print");
    std::fs::create_dir_all(&dir)?;
    let file = dir.join(format!("{id}.html"));
    std::fs::write(&file, html)?;
    let path = file.to_string_lossy().replace('\\', "/");
    allow_preview(path.clone(), None);
    let encoded: Vec<String> = path.split('/').map(|s| utf8_percent_encode(s, NON_ALPHANUMERIC).to_string()).collect();
    let base = if cfg!(any(windows, target_os = "android")) { "http://mzfile.localhost/" } else { "mzfile://localhost/" };
    let url = format!("{base}{}", encoded.join("/").trim_start_matches('/'));
    let url = url.parse().map_err(|e| crate::error::AppError::Other(format!("print: {e}")))?;
    WebviewWindowBuilder::new(&app, format!("print-{id}"), WebviewUrl::External(url))
        .title(format!("Print — {title}"))
        .inner_size(820.0, 1000.0)
        .on_page_load(move |w, load| {
            if load.event() == PageLoadEvent::Finished {
                let _ = w.print();
                // Loaded and handed to the print sheet: the copy on disk has done its job.
                let _ = std::fs::remove_file(&file);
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
    let file = dir.join(format!("{}.html", uuid::Uuid::new_v4()));
    std::fs::write(&file, html)?;
    let args = serde_json::json!({ "path": file, "title": title });
    let asked = tauri::async_runtime::spawn_blocking(move || printer.run_mobile_plugin::<serde_json::Value>("print", args)).await;
    let _ = std::fs::remove_file(&file); // still there only if it was never opened
    asked.map_err(|e| AppError::Other(e.to_string()))?.map_err(|e| AppError::Other(e.to_string()))?;
    Ok(())
}

/// Whether a request carrying `referer` may have `path`: a file the window
/// opened, or, for what an opened page is made of, that page's folder tree
/// (its project's, opened from one) without dot-folders.
fn allowed(referer: &str, path: &Path) -> bool {
    let Ok(target) = path.canonicalize() else { return false };
    let opened = OPENED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if opened.contains(&target) {
        return true;
    }
    let page = ["mzfile://localhost", "http://mzfile.localhost", "https://mzfile.localhost"]
        .iter()
        .find_map(|o| referer.strip_prefix(o))
        .map(|rest| rest.split(['?', '#']).next().unwrap_or(""))
        .and_then(path_of);
    let Some(page) = page else { return false };
    let page = page.canonicalize().unwrap_or(page);
    let projects = PROJECT_ROOTS.lock().unwrap_or_else(|e| e.into_inner());
    opened.iter().filter(|o| content_type(o).starts_with("text/html")).any(|o| {
        let Some(root) = projects.iter().find(|(p, _)| p == o).map(|(_, r)| r.as_path()).or_else(|| o.parent()) else { return false };
        page.starts_with(root)
            && target.strip_prefix(root).is_ok_and(|rel| !rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')))
    })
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

    #[test]
    fn a_served_page_loads_only_what_is_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for f in ["site/report.html", "site/chart.png", "site/assets/app.js", "site/assets/app.css", "site/.env", "secret.txt"] {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "x").unwrap();
        }
        // As `previewUrl` builds it: forward slashes, no `\\?\` from canonicalize.
        let page_path = root.join("site/report.html").to_string_lossy().replace('\\', "/");
        let page = format!("mzfile://localhost/{}", page_path.trim_start_matches("//?/").trim_start_matches('/'));
        assert!(!allowed(&page, &root.join("site/chart.png")), "the window hasn't opened it");
        allow_preview(root.join("site/report.html").to_string_lossy().into(), None);
        assert!(allowed(&page, &root.join("site/chart.png")));
        // A stylesheet's own picture, one folder over: asked for in the stylesheet's name.
        let css = page.replace("report.html", "assets/app.css");
        assert!(allowed(&css, &root.join("site/chart.png")));
        assert!(!allowed(&page.replace("site/report.html", "other.html"), &root.join("secret.txt")), "no page the window opened is there");
        assert!(allowed(&format!("{page}?v=3"), &root.join("site/assets/app.js")));
        assert!(!allowed(&page, &root.join("secret.txt")), "outside the page's folder");
        assert!(!allowed(&page, &root.join("site/../secret.txt")), "climbing out");
        assert!(!allowed(&page, &root.join("site/.env")), "a dot-file");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("secret.txt"), root.join("site/link.txt")).unwrap();
            assert!(!allowed(&page, &root.join("site/link.txt")), "a symlink out");
        }
        assert!(!allowed("", &root.join("site/chart.png")), "no referer");
        assert!(!allowed("https://evil.example/", &root.join("site/chart.png")));
        assert!(!allowed("tauri://localhost/", &root.join("secret.txt")), "a claimed origin is not a grant");
        // What the window opened is served to whoever asks, a page included.
        allow_preview(root.join("secret.txt").to_string_lossy().into(), None);
        assert!(allowed("", &root.join("secret.txt")));
        assert!(allowed(&page, &root.join("secret.txt")));
    }

    #[test]
    fn a_page_opened_from_a_project_reaches_the_project_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for f in ["proj/site/index.html", "proj/shared/style.css", "proj/.env", "outside.txt"] {
            let p = root.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "x").unwrap();
        }
        let page_path = root.join("proj/site/index.html");
        let page = format!("mzfile://localhost/{}", page_path.to_string_lossy().replace('\\', "/").trim_start_matches("//?/").trim_start_matches('/'));
        assert!(!allowed(&page, &root.join("proj/shared/style.css")), "not before it is opened from the project");
        allow_preview(page_path.to_string_lossy().into(), Some(root.join("proj").to_string_lossy().into()));
        assert!(allowed(&page, &root.join("proj/shared/style.css")), "../shared/style.css");
        assert!(!allowed(&page, &root.join("proj/.env")), "a dot-file stays out");
        assert!(!allowed(&page, &root.join("outside.txt")), "outside the project");
        // A project that doesn't hold the page grants nothing extra.
        let other = root.join("proj/site/index.html");
        allow_preview(other.to_string_lossy().into(), Some(root.join("elsewhere").to_string_lossy().into()));
        assert!(allowed(&page, &root.join("proj/shared/style.css")), "an unrelated project leaves the first grant alone");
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
    fn a_relative_reference_resolves_to_a_sibling() {
        // What the webview asks for after `<img src="chart.png">` inside
        // `http://mzfile.localhost/C:/Users/me/report.html`.
        assert_eq!(path_of("/C:/Users/me/chart.png"), Some(PathBuf::from("C:/Users/me/chart.png")));
        // A segment with a space arrives encoded.
        assert_eq!(path_of("/C:/My%20Docs/a.css"), Some(PathBuf::from("C:/My Docs/a.css")));
    }

    #[test]
    fn serves_a_file_and_refuses_what_is_not_one() {
        let dir = std::env::temp_dir().join(format!("mz-preview-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("report.html");
        std::fs::write(&file, "<h1>hi</h1>").unwrap();

        let url_path = format!(
            "/{}",
            file.to_string_lossy().replace('\\', "/").split('/').map(|s| s.replace(' ', "%20")).collect::<Vec<_>>().join("/")
        );
        let ask = |path: &str| Request::builder().uri(format!("http://mzfile.localhost{path}")).body(Vec::new()).unwrap();
        // Not opened by the window, and nobody vouching for it: refused.
        assert_eq!(serve(ask(&url_path)).status(), StatusCode::FORBIDDEN);
        allow_preview(file.to_string_lossy().into(), None);
        let res = serve(ask(&url_path));
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()[header::CONTENT_TYPE], "text/html; charset=utf-8");
        assert_eq!(&res.body()[..], b"<h1>hi</h1>");

        let dir_path = url_path.rsplit_once('/').unwrap().0.to_string();
        assert_eq!(serve(ask(&dir_path)).status(), StatusCode::NOT_FOUND);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn media_types_follow_the_extension() {
        assert_eq!(content_type(Path::new("a.html")), "text/html; charset=utf-8");
        assert_eq!(content_type(Path::new("a.PNG")), "image/png");
        assert_eq!(content_type(Path::new("a.bin")), "application/octet-stream");
    }
}
