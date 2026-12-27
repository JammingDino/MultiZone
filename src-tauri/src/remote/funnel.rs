//! A public link for a share, through Tailscale Funnel (live sharing phase 3,
//! docs/LIVE_SHARING.md).
//!
//! Funnel gives one port of this computer a public `https://<name>.ts.net`
//! address. What it points at is never the app's API: it is a listener of its
//! own on `127.0.0.1`, started for the first public share and stopped with the
//! last, whose router mounts only the guest page and the guest routes
//! ([`crate::api::build_public_router`]). [`allow_only`] wraps it and refuses
//! every other path before routing, so a host route can't be reached by a
//! mistake in what the router mounts either. On that listener a guest can join,
//! and use a token, only for a share that is public ([`PublicListener`]), so a
//! network-only share's code doesn't work from the internet.
//!
//! Funnel goes off when the last public share ends (stopped, its public link
//! switched off, or the chat deleted, which [`watch`] notices), when the app
//! quits ([`off_on_exit`]), and at the next start if the app died with it on
//! ([`clean_up_after_crash`]).

use crate::api::ApiState;
use axum::{
    extract::{Request, State},
    http::{header, Method, StatusCode, Uri},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};


/// The Funnel port. Not 443, so a Funnel the user runs for something else on
/// 443 is neither replaced nor turned off by the app.
pub const FUNNEL_PORT: u16 = 8443;
const CLI_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
const MARKER: &str = "funnel-on";

pub const NOT_INSTALLED: &str =
    "Tailscale isn't installed on this computer, so there is no public link. Install it from tailscale.com, sign in, and try again.";
pub const NOT_SIGNED_IN: &str = "Tailscale isn't signed in on this computer. Open Tailscale, sign in, and try again.";
pub const NOT_RUNNING: &str = "Tailscale isn't running on this computer. Open Tailscale, switch it on, and try again.";
pub const NOT_ALLOWED: &str = "Your tailnet doesn't allow Funnel, which a public link needs. The tailnet's admin turns it on in the Tailscale admin console: Access controls, the \"funnel\" node attribute, with HTTPS certificates on.";

/// Marks a request that came in on the public listener.
#[derive(Clone, Copy)]
pub struct PublicListener;

/// The chats whose share is public, and the Funnel address while it is on.
static PUBLIC: Mutex<(Option<String>, Option<HashSet<String>>)> = Mutex::new((None, None));
/// Serialises turning Funnel on and off, and holds the public listener.
static LISTENER: tokio::sync::Mutex<Option<crate::api::ApiHandle>> = tokio::sync::Mutex::const_new(None);

pub fn is_public(chat_id: &str) -> bool {
    PUBLIC.lock().map(|p| p.1.as_ref().is_some_and(|s| s.contains(chat_id))).unwrap_or(false)
}

#[cfg(test)]
pub(crate) fn mark_public(chat_id: &str, on: bool) {
    let mut p = PUBLIC.lock().unwrap();
    let set = p.1.get_or_insert_with(HashSet::new);
    if on { set.insert(chat_id.into()); } else { set.remove(chat_id); }
}

/// The public address of a public chat's share (`https://<name>.ts.net:8443`).
pub fn public_base(chat_id: &str) -> Option<String> {
    if !is_public(chat_id) {
        return None;
    }
    PUBLIC.lock().ok().and_then(|p| p.0.clone())
}

fn public_chats() -> Vec<String> {
    PUBLIC.lock().map(|p| p.1.iter().flatten().cloned().collect()).unwrap_or_default()
}

/// Is anything shared on the open internet now?
pub fn any_public() -> bool {
    !public_chats().is_empty()
}

// ─── The Tailscale CLI ──────────────────────────────────────────────────────

/// `MULTIZONE_TAILSCALE` (tests point it at a fake), else `tailscale` on PATH,
/// else where the installers put it (an app opened from the Dock has a short PATH).
pub(crate) fn cli_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("MULTIZONE_TAILSCALE") {
        let p = PathBuf::from(p);
        return p.is_file().then_some(p);
    }
    let exe = if cfg!(windows) { "tailscale.exe" } else { "tailscale" };
    std::env::var_os("PATH")
        .and_then(|paths| std::env::split_paths(&paths).map(|d| d.join(exe)).find(|p| p.is_file()))
        .or_else(|| {
            [
                "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
                "/opt/homebrew/bin/tailscale",
                "/usr/local/bin/tailscale",
                "/usr/bin/tailscale",
                r"C:\Program Files\Tailscale\tailscale.exe",
            ]
            .iter()
            .map(PathBuf::from)
            .find(|p| p.is_file())
        })
}

/// Run the CLI, stdout and stderr together. A command that waits (Funnel not
/// yet allowed: it prints a link and waits for the admin) is stopped after
/// [`CLI_TIMEOUT`] and what it printed so far is the error.
pub(crate) async fn run<S: AsRef<std::ffi::OsStr>>(cli: &Path, args: &[S]) -> Result<String, String> {
    use tokio::io::AsyncReadExt;
    let mut child = crate::util::program::quiet(cli)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { NOT_INSTALLED.to_string() } else { e.to_string() })?;
    let read = |pipe: Option<Box<dyn tokio::io::AsyncRead + Unpin + Send>>| {
        tokio::spawn(async move {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut buf).await;
            }
            buf
        })
    };
    let out = read(child.stdout.take().map(|p| Box::new(p) as _));
    let err = read(child.stderr.take().map(|p| Box::new(p) as _));
    let status = match tokio::time::timeout(CLI_TIMEOUT, child.wait()).await {
        Ok(s) => s.ok(),
        Err(_) => {
            let _ = child.kill().await;
            None
        }
    };
    let mut text = String::from_utf8_lossy(&out.await.unwrap_or_default()).into_owned();
    if status.is_some_and(|s| s.success()) {
        return Ok(text); // without its warnings (another version than its service): they would spoil the JSON
    }
    text.push_str(&String::from_utf8_lossy(&err.await.unwrap_or_default()));
    match status {
        Some(_) => Err(text),
        None => Err(format!("Tailscale didn't finish in {} seconds. {text}", CLI_TIMEOUT.as_secs())),
    }
}

/// This computer's Tailscale name from `tailscale status --json`, or why there is none.
pub fn parse_status(json: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(json).map_err(|_| explain(json))?;
    match v.get("BackendState").and_then(Value::as_str).unwrap_or("") {
        "Running" => {}
        "NeedsLogin" | "NoState" | "NeedsMachineAuth" => return Err(NOT_SIGNED_IN.into()),
        _ => return Err(NOT_RUNNING.into()),
    }
    let name = v.pointer("/Self/DNSName").and_then(Value::as_str).unwrap_or("").trim_end_matches('.').to_string();
    if name.is_empty() {
        return Err("This computer has no Tailscale name yet: turn on MagicDNS in the Tailscale admin console and try again.".into());
    }
    Ok(name)
}

/// What the CLI's complaint means for the user.
pub fn explain(out: &str) -> String {
    let lower = out.to_lowercase();
    let link = out.split_whitespace().find(|w| w.starts_with("https://login.tailscale.com/"));
    if lower.contains("funnel") && ["not enabled", "not available", "not allowed", "node attribute", "login.tailscale.com/f/", "nodeattr"].iter().any(|s| lower.contains(s))
        || lower.contains("https") && lower.contains("not enabled")
    {
        return match link {
            Some(l) => format!("{NOT_ALLOWED} Or open {l}"),
            None => NOT_ALLOWED.into(),
        };
    }
    if lower.contains("needslogin") || lower.contains("logged out") || lower.contains("not logged in") || lower.contains("log in") {
        return NOT_SIGNED_IN.into();
    }
    if lower.contains("failed to connect") || lower.contains("is tailscaled running") || lower.contains("not running") {
        return NOT_RUNNING.into();
    }
    // A JSON answer ("{" first line) says nothing as a line: take its error text, else say it was unreadable.
    let json_err = serde_json::from_str::<Value>(out.trim()).ok().map(|v| ["error", "Error", "message", "Message"].iter().find_map(|k| v.get(k).and_then(Value::as_str)).unwrap_or("it gave no readable reason").to_string());
    let first = json_err.as_deref().unwrap_or_else(|| out.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("no answer"));
    format!("Tailscale refused the public link: {first}")
}

/// The file that says Funnel is on, in the profile's folder (set at start).
static MARKER_PATH: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

fn marker() -> Option<PathBuf> {
    MARKER_PATH.get().cloned()
}

// ─── On and off ─────────────────────────────────────────────────────────────

/// Make a chat's share public: start the public listener and Funnel if this is
/// the first, and return the public address.
pub async fn enable(app: &AppHandle, chat_id: &str) -> crate::error::AppResult<String> {
    use crate::error::AppError;
    let mut listener = LISTENER.lock().await;
    if let Some(base) = public_base(chat_id) {
        return Ok(base);
    }
    let running = PUBLIC.lock().ok().and_then(|p| p.0.clone());
    let base = match running {
        Some(b) => b,
        None => {
            let cli = cli_path().ok_or_else(|| AppError::Invalid(NOT_INSTALLED.into()))?;
            let status = run(&cli, &["status", "--json"]).await.map_err(|e| AppError::Invalid(explain(&e)))?;
            let name = parse_status(&status).map_err(AppError::Invalid)?;
            if listener.is_none() {
                *listener = Some(crate::api::start_public(app).await?);
            }
            let port = listener.as_ref().map(|h| h.port).unwrap_or(0);
            let target = format!("http://127.0.0.1:{port}");
            let https = format!("--https={FUNNEL_PORT}");
            // Before it is on, so a crash in the middle is cleaned up too.
            if let Some(m) = marker() {
                std::fs::write(m, "")?;
            }
            if let Err(e) = run(&cli, &["funnel", "--bg", &https, &target]).await {
                if let Some(h) = listener.take() {
                    h.stop();
                }
                // It may have half-applied before failing or timing out.
                is_off(run(&cli, &["funnel", &https, "off"]).await, marker().as_deref());
                return Err(AppError::Invalid(explain(&e)));
            }
            let base = format!("https://{name}:{FUNNEL_PORT}");
            if let Ok(mut p) = PUBLIC.lock() {
                p.0 = Some(base.clone());
            }
            if let Some(st) = app.try_state::<crate::state::AppState>() {
                tauri::async_runtime::spawn(watch(st.db.clone()));
            }
            base
        }
    };
    if let Ok(mut p) = PUBLIC.lock() {
        p.1.get_or_insert_with(HashSet::new).insert(chat_id.to_string());
    }
    tracing::info!("public link on for a shared chat ({base})");
    Ok(base)
}

/// The chat's share is no longer public; the last one turns Funnel off. A no-op
/// for a chat that wasn't public, so every share's end can call it.
pub async fn release(chat_id: &str) {
    if !is_public(chat_id) {
        return;
    }
    let mut listener = LISTENER.lock().await;
    let last = PUBLIC
        .lock()
        .map(|mut p| {
            if let Some(s) = p.1.as_mut() {
                s.remove(chat_id);
            }
            let last = p.1.as_ref().map_or(true, |s| s.is_empty());
            if last {
                p.0 = None;
            }
            last
        })
        .unwrap_or(false);
    if !last {
        return;
    }
    if let Some(cli) = cli_path() {
        is_off(run(&cli, &["funnel", &format!("--https={FUNNEL_PORT}"), "off"]).await, marker().as_deref());
    }
    if let Some(h) = listener.take() {
        h.stop();
    }
    tracing::info!("public link off: no public shares left");
}

/// While Funnel is on: a public share whose chat was deleted (or its share
/// ended some other way) is let go, so the last one turns Funnel off.
async fn watch(db: sqlx::SqlitePool) {
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(20)).await;
        let chats = public_chats();
        if chats.is_empty() {
            return;
        }
        for c in chats {
            if matches!(crate::remote::share::active(&db, &c).await, Ok(None)) {
                release(&c).await;
            }
        }
    }
}

/// On quitting: Funnel off, synchronously, if the app turned it on.
pub fn off_on_exit() {
    let on = PUBLIC.lock().map(|p| p.0.is_some()).unwrap_or(false) || marker().is_some_and(|m| m.exists());
    if on {
        off_blocking(cli_path().as_deref(), marker().as_deref());
    }
}

/// At start: a Funnel the app left on when it died last time goes off.
pub fn clean_up_after_crash(app_data_dir: &Path) {
    let m = app_data_dir.join(MARKER);
    let _ = MARKER_PATH.set(m.clone());
    if m.exists() {
        std::thread::spawn(move || {
            // A share made public meanwhile waits for this, or has its own link on already.
            let _one = LISTENER.blocking_lock();
            if !any_public() {
                off_blocking(cli_path().as_deref(), Some(&m));
            }
        });
    }
}

fn off_blocking(cli: Option<&Path>, marker: Option<&Path>) {
    if let Some(cli) = cli {
        is_off(super::tailnet::run_blocking(cli, &["funnel", &format!("--https={FUNNEL_PORT}"), "off"]), marker);
    }
}

/// What Tailscale answered to "off". The marker stays unless it is off, so the app's quitting and its next start ask again.
fn is_off(answer: Result<String, String>, marker: Option<&Path>) {
    match answer {
        // It says so when there is nothing on.
        Err(e) if !e.contains("does not exist") => tracing::warn!("couldn't turn Tailscale Funnel off: {}", explain(&e)),
        _ => {
            if let Some(m) = marker {
                let _ = std::fs::remove_file(m);
            }
        }
    }
}

// ─── The public listener's gate ─────────────────────────────────────────────

/// Every path the public listener answers. Anything else, whatever the router
/// mounts, is refused by [`allow_only`].
pub fn public_allowed(method: &Method, path: &str) -> bool {
    if path.contains("..") || path.contains("//") || path.contains('%') || path.contains('\\') {
        return false;
    }
    match (method.as_str(), path) {
        ("GET" | "HEAD", "/guest" | "/guest/board" | "/pdf.worker.min.mjs") => true,
        ("GET" | "HEAD", p) if p.starts_with("/assets/") => true,
        ("POST", "/api/guest/join") => true,
        ("GET", "/api/guest/me" | "/api/guest/messages" | "/api/guest/events" | "/api/guest/board") => true,
        ("POST", "/api/guest/messages" | "/api/guest/typing" | "/api/guest/board/cursor" | "/api/guest/board/image" | "/api/guest/key") => true,
        ("PUT", "/api/guest/board") => true,
        ("DELETE", "/api/guest/key") | ("PATCH", "/api/guest/me") => true,
        _ => false,
    }
}

/// The public listener's outermost layer: the allowlist, and the mark that
/// pins joins and tokens to public shares.
pub async fn allow_only(mut req: Request, next: Next) -> Response {
    if !public_allowed(req.method(), req.uri().path()) {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "no such route" }))).into_response();
    }
    req.extensions_mut().insert(PublicListener);
    next.run(req).await
}

/// The public listener's fallback: a guest page loads the app's
/// scripts from `/assets/`, served only while something is shared publicly, and
/// never a page (the resolver would hand back the app's `index.html` for an
/// unknown path).
pub async fn public_asset(State(st): State<ApiState>, headers: axum::http::HeaderMap, uri: Uri) -> Response {
    let p = uri.path();
    if any_public() && (p.starts_with("/assets/") || p == "/pdf.worker.min.mjs") {
        let res = crate::remote::local::asset(State(st), headers, uri).await;
        let html = res.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|t| t.contains("html"));
        if res.status() != StatusCode::NOT_FOUND && !html {
            return res;
        }
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "no such route" }))).into_response()
}

// ─── Rate limit on joining ──────────────────────────────────────────────────

/// Failed joins a minute from one address, and joins of any kind from everyone.
pub const JOINS_PER_ADDRESS: u32 = 6;
pub const JOINS_PER_MINUTE: u32 = 30;

#[derive(Default)]
pub struct JoinLimiter {
    minute: u64,
    by_address: HashMap<String, u32>,
    total: u32,
}

impl JoinLimiter {
    pub fn allow(&mut self, address: &str, minute: u64) -> bool {
        if minute != self.minute {
            *self = JoinLimiter { minute, ..Default::default() };
        }
        if self.total >= JOINS_PER_MINUTE {
            return false;
        }
        let n = self.by_address.entry(address.to_string()).or_default();
        if *n >= JOINS_PER_ADDRESS {
            return false;
        }
        *n += 1;
        self.total += 1;
        true
    }

    /// It got in, so it doesn't count toward its address's tries: friends behind one router share an address. Counted
    /// first and given back, so many guesses sent at once can't all pass.
    fn joined(&mut self, address: &str, minute: u64) {
        if let Some(n) = self.by_address.get_mut(address).filter(|_| minute == self.minute) {
            *n = n.saturating_sub(1);
        }
    }
}

static JOINS: std::sync::LazyLock<Mutex<JoinLimiter>> = std::sync::LazyLock::new(Default::default);

/// Who is joining: Funnel connects from this computer and names the caller last in
/// `X-Forwarded-For`; only it can reach the loopback listener from outside. On the network that header is anyone's to write.
fn caller(req: &Request) -> String {
    let named = || req.headers().get_all("x-forwarded-for").iter().next_back()?.to_str().ok()?.rsplit(',').next()?.trim().parse::<std::net::IpAddr>().ok();
    req.extensions()
        .get::<PublicListener>()
        .and_then(|_| named())
        .or_else(|| req.extensions().get::<axum::extract::ConnectInfo<std::net::SocketAddr>>().map(|c| c.0.ip()))
        .map(|ip| ip.to_string())
        .unwrap_or_default()
}

/// `POST /api/guest/join`, on the network and the public listener: at most
/// [`JOINS_PER_ADDRESS`] failed ones a minute from one address and [`JOINS_PER_MINUTE`] from all.
pub async fn join_limit(req: Request, next: Next) -> Response {
    let minute = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() / 60).unwrap_or(0);
    let from = caller(&req);
    let ok = JOINS.lock().map(|mut l| l.allow(&from, minute)).unwrap_or(false);
    if !ok {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, "60")],
            Json(json!({ "error": "too many tries to join: wait a minute and try again" })),
        )
            .into_response();
    }
    let answer = next.run(req).await;
    if answer.status().is_success() {
        if let Ok(mut l) = JOINS.lock() {
            l.joined(&from, minute);
        }
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guest_route(method: &str, path: &str) -> bool {
        path.starts_with("/api/guest/") || path.starts_with("/guest") || (method == "GET" && path == "/pdf.worker.min.mjs")
    }

    #[test]
    fn every_host_route_is_refused_on_the_public_listener() {
        for r in crate::api::routes::ROUTES {
            let path = r.path.split('/').map(|s| if s.starts_with(':') || s.starts_with('*') { "x" } else { s }).collect::<Vec<_>>().join("/");
            let method = Method::from_bytes(r.method.as_bytes()).unwrap();
            assert_eq!(public_allowed(&method, &path), guest_route(r.method, &path), "{} {}", r.method, path);
        }
        for p in ["/", "/index.html", "/api", "/api/health", "/api/routes", "/api/local/invoke", "/api/local/login", "/api/pair",
            "/api/pair/request", "/api/hooks/abc", "/api/chats", "/api/settings", "/guest/", "/guest/../api/chats",
            "/assets/../index.html", "/assets/%2e%2e/index.html", "//api/chats", "/api/chats/c/turn-state", "/api/guest", "/api/guest/join/x"]
        {
            for m in [Method::GET, Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
                assert!(!public_allowed(&m, p), "{m} {p}");
            }
        }
        assert!(public_allowed(&Method::GET, "/guest"));
        assert!(public_allowed(&Method::POST, "/api/guest/join"));
        assert!(!public_allowed(&Method::GET, "/api/guest/join"));
        assert!(public_allowed(&Method::GET, "/assets/index-abc.js"));
        assert!(!public_allowed(&Method::POST, "/assets/index-abc.js"));
        assert!(public_allowed(&Method::POST, "/api/guest/key") && public_allowed(&Method::DELETE, "/api/guest/key"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_that_could_not_be_switched_off_is_tried_again() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join(MARKER);
        let cli = |body: &str| {
            use std::os::unix::fs::PermissionsExt;
            let p = dir.path().join("tailscale");
            std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        };
        std::fs::write(&marker, "").unwrap();
        off_blocking(None, Some(&marker));
        assert!(marker.exists(), "no Tailscale to ask");
        off_blocking(Some(&cli("echo 'failed to connect to local tailscaled' >&2; exit 1")), Some(&marker));
        assert!(marker.exists(), "it did not answer");
        off_blocking(Some(&cli("echo 'error: handler does not exist' >&2; exit 1")), Some(&marker));
        assert!(!marker.exists(), "there was nothing on");
        std::fs::write(&marker, "").unwrap();
        off_blocking(Some(&cli("exit 0")), Some(&marker));
        assert!(!marker.exists());
    }

    /// `tailscale` updated and its service not yet: every answer comes with a warning beside it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_warning_beside_an_answer_is_no_part_of_it() {
        let sh = Path::new("/bin/sh");
        let args = ["-c", r#"echo 'Warning: client version "1.2" != tailscaled server version "1.1"' >&2; echo '{"BackendState":"Running","Self":{"DNSName":"mac.tail1.ts.net."}}'"#];
        assert_eq!(parse_status(&run(sh, &args).await.unwrap()).unwrap(), "mac.tail1.ts.net");
        assert_eq!(parse_status(&super::super::tailnet::run_blocking(sh, &args).unwrap()).unwrap(), "mac.tail1.ts.net");
        assert!(run(sh, &["-c", "echo no >&2; exit 1"]).await.unwrap_err().contains("no"));
    }

    #[test]
    fn joins_are_limited_per_address_and_overall() {
        let mut l = JoinLimiter::default();
        for _ in 0..JOINS_PER_ADDRESS {
            assert!(l.allow("1.2.3.4", 7));
        }
        assert!(!l.allow("1.2.3.4", 7), "a seventh try in the minute");
        assert!(l.allow("5.6.7.8", 7), "another address still gets in");
        assert!(l.allow("1.2.3.4", 8), "the next minute starts afresh");
        let mut l = JoinLimiter::default();
        for i in 0..JOINS_PER_MINUTE {
            assert!(l.allow(&format!("10.0.0.{i}"), 1));
        }
        assert!(!l.allow("10.0.1.1", 1), "everyone together past the minute's limit");
        let mut l = JoinLimiter::default();
        for _ in 0..JOINS_PER_ADDRESS * 2 {
            assert!(l.allow("1.2.3.4", 1), "friends behind one address all get in");
            l.joined("1.2.3.4", 1);
        }
        for _ in 0..JOINS_PER_ADDRESS {
            assert!(l.allow("1.2.3.4", 1));
        }
        assert!(!l.allow("1.2.3.4", 1), "wrong codes still count");
    }

    #[test]
    fn on_the_network_a_caller_is_its_address_whatever_it_says_of_itself() {
        let mut req = Request::builder().header("x-forwarded-for", "9.9.9.9").body(axum::body::Body::empty()).unwrap();
        req.extensions_mut().insert(axum::extract::ConnectInfo(std::net::SocketAddr::from(([10, 0, 0, 7], 1234))));
        assert_eq!(caller(&req), "10.0.0.7");
        req.extensions_mut().insert(PublicListener);
        assert_eq!(caller(&req), "9.9.9.9", "Funnel names the caller");
        for (sent, is) in [
            (&["1.1.1.1, 9.9.9.9"][..], "9.9.9.9"),
            (&["1.1.1.1", "9.9.9.9"], "9.9.9.9"),
            (&["2001:db8::1"], "2001:db8::1"),
            (&["1.1.1.1", ""], "10.0.0.7"),
            (&["1.1.1.1, "], "10.0.0.7"),
            (&["1.1.1.1", "\u{e9}"], "10.0.0.7"),
            (&["someone"], "10.0.0.7"),
        ] {
            req.headers_mut().remove("x-forwarded-for");
            for v in sent {
                req.headers_mut().append("x-forwarded-for", header::HeaderValue::from_bytes(v.as_bytes()).unwrap());
            }
            assert_eq!(caller(&req), is, "{sent:?}");
        }
    }

    #[test]
    fn status_and_complaints_read_as_what_to_do() {
        assert_eq!(parse_status(r#"{"BackendState":"Running","Self":{"DNSName":"mac.tail1.ts.net."}}"#).unwrap(), "mac.tail1.ts.net");
        assert_eq!(parse_status(r#"{"BackendState":"NeedsLogin","Self":{"DNSName":""}}"#).unwrap_err(), NOT_SIGNED_IN);
        assert_eq!(parse_status(r#"{"BackendState":"Stopped"}"#).unwrap_err(), NOT_RUNNING);
        assert!(parse_status(r#"{"BackendState":"Running","Self":{"DNSName":""}}"#).unwrap_err().contains("MagicDNS"));
        let e = explain("Funnel is not enabled on your tailnet.\nTo enable, visit:\n\n   https://login.tailscale.com/f/funnel?node=abc\n");
        assert!(e.starts_with(NOT_ALLOWED) && e.ends_with("https://login.tailscale.com/f/funnel?node=abc"), "{e}");
        assert_eq!(explain("error: Funnel not available; \"funnel\" node attribute not set."), NOT_ALLOWED);
        assert_eq!(explain("failed to connect to local tailscaled; it doesn't appear to be running"), NOT_RUNNING);
        assert!(explain("weird\nthing").ends_with("weird"));
        assert!(explain("{\n  \"Version\": \"1\"\n}").ends_with("it gave no readable reason"));
        assert!(explain(r#"{"error":"nope"}"#).ends_with("nope"));
    }
}
