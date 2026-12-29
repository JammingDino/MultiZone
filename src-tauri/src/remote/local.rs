//! Open MultiZone in the browser (0.21).
//!
//! The phone has driven this same React app over the HTTP API since 0.17, so a
//! browser tab on the desktop itself is the remote transport pointed at
//! loopback. What is different is the trust: the person in that tab is the user
//! at their own machine, not a paired device on the network, so a short list of
//! GUI-only commands (file pickers, "open in the default app", PDF attachments)
//! is served to it — and to nothing else.
//!
//! The listener is its own socket, separate from the API the user switches on
//! in Settings: always `127.0.0.1`, never the LAN, and up only while browser
//! mode (or the tray's "Open in browser") wants it. Sign-in is a one-time code
//! in the URL the app opens, redeemed by the page for a session token that only
//! lives in this process — nothing long-lived lands in the address bar or the
//! browser history, and every session ends when the app quits.
//!
//! The token travels as a bearer header, never a cookie, so a cross-site page
//! has no ambient credential to ride on and there is no CSRF surface. What a
//! hostile page *can* do is DNS-rebind its own name onto 127.0.0.1 and talk to
//! the socket same-origin; the Host check refuses that before any route runs.

use crate::api::{ApiError, ApiResult, ApiState};
use crate::error::AppError;
use crate::remote::DeviceAuth;
use crate::state::AppState;
use crate::util::clock::Moment;
use axum::{
    extract::{Request, State},
    http::{header, StatusCode, Uri},
    middleware::Next,
    response::{IntoResponse, Response},
    Extension, Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Manager};

/// Tried first, so the tab's origin (and the little it keeps in localStorage)
/// is the same from one launch to the next. One above the API's default, which
/// the user's own server may already hold.
pub const PREFERRED_PORT: u16 = 8766;

/// 8766 for the normal app; 0 (the OS picks) for a test profile, so it never holds the user's port.
fn preferred_port(profile: Option<&str>) -> u16 {
    match profile {
        Some(p) if p != "default" => 0,
        _ => PREFERRED_PORT,
    }
}

/// Long enough for a cold browser to start and load the page; short enough that
/// a code left in the history is dead long before anyone reads it.
const CODE_TTL: Duration = Duration::from_secs(120);

/// Browser mode, as read at launch. A static because the tray and the
/// single-instance callback are synchronous and cannot read the database.
static BROWSER_MODE: AtomicBool = AtomicBool::new(false);

pub fn browser_mode() -> bool {
    BROWSER_MODE.load(Ordering::Relaxed)
}

/// `openIn` from `app_settings`: "browser", or the window by default.
pub async fn read_mode(db: &sqlx::SqlitePool) -> bool {
    let raw: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
            .fetch_optional(db)
            .await
            .ok()
            .flatten();
    let on = raw
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("openIn").and_then(Value::as_str).map(|s| s == "browser"))
        // A test profile with no say of its own runs headless: no window on screen.
        .unwrap_or(crate::util::profile().is_some());
    BROWSER_MODE.store(on, Ordering::Relaxed);
    on
}

// ─── Codes and sessions ──────────────────────────────────────────────────────

/// One-time codes and the sessions they were exchanged for. `now` is passed in
/// so the expiry is testable without sleeping.
#[derive(Default)]
struct Logins {
    codes: HashMap<String, Moment>,
    sessions: HashSet<String>,
}

impl Logins {
    fn mint(&mut self, now: Moment) -> String {
        self.codes.retain(|_, at| now.duration_since(*at) < CODE_TTL);
        let code = secret();
        self.codes.insert(code.clone(), now);
        code
    }

    /// Spend a code. Removed whether or not it was still fresh, so a second try
    /// with the same one fails even inside its lifetime.
    fn redeem(&mut self, code: &str, now: Moment) -> Option<String> {
        let at = self.codes.remove(code)?;
        if now.duration_since(at) >= CODE_TTL {
            return None;
        }
        let token = secret();
        self.sessions.insert(token.clone());
        Some(token)
    }
}

static LOGINS: Mutex<Option<Logins>> = Mutex::new(None);

fn with_logins<T>(f: impl FnOnce(&mut Logins) -> T) -> T {
    let mut guard = LOGINS.lock().unwrap_or_else(|p| p.into_inner());
    f(guard.get_or_insert_with(Logins::default))
}

fn secret() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

pub fn session_valid(token: &str) -> bool {
    with_logins(|l| l.sessions.contains(token))
}

/// Only our own name for the socket. Anything else is a page that resolved its
/// own hostname to 127.0.0.1 (DNS rebinding), or a request that never came
/// from a browser on this machine.
pub fn host_allowed(host: Option<&str>, port: u16) -> bool {
    let Some(host) = host else { return false };
    let host = host.to_ascii_lowercase();
    host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}")
}

/// The network API's rule, looser than the browser listener's: it is reached
/// from other machines, by IP or by this machine's name. DNS rebinding needs a
/// domain the attacker controls, so an IP literal, `localhost` and this
/// machine's own names are safe; any other name is refused. Its own names are
/// the hostname (`Mac-mini.lan`), its first label (`Mac-mini`) and the mDNS
/// instance the app advertises (`instance`), each bare or `.local`, with one
/// trailing dot allowed. No Host header at all is a script, never a browser.
pub fn lan_host_allowed(host: Option<&str>, machine: &str, instance: &str) -> bool {
    let Some(host) = host else { return true };
    let host = host.trim().to_ascii_lowercase();
    // Strip the port: "[::1]:8765" → "::1", "a.local:8765" → "a.local".
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(""),
        None => host.rsplit_once(':').map_or(host.as_str(), |(h, p)| if p.chars().all(|c| c.is_ascii_digit()) { h } else { host.as_str() }),
    };
    let name = name.strip_suffix('.').unwrap_or(name);
    if name.parse::<std::net::IpAddr>().is_ok() || name == "localhost" {
        return true;
    }
    let bare = name.strip_suffix(".local").unwrap_or(name);
    let machine = machine.trim().trim_end_matches('.').to_ascii_lowercase();
    let first = machine.split('.').next().unwrap_or("");
    let instance = instance.trim().to_ascii_lowercase();
    !bare.is_empty()
        && [machine.as_str(), machine.strip_suffix(".local").unwrap_or(&machine), first, instance.as_str()]
            .contains(&bare)
}

/// This machine's network name, read once.
pub fn machine_name() -> &'static str {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .ok()
            .or_else(|| {
                let out = crate::util::program::no_window(&mut std::process::Command::new("hostname")).output().ok()?;
                Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
            })
            .unwrap_or_default()
    })
}

pub async fn lan_host_check(req: Request, next: Next) -> Response {
    // A webhook carries its own token, which a rebound page can't know, and
    // arrives under whatever name a tunnel gives it (docs/TRIGGERS.md).
    if req.uri().path().starts_with("/api/hooks/") {
        return next.run(req).await;
    }
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok());
    // Its own `…ts.net` name too, while `tailscale serve` points it here (`remote::tailnet`).
    if !lan_host_allowed(host, machine_name(), crate::commands::remote::mdns_instance()) && !crate::remote::tailnet::is_host(host) {
        return (StatusCode::MISDIRECTED_REQUEST, "wrong host").into_response();
    }
    next.run(req).await
}

pub async fn host_check(State(st): State<ApiState>, req: Request, next: Next) -> Response {
    if req.uri().path().starts_with("/api/hooks/") {
        return next.run(req).await;
    }
    let port = st.local_port.unwrap_or(0);
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok());
    if !host_allowed(host, port) {
        return (StatusCode::MISDIRECTED_REQUEST, "wrong host").into_response();
    }
    next.run(req).await
}

// ─── The listener ────────────────────────────────────────────────────────────

static SERVER: tokio::sync::Mutex<Option<(u16, crate::api::ApiHandle)>> =
    tokio::sync::Mutex::const_new(None);

/// Bring the loopback listener up if it is not already, and return its port.
pub async fn ensure_server(app: &AppHandle) -> crate::error::AppResult<u16> {
    let mut server = SERVER.lock().await;
    if let Some((port, _)) = server.as_ref() {
        return Ok(*port);
    }
    let st = app.state::<AppState>();
    let handle = crate::api::start_local(
        app.clone(),
        st.db.clone(),
        st.http.clone(),
        st.active_streams.clone(),
        st.tool_approvals.clone(),
        preferred_port(crate::util::profile().as_deref()),
    )
    .await?;
    let port = handle.port;
    *server = Some((port, handle));
    Ok(port)
}

/// The sign-in URL for a new tab: the UI's address with a fresh one-time code.
///
/// In a dev build the UI is Vite's, on its own origin, so the API's address
/// rides along; a release build serves both from the one socket and the page
/// ignores any address it is handed.
pub async fn login_url(app: &AppHandle) -> crate::error::AppResult<String> {
    let port = ensure_server(app).await?;
    let code = with_logins(|l| l.mint(Moment::now()));
    let api = format!("http://127.0.0.1:{port}");
    let dev = app.config().build.dev_url.clone().filter(|_| tauri::is_dev());
    Ok(match dev {
        Some(url) => format!("{}#mzlogin={code}&api={api}", url.as_str().trim_end_matches('/')),
        None => format!("{api}/#mzlogin={code}"),
    })
}

/// Open the default browser on a fresh session.
pub fn open_in_browser(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        match login_url(&app).await {
            Ok(url) => {
                if let Err(e) = opener::open_browser(&url) {
                    tracing::warn!("could not open the browser: {e}");
                }
            }
            Err(e) => tracing::error!("browser mode: the loopback listener did not start: {e}"),
        }
    });
}

// ─── Routes ──────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct LoginBody {
    code: String,
}

/// Unauthenticated, like pairing, and for the same reason: it is how a caller
/// with no token gets one. A code is 256 bits, single-use and two minutes old
/// at most, so there is nothing to guess.
pub async fn login(Json(body): Json<LoginBody>) -> Response {
    match with_logins(|l| l.redeem(body.code.trim(), Moment::now())) {
        Some(token) => Json(json!({ "token": token })).into_response(),
        None => (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "this sign-in link has expired or was already used — open MultiZone again" })),
        )
            .into_response(),
    }
}

/// A file the viewer opened in this browser tab, or one beside it
/// (`preview::preview_link`). Unauthenticated, as a frame's own requests carry
/// no token: the random token in the path is the grant. `sandbox` gives the
/// page an opaque origin even if opened on its own, so its scripts run with no
/// reach into the UI on the same origin, as the window's scheme does.
pub async fn file(axum::extract::Path((token, rest)): axum::extract::Path<(String, String)>) -> Response {
    let Some(path) = crate::preview::linked_file(&token, &rest) else {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    };
    match tokio::fs::read(&path).await {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, crate::preview::content_type(&path)),
                (header::CACHE_CONTROL, "no-store"),
                (header::CONTENT_SECURITY_POLICY, "sandbox allow-scripts allow-popups allow-forms allow-modals"),
            ],
            bytes,
        )
            .into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

/// The UI itself, from the assets compiled into the binary. The resolver falls
/// back to `index.html` for any path it does not know, which is what a
/// single-page app wants on a reload.
pub async fn asset(State(st): State<ApiState>, headers: axum::http::HeaderMap, uri: Uri) -> Response {
    if uri.path().starts_with("/api/") {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "no such route" }))).into_response();
    }
    // Spelled out for a dev build, whose resolver reads `dist/` file by file
    // with no index fallback.
    let path = if uri.path() == "/" { "/index.html" } else { uri.path() };
    match st.app.asset_resolver().get(path.to_string()) {
        Some(a) => asset_response(a.bytes, a.mime_type, a.csp_header, path, headers.get(header::IF_NONE_MATCH)),
        None => (StatusCode::NOT_FOUND, "not found").into_response(),
    }
}

/// One resolved asset as a response. A page gets [`ui_csp`] — or the CSP the
/// window gets, if tauri.conf ever sets one.
/// A file under `/assets/` has a hash of its contents in its name, so a browser keeps it for good; any other is asked for
/// again, and not sent when the browser's copy (`has`) is the same. A phone fetched all of them, megabytes, at each opening.
/// (Parts, not `tauri::Asset`, which is non-exhaustive and so cannot be built in a test.)
fn asset_response(bytes: Vec<u8>, mime_type: String, csp_header: Option<String>, path: &str, has: Option<&axum::http::HeaderValue>) -> Response {
    use sha2::{Digest, Sha256};
    let page = mime_type.starts_with("text/html");
    let csp = csp_header.or_else(|| page.then(|| ui_csp(&bytes)));
    // A missing file's name is answered with the page, which must not be kept in its place.
    let (keep, etag) = if path.starts_with("/assets/") && !page {
        ("public, max-age=31536000, immutable", String::new())
    } else {
        ("no-cache", format!("\"{:x}\"", Sha256::digest(&bytes)))
    };
    // A proxy on the way, or our own compressing, may have marked it weak.
    let same = !etag.is_empty() && has.and_then(|h| h.to_str().ok()).is_some_and(|h| h.trim_start_matches("W/") == etag);
    let mut res = ([(header::CONTENT_TYPE, mime_type), (header::CACHE_CONTROL, keep.into())], if same { Vec::new() } else { bytes }).into_response();
    if same {
        *res.status_mut() = StatusCode::NOT_MODIFIED;
    }
    if !etag.is_empty() {
        res.headers_mut().insert(header::ETAG, etag.parse().expect("hex in quotes"));
    }
    if let Some(csp) = csp.and_then(|c| c.parse().ok()) {
        res.headers_mut().insert(header::CONTENT_SECURITY_POLICY, csp);
    }
    res
}

/// The served UI's content security policy (2 Dec): scripts only from the
/// app's own files and the page's own inline ones (by hash, so an injected
/// one never runs), no plugins, no `<base>` and no framing by another site.
/// Styles may be inline (React and Mermaid write them). Inter is our own; a
/// font picked in Settings → Appearance comes from Google Fonts. Images may come from any https site
/// (a model's Markdown, favicons) and `fetch` too (a zone imported by URL),
/// so this is about running code, not about where data can go.
/// shortcut: a cheat sheet shown in a `srcdoc` frame inherits it, so a sheet's
/// own scripts do not run in a browser. An HTML file in the viewer is served
/// from `/api/local/file/…` instead (`file`), on the loopback tab only.
fn ui_csp(page: &[u8]) -> String {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    let page = String::from_utf8_lossy(page);
    let mut hashes = String::new();
    for tag in page.split("<script").skip(1) {
        let Some((attrs, rest)) = tag.split_once('>') else { continue };
        if attrs.contains("src=") {
            continue;
        }
        let body = rest.split("</script>").next().unwrap_or("");
        let h = base64::engine::general_purpose::STANDARD.encode(Sha256::digest(body.as_bytes()));
        hashes.push_str(&format!(" 'sha256-{h}'"));
    }
    format!(
        "default-src 'self'; script-src 'self'{hashes}; worker-src 'self' blob:; \
         style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; font-src 'self' data: https://fonts.gstatic.com; \
         img-src 'self' data: blob: https:; media-src 'self' data: blob:; connect-src 'self' data: blob: https:; \
         frame-src 'self' blob: data:; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'"
    )
}

/// Whether the network API serves the UI for `path` (0.21): only with the LAN
/// bind and `apiServeUi` both on, or to a request for its Tailscale HTTPS
/// address (`tailnet`, while that is on), and never for an `/api/` path — so
/// `/api/local/*`, which only the loopback listener mounts, cannot land here.
pub fn network_serves_ui(settings: &Value, tailnet: bool, path: &str) -> bool {
    let on = |k: &str| settings.get(k).and_then(Value::as_bool).unwrap_or(false);
    (tailnet || on("apiLan") && on("apiServeUi")) && path != "/api" && !path.starts_with("/api/")
}

/// The network router's fallback: the same files as the loopback listener's
/// [`asset`], when the user has asked for them. Read per request, so a PATCH of
/// `app_settings` applies without restarting the server.
pub async fn network_asset(State(st): State<ApiState>, headers: axum::http::HeaderMap, uri: Uri) -> Response {
    let raw: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
            .fetch_optional(&st.db)
            .await
            .ok()
            .flatten();
    let settings = raw.and_then(|s| serde_json::from_str::<Value>(&s).ok()).unwrap_or(Value::Null);
    // The guest pages are pages of the app's build: their scripts come from /assets/ while something is shared.
    let guest_assets = (uri.path().starts_with("/assets/") || uri.path() == "/pdf.worker.min.mjs")
        && crate::remote::share::any_active(&st.db).await;
    let tailnet = crate::remote::tailnet::is_host(headers.get(header::HOST).and_then(|h| h.to_str().ok()));
    if !guest_assets && !network_serves_ui(&settings, tailnet, uri.path()) {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "no such route" }))).into_response();
    }
    asset(State(st), headers, uri).await
}

#[derive(Deserialize)]
pub struct InvokeBody {
    command: String,
    #[serde(default)]
    args: Value,
}

fn arg<T: serde::de::DeserializeOwned>(args: &Value, key: &str) -> Result<T, ApiError> {
    serde_json::from_value(args.get(key).cloned().unwrap_or(Value::Null))
        .map_err(|e| ApiError(AppError::Invalid(format!("'{key}': {e}"))))
}

async fn refuse_locked(st: &ApiState, chat_id: &str) -> Result<(), ApiError> {
    match crate::chat_lock::lock_root(&st.db, chat_id).await {
        Ok(None) => Ok(()),
        // This tab's own unlock, from the request's scope (`chat_lock_mw`).
        Ok(Some(root)) if crate::chat_lock::is_unlocked(&root) => Ok(()),
        Ok(Some(root)) if root == crate::chat_lock::DELETED => Err(ApiError(crate::chat_lock::gone(chat_id))),
        Ok(Some(_)) => Err(ApiError(AppError::Invalid(crate::chat_lock::LOCKED_MESSAGE.into()))),
        Err(e) => Err(ApiError(e.into())),
    }
}

/// The GUI-only commands a browser on this machine may use.
///
/// Each is GUI-only because a *remote* caller cannot see or use the result — a
/// dialog or an Explorer window opens on a screen it is not looking at — not
/// because the user should not have it. The person at this tab is at that
/// screen. Not on the list, deliberately: changing chat locks or passwords
/// (a tab unlocks a chat for itself over the ordinary route, as a phone does),
/// the API's own settings and token, the database reset, and the desktop's
/// microphone (a tab records in the browser, as a phone does).
///
/// Reached only on the loopback listener (the route is not mounted anywhere
/// else, so neither `app_control` nor a paired phone can call it), and only
/// with a browser session. The frontend's copy of the list is `LOCAL_OK` in
/// `src/lib/remote/transport.ts`; this match is the gate.
pub async fn invoke(
    State(st): State<ApiState>,
    caller: Option<Extension<DeviceAuth>>,
    Json(body): Json<InvokeBody>,
) -> ApiResult<Response> {
    if !matches!(caller.as_deref(), Some(DeviceAuth::LocalBrowser(_))) {
        return Ok((StatusCode::FORBIDDEN, Json(json!({ "error": "browser sessions only" })))
            .into_response());
    }
    use crate::commands::{attachments, files, layout, projects};
    let a = &body.args;
    let state = || st.app.state::<AppState>();
    let value = match body.command.as_str() {
        "dialog_open" => dialog(&st.app, a.clone(), false).await?,
        "dialog_save" => dialog(&st.app, a.clone(), true).await?,
        "open_path" => files::open_path(arg(a, "path")?).await.map(|_| Value::Null)?,
        "changes_waiting" => crate::unsaved::changes_waiting(arg(a, "page")?, arg(a, "waiting")?).await.map(|_| Value::Null)?,
        "reveal_path" => files::reveal_path(arg(a, "path")?).await.map(|_| Value::Null)?,
        "read_output_file" => json!(files::read_output_file(arg(a, "path")?).await?),
        "report_layout" => layout::report_layout(st.app.clone(), arg(a, "layout")?, arg(a, "folded")?, arg(a, "window")?).await.map(|_| Value::Null)?,
        // The window's `mzfile` grant, as a URL this tab can load (`file` below).
        "allow_preview" => {
            let project: Option<String> = arg(a, "project")?;
            json!(crate::preview::preview_link(&arg::<String>(a, "path")?, project.as_deref()))
        }
        "write_export_bytes" => {
            attachments::write_export_bytes(st.app.clone(), arg(a, "path")?, arg(a, "b64")?).await?;
            Value::Null
        }
        "write_export_file" => {
            attachments::write_export_file(st.app.clone(), arg(a, "path")?, arg(a, "contents")?).await?;
            Value::Null
        }
        "save_pdf_attachment" => {
            let chat_id: String = arg(a, "chatId")?;
            refuse_locked(&st, &chat_id).await?;
            json!(attachments::save_pdf_attachment(state(), chat_id, arg(a, "fileName")?, arg(a, "pagesB64")?).await?)
        }
        "upload_attachment" => {
            let chat_id: String = arg(a, "chatId")?;
            refuse_locked(&st, &chat_id).await?;
            json!(attachments::upload_attachment(state(), chat_id, arg(a, "filePath")?).await?)
        }
        "get_attachment_images" => {
            json!(attachments::get_attachment_images(state(), arg(a, "attachmentId")?).await?)
        }
        // This machine's own Claude Code setup, read for the import dialog:
        // the browser tab is on the same machine, unlike a paired device.
        "scan_claude_code" => json!(crate::claude_import::scan_claude_code(state()).await?),
        "add_project_sources" => json!(
            projects::add_project_sources(st.app.clone(), state(), arg(a, "projectId")?, arg(a, "paths")?)
                .await?
        ),
        other => {
            return Ok((
                StatusCode::FORBIDDEN,
                Json(json!({ "error": format!("\"{other}\" is not available in the browser — open the app window from the tray") })),
            )
                .into_response())
        }
    };
    Ok(Json(json!({ "value": value })).into_response())
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct DialogOptions {
    title: Option<String>,
    filters: Vec<DialogFilter>,
    multiple: bool,
    directory: bool,
    default_path: Option<String>,
}

#[derive(Deserialize)]
struct DialogFilter {
    name: String,
    extensions: Vec<String>,
}

/// The plugin's `open`/`save`, run on the desktop. Same answers as the plugin
/// gives the window: a path, a list of paths, or null for a cancel.
async fn dialog(app: &AppHandle, options: Value, save: bool) -> Result<Value, ApiError> {
    use tauri_plugin_dialog::DialogExt;
    let o: DialogOptions = serde_json::from_value(options)
        .map_err(|e| ApiError(AppError::Invalid(format!("dialog options: {e}"))))?;
    let mut b = app.dialog().file();
    if let Some(t) = o.title {
        b = b.set_title(t);
    }
    for f in &o.filters {
        let ext: Vec<&str> = f.extensions.iter().map(String::as_str).collect();
        b = b.add_filter(&f.name, &ext);
    }
    if let Some(p) = o.default_path.map(std::path::PathBuf::from) {
        if p.is_dir() {
            b = b.set_directory(&p);
        } else {
            if let Some(dir) = p.parent().filter(|d| d.is_dir()) {
                b = b.set_directory(dir);
            }
            if let Some(name) = p.file_name() {
                b = b.set_file_name(name.to_string_lossy());
            }
        }
    }
    let one = |p: Option<tauri_plugin_dialog::FilePath>| p.map(|p| json!(p.to_string())).unwrap_or(Value::Null);
    let many = |p: Option<Vec<tauri_plugin_dialog::FilePath>>| {
        p.map(|v| json!(v.iter().map(|p| p.to_string()).collect::<Vec<_>>())).unwrap_or(Value::Null)
    };
    // The blocking calls wait for the person; off the async workers.
    tokio::task::spawn_blocking(move || match (save, o.directory, o.multiple) {
        (true, _, _) => one(b.blocking_save_file()),
        #[cfg(desktop)]
        (false, true, true) => many(b.blocking_pick_folders()),
        #[cfg(desktop)]
        (false, true, false) => one(b.blocking_pick_folder()),
        // A phone has no folder picker.
        #[cfg(mobile)]
        (false, true, _) => Value::Null,
        (false, false, true) => many(b.blocking_pick_files()),
        (false, false, false) => one(b.blocking_pick_file()),
    })
    .await
    .map_err(|e| ApiError(AppError::Other(format!("dialog: {e}"))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_profile_does_not_take_the_users_port() {
        assert_eq!(preferred_port(None), 8766);
        assert_eq!(preferred_port(Some("default")), 8766);
        assert_eq!(preferred_port(Some("w1")), 0);
    }

    #[test]
    fn a_code_works_once_and_only_while_fresh() {
        let mut l = Logins::default();
        let t0 = Moment::now();
        let code = l.mint(t0);
        let token = l.redeem(&code, t0 + Duration::from_secs(5)).expect("fresh code redeems");
        assert!(l.sessions.contains(&token));
        assert!(l.redeem(&code, t0 + Duration::from_secs(6)).is_none(), "single use");

        let stale = l.mint(t0);
        assert!(l.redeem(&stale, t0 + CODE_TTL).is_none(), "expired");
        assert!(l.redeem(&stale, t0).is_none(), "an expired try still burns it");
        assert!(l.redeem("made-up", t0).is_none());
    }

    #[test]
    fn minting_sweeps_expired_codes() {
        let mut l = Logins::default();
        let t0 = Moment::now();
        l.mint(t0);
        l.mint(t0 + CODE_TTL + Duration::from_secs(1));
        assert_eq!(l.codes.len(), 1);
    }

    #[test]
    fn the_network_api_takes_ips_and_its_own_name_but_not_a_rebound_domain() {
        for ok in [
            None,
            Some("127.0.0.1:8765"),
            Some("192.168.1.3:8765"),
            Some("192.168.1.3"),
            Some("[::1]:8765"),
            Some("localhost:8765"),
            Some("Mac-mini:8765"),
            Some("mac-mini.local:8765"),
        ] {
            assert!(lan_host_allowed(ok, "Mac-mini", ""), "{ok:?}");
        }
        assert!(lan_host_allowed(Some("mac-mini.local"), "Mac-mini.local", ""));
        // A macOS hostname with a domain: the whole name, its first label, and
        // the mDNS instance the app advertises (dots made dashes, `.local`).
        for ok in ["Mac-mini.lan:8765", "mac-mini", "Mac-mini.local:8765", "mac-mini-lan.local", "mac-mini-lan", "localhost.:8765", "mac-mini.local.:8765"] {
            assert!(lan_host_allowed(Some(ok), "Mac-mini.lan", "Mac-mini-lan"), "{ok:?}");
        }
        for bad in ["mac-mini.evil.example", "lan", "mac-mini.lan.evil.example", "evil.local", ".", "..", "local"] {
            assert!(!lan_host_allowed(Some(bad), "Mac-mini.lan", "Mac-mini-lan"), "{bad:?}");
        }
        for bad in [
            Some("evil.example:8765"),
            Some("localhost.evil.example:8765"),
            Some("mac-mini.evil.example"),
            Some("192.168.1.3.nip.io:8765"),
            Some(""),
        ] {
            assert!(!lan_host_allowed(bad, "Mac-mini", ""), "{bad:?}");
        }
        // An unknown machine name never matches an empty host.
        assert!(!lan_host_allowed(Some("anything"), "", ""));
        assert!(!lan_host_allowed(Some(".local"), "", ""));
    }

    #[test]
    fn the_network_serves_the_ui_only_with_both_switches_and_never_an_api_path() {
        let both = json!({ "apiLan": true, "apiServeUi": true });
        assert!(network_serves_ui(&both, false, "/"));
        assert!(network_serves_ui(&both, false, "/assets/index-abc.js"));
        for off in [json!({}), json!({ "apiLan": true }), json!({ "apiServeUi": true }), json!({ "apiLan": false, "apiServeUi": true }), Value::Null] {
            assert!(!network_serves_ui(&off, false, "/"), "{off}");
        }
        for p in ["/api/local/invoke", "/api/local/login", "/api/local", "/api", "/api/anything"] {
            assert!(!network_serves_ui(&both, false, p), "{p}");
            assert!(!network_serves_ui(&Value::Null, true, p), "tailnet {p}");
        }
        // Its Tailscale HTTPS address serves the UI on its own switch.
        assert!(network_serves_ui(&Value::Null, true, "/"));
        assert!(network_serves_ui(&Value::Null, true, "/manifest.json"));
    }

    #[test]
    fn a_page_gets_the_ui_csp_with_its_inline_scripts_hashed() {
        let page = b"<html><script>var a = 1;</script><script type=\"module\" src=\"/x.js\"></script></html>";
        let res = asset_response(page.to_vec(), "text/html".into(), None, "/index.html", None);
        let csp = res.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().to_string();
        // sha256 of "var a = 1;" (openssl), as a browser computes it for the inline script.
        assert!(csp.contains("script-src 'self' 'sha256-+dZ6udsWxNVoGfScAq7t5IIF5UJb4F6RhjbN6oe1p4w=';"), "{csp}");
        assert_eq!(csp.matches("'sha256-").count(), 1, "the script with a src needs no hash");
        assert!(csp.contains("connect-src 'self' data: blob: https:"), "a recording arrives as a data address and is read by fetch: {csp}");
        assert!(csp.contains("object-src 'none'") && csp.contains("frame-ancestors 'none'"));
        // A script or style file needs none; only a page is a document.
        let js = asset_response(b"x".to_vec(), "text/javascript".into(), None, "/assets/x.js", None);
        assert!(js.headers().get(header::CONTENT_SECURITY_POLICY).is_none());
    }

    #[test]
    fn an_asset_carries_its_csp() {
        let res = asset_response(b"<html>".to_vec(), "text/html".into(), Some("default-src 'self'".into()), "/index.html", None);
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()[header::CONTENT_SECURITY_POLICY], "default-src 'self'");
        assert_eq!(res.headers()[header::CONTENT_TYPE], "text/html");
    }

    #[test]
    fn a_browser_fetches_the_apps_files_once() {
        let get = |path: &str, mime: &str, has: Option<&axum::http::HeaderValue>| asset_response(b"abc".to_vec(), mime.into(), None, path, has);
        let kept = |r: &Response| r.headers()[header::CACHE_CONTROL].to_str().unwrap().contains("immutable");
        assert!(kept(&get("/assets/main-D0.js", "text/javascript", None)));
        assert!(!kept(&get("/assets/gone.js", "text/html", None)), "the page in a missing file's place");
        let worker = get("/pdf.worker.min.mjs", "text/javascript", None);
        assert!(!kept(&worker) && worker.status() == StatusCode::OK);
        let tag = worker.headers()[header::ETAG].clone();
        assert_eq!(get("/pdf.worker.min.mjs", "text/javascript", Some(&tag)).status(), StatusCode::NOT_MODIFIED);
        assert_eq!(get("/pdf.worker.min.mjs", "text/javascript", Some(&"\"old\"".parse().unwrap())).status(), StatusCode::OK);
    }

    #[test]
    fn only_our_own_host_name_is_accepted() {
        assert!(host_allowed(Some("127.0.0.1:8766"), 8766));
        assert!(host_allowed(Some("LOCALHOST:8766"), 8766));
        for bad in [
            Some("evil.example:8766"), // DNS rebinding
            Some("127.0.0.1:8765"),
            Some("127.0.0.1"),
            Some("192.168.1.5:8766"),
            Some("localhost.evil.example:8766"),
            None,
        ] {
            assert!(!host_allowed(bad, 8766), "{bad:?}");
        }
    }
}
