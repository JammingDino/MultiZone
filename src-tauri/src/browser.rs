//! The agent's own browser (computer use phase 2, docs/BROWSER.md).
//!
//! The user's installed Chrome or Edge, started headless on a fresh profile in
//! the app's data folder, so the agent sees none of the user's logins, cookies
//! or extensions. We speak the DevTools protocol to it over a localhost
//! WebSocket. One browser per chat; the profile folder is deleted when the
//! browser closes (the `browser_close` tool, the pane's Close, an unattended
//! run ending, ten idle minutes, the chat being deleted, the app quitting), and
//! anything a crash left behind is swept at the next start.
//!
//! A click or Enter that would submit a form, sign in or pay is told apart here
//! ([`classify`]) and decided by the approval rules' `submit` category.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use tokio::sync::{mpsc, oneshot, Mutex};
use tokio_tungstenite::tungstenite::Message;

/// A browser left alone this long is closed and its profile deleted.
const IDLE: Duration = Duration::from_secs(10 * 60);
/// How long an agent's step waits for the user to hand the browser back.
const TAKEOVER_WAIT: Duration = Duration::from_secs(15 * 60);
pub const WIDTH: u32 = 1280;
pub const HEIGHT: u32 = 800;

static ROOT: OnceLock<PathBuf> = OnceLock::new();
static APP: OnceLock<tauri::AppHandle> = OnceLock::new();

/// Where throwaway profiles live (`<data>/browser-profiles`), set at startup,
/// which also sweeps what a crash or a kill left there.
pub fn set_root(dir: PathBuf, app: tauri::AppHandle) {
    let _ = APP.set(app);
    let d = dir.clone();
    std::thread::spawn(move || sweep(&d));
    let _ = ROOT.set(dir);
}

fn root() -> PathBuf {
    ROOT.get().cloned().unwrap_or_else(|| std::env::temp_dir().join("multizone-browser-profiles"))
}

fn changed(chat_id: &str) {
    if let Some(app) = APP.get() {
        use tauri::Emitter;
        let _ = app.emit("browser-changed", json!({ "chatId": chat_id }));
    }
}

// ── Finding the browser ──────────────────────────────────────────────────────

/// The user's Chrome or Edge (or Chromium, or Brave), unless app setting
/// `browserPath` names one. Windows and Linux paths are written but untested.
pub fn find_browser(setting: Option<&str>) -> Option<PathBuf> {
    if let Some(p) = setting.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(p)).filter(|p| p.exists());
    }
    candidates().into_iter().find(|p| p.exists())
}

fn candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    #[cfg(target_os = "macos")]
    {
        let apps = [
            "Google Chrome.app/Contents/MacOS/Google Chrome",
            "Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "Chromium.app/Contents/MacOS/Chromium",
            "Brave Browser.app/Contents/MacOS/Brave Browser",
        ];
        let home = std::env::var_os("HOME").map(PathBuf::from);
        for a in apps {
            out.push(Path::new("/Applications").join(a));
            if let Some(h) = &home {
                out.push(h.join("Applications").join(a));
            }
        }
    }
    #[cfg(windows)]
    for base in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Some(b) = std::env::var_os(base).map(PathBuf::from) {
            out.push(b.join(r"Google\Chrome\Application\chrome.exe"));
            out.push(b.join(r"Microsoft\Edge\Application\msedge.exe"));
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    for p in ["google-chrome", "google-chrome-stable", "microsoft-edge", "microsoft-edge-stable", "chromium", "chromium-browser"] {
        out.push(Path::new("/usr/bin").join(p));
    }
    out
}

// ── The DevTools connection ──────────────────────────────────────────────────

type Pending = Arc<std::sync::Mutex<HashMap<u64, oneshot::Sender<Value>>>>;

struct Cdp {
    tx: mpsc::UnboundedSender<Message>,
    pending: Pending,
    next: AtomicU64,
    /// The last alert/confirm/prompt the page raised; accepted so the page goes on.
    dialog: Arc<std::sync::Mutex<Option<String>>>,
}

impl Cdp {
    async fn connect(ws_url: &str) -> Result<Self, String> {
        let (ws, _) = tokio_tungstenite::connect_async(ws_url)
            .await
            .map_err(|e| format!("could not connect to the browser: {e}"))?;
        let (mut sink, mut stream) = ws.split();
        let (tx, mut rx) = mpsc::unbounded_channel::<Message>();
        tokio::spawn(async move {
            while let Some(m) = rx.recv().await {
                if sink.send(m).await.is_err() {
                    break;
                }
            }
        });
        let pending: Pending = Default::default();
        let dialog: Arc<std::sync::Mutex<Option<String>>> = Default::default();
        let (p, d, t) = (pending.clone(), dialog.clone(), tx.clone());
        tokio::spawn(async move {
            while let Some(Ok(msg)) = stream.next().await {
                let Message::Text(text) = msg else { continue };
                let Ok(v) = serde_json::from_str::<Value>(text.as_str()) else { continue };
                if let Some(id) = v.get("id").and_then(Value::as_u64) {
                    if let Some(s) = p.lock().unwrap().remove(&id) {
                        let _ = s.send(v);
                    }
                } else if v["method"] == "Page.javascriptDialogOpening" {
                    let kind = v["params"]["type"].as_str().unwrap_or("dialog");
                    let text = v["params"]["message"].as_str().unwrap_or("");
                    *d.lock().unwrap() = Some(format!("{kind}: {text}"));
                    let msg = json!({ "id": 0, "method": "Page.handleJavaScriptDialog", "params": { "accept": true } });
                    let _ = t.send(Message::text(msg.to_string()));
                }
            }
            // Dropping the senders wakes every waiting call with "closed".
            p.lock().unwrap().clear();
        });
        Ok(Self { tx, pending, next: AtomicU64::new(1), dialog })
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (s, r) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, s);
        let msg = json!({ "id": id, "method": method, "params": params }).to_string();
        self.tx.send(Message::text(msg)).map_err(|_| "the browser has closed".to_string())?;
        let v = tokio::time::timeout(Duration::from_secs(30), r)
            .await
            .map_err(|_| format!("the browser did not answer {method} within 30 s"))?
            .map_err(|_| "the browser has closed".to_string())?;
        if let Some(e) = v.get("error") {
            return Err(format!("{method}: {}", e["message"].as_str().unwrap_or("failed")));
        }
        Ok(v["result"].clone())
    }

    async fn eval(&self, expr: &str) -> Result<Value, String> {
        let r = self
            .call("Runtime.evaluate", json!({ "expression": expr, "returnByValue": true, "awaitPromise": true }))
            .await?;
        if let Some(ex) = r.get("exceptionDetails") {
            let why = ex["exception"]["description"].as_str().or(ex["text"].as_str()).unwrap_or("error");
            return Err(format!("the page script failed: {why}"));
        }
        Ok(r["result"]["value"].clone())
    }
}

// ── Sessions ─────────────────────────────────────────────────────────────────

pub struct Session {
    child: tokio::process::Child,
    pub profile: PathBuf,
    cdp: Cdp,
    pub browser: String,
    last_used: Instant,
}

pub struct Handle {
    pub inner: Mutex<Session>,
    /// The user has the controls; the agent's next step waits for Hand back.
    pub taken_over: AtomicBool,
}

fn sessions() -> &'static Mutex<HashMap<String, Arc<Handle>>> {
    static S: OnceLock<Mutex<HashMap<String, Arc<Handle>>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

pub async fn get(chat_id: &str) -> Option<Arc<Handle>> {
    sessions().lock().await.get(chat_id).cloned()
}

const ARGS: &[&str] = &[
    "--headless=new",
    "--remote-debugging-port=0",
    "--remote-allow-origins=*",
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-sync",
    "--disable-extensions",
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-default-apps",
    "--password-store=basic",
    "--use-mock-keychain",
    "--hide-scrollbars",
    "--mute-audio",
];

/// The chat's browser, started on a fresh profile if it has none.
pub async fn ensure(db: &SqlitePool, chat_id: &str) -> Result<Arc<Handle>, String> {
    if let Some(h) = get(chat_id).await {
        return Ok(h);
    }
    let setting = setting_str(db, "browserPath").await;
    let exe = find_browser(setting.as_deref()).ok_or_else(|| match &setting {
        Some(p) if !p.trim().is_empty() => format!("app setting browserPath points at `{p}`, which does not exist"),
        _ => "No Chrome or Edge was found on this computer. Install one, or set app setting browserPath (Settings → Agents → Agent browser) to a Chromium-based browser".to_string(),
    })?;
    let profile = root().join(format!("run-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&profile).map_err(|e| format!("could not make a browser profile: {e}"))?;
    let mut cmd = tokio::process::Command::new(&exe);
    cmd.args(ARGS)
        .arg(format!("--window-size={WIDTH},{HEIGHT}"))
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg("about:blank")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            remove_profile(&profile);
            return Err(format!("could not start {}: {e}", exe.display()));
        }
    };
    let cdp = match connect(&mut child, &profile).await {
        Ok(c) => c,
        Err(e) => {
            let _ = child.kill().await;
            let p = profile.clone();
            let _ = tokio::task::spawn_blocking(move || remove_profile(&p)).await;
            return Err(e);
        }
    };
    let browser = exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let h = Arc::new(Handle {
        inner: Mutex::new(Session { child, profile, cdp, browser, last_used: Instant::now() }),
        taken_over: AtomicBool::new(false),
    });
    sessions().lock().await.insert(chat_id.to_string(), h.clone());
    start_reaper();
    changed(chat_id);
    Ok(h)
}

async fn connect(child: &mut tokio::process::Child, profile: &Path) -> Result<Cdp, String> {
    let port_file = profile.join("DevToolsActivePort");
    let start = Instant::now();
    let port = loop {
        if let Some(p) = std::fs::read_to_string(&port_file).ok().and_then(|s| s.lines().next()?.trim().parse::<u16>().ok()) {
            break p;
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!("the browser exited at start ({status})"));
        }
        if start.elapsed() > Duration::from_secs(20) {
            return Err("the browser did not open its DevTools port within 20 s".into());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    // No proxy: a system proxy must never see the browser's control socket.
    let http = reqwest::Client::builder().no_proxy().build().map_err(|e| e.to_string())?;
    let mut ws = None;
    for _ in 0..50 {
        if let Ok(list) = http.get(format!("http://127.0.0.1:{port}/json/list")).send().await {
            if let Ok(v) = list.json::<Value>().await {
                ws = v.as_array().into_iter().flatten()
                    .find(|t| t["type"] == "page")
                    .and_then(|t| t["webSocketDebuggerUrl"].as_str().map(String::from));
            }
        }
        if ws.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let cdp = Cdp::connect(&ws.ok_or("the browser opened no page")?).await?;
    cdp.call("Page.enable", json!({})).await?;
    Ok(cdp)
}

/// Close the chat's browser and delete its profile. `Some(deleted)` when there
/// was one.
pub async fn close(chat_id: &str) -> Option<bool> {
    let h = sessions().lock().await.remove(chat_id)?;
    let mut s = h.inner.lock().await;
    let _ = tokio::time::timeout(Duration::from_secs(2), s.cdp.call("Browser.close", json!({}))).await;
    if tokio::time::timeout(Duration::from_secs(3), s.child.wait()).await.is_err() {
        let _ = s.child.kill().await;
    }
    let p = s.profile.clone();
    let gone = tokio::task::spawn_blocking(move || remove_profile(&p)).await.unwrap_or(false);
    changed(chat_id);
    Some(gone)
}

/// Every browser, on quit.
pub async fn close_all() {
    let ids: Vec<String> = sessions().lock().await.keys().cloned().collect();
    for id in ids {
        close(&id).await;
    }
}

fn start_reaper() {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }
    tokio::spawn(async {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            let all: Vec<(String, Arc<Handle>)> = sessions().lock().await.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            for (id, h) in all {
                let idle = match h.inner.try_lock() {
                    Ok(s) => s.last_used.elapsed() > IDLE && !h.taken_over.load(Ordering::Relaxed),
                    Err(_) => false,
                };
                if idle {
                    close(&id).await;
                }
            }
        }
    });
}

// ── Profiles on disk ─────────────────────────────────────────────────────────

/// Only our own throwaway folders: `run-…` directly inside the profiles root.
fn is_ours(dir: &Path, root: &Path) -> bool {
    dir.parent() == Some(root) && dir.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("run-"))
}

/// Delete a throwaway profile, retrying while the browser lets go of its files.
pub fn remove_profile(dir: &Path) -> bool {
    remove_profile_in(dir, &root())
}

fn remove_profile_in(dir: &Path, root: &Path) -> bool {
    if !is_ours(dir, root) {
        tracing::warn!("not deleting {}: not a throwaway browser profile", dir.display());
        return false;
    }
    for _ in 0..20 {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => return true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return true,
            Err(_) => std::thread::sleep(Duration::from_millis(150)),
        }
    }
    !dir.exists()
}

/// At startup no browser of ours is running, so every `run-…` folder is left
/// over: stop the browser still holding it (a crash or a kill skipped the
/// quit handler), then delete it. Returns how many were removed.
pub fn sweep(root: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(root) else { return 0 };
    let mut n = 0;
    for e in entries.flatten() {
        let dir = e.path();
        if !is_ours(&dir, root) || !dir.is_dir() {
            continue;
        }
        stop_orphan(&dir);
        if remove_profile_in(&dir, root) {
            n += 1;
        }
    }
    n
}

/// Chromium writes `SingletonLock` → `<host>-<pid>`; stop that pid if its
/// command line names this very folder (so a reused pid is left alone).
fn stop_orphan(dir: &Path) {
    #[cfg(unix)]
    {
        let Ok(target) = std::fs::read_link(dir.join("SingletonLock")) else { return };
        let Some(pid) = target.to_string_lossy().rsplit('-').next().and_then(|p| p.parse::<u32>().ok()) else { return };
        let cmdline = std::process::Command::new("ps").args(["-p", &pid.to_string(), "-o", "command="]).output();
        if cmdline.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(&*dir.to_string_lossy())) {
            let _ = std::process::Command::new("kill").arg(pid.to_string()).status();
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    #[cfg(not(unix))]
    let _ = dir; // shortcut: Windows leaves an orphaned browser running until reboot; kill by profile when it is tested there.
}

// ── Submit detection ─────────────────────────────────────────────────────────

/// What the page says about the element an action lands on (FACTS_JS).
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Facts {
    pub tag: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub role: String,
    pub label: String,
    pub in_form: bool,
    pub form_method: String,
    pub has_password: bool,
    pub has_card: bool,
    pub submit_control: bool,
    pub url: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    Click,
    Enter,
}

const PAY: &[&str] = &["pay", "pay now", "buy", "buy now", "purchase", "checkout", "check out", "place order", "order now", "complete order", "confirm order", "complete purchase", "subscribe", "donate"];
const SIGN_IN: &[&str] = &["sign in", "signin", "log in", "login", "sign up", "signup", "register", "create account"];
const SUBMIT: &[&str] = &["submit", "send", "post", "publish", "confirm", "delete", "apply", "book", "reserve", "transfer"];

fn says(label: &str, phrases: &[&str]) -> bool {
    let words: String = label.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    let words = format!(" {} ", words.split_whitespace().collect::<Vec<_>>().join(" "));
    phrases.iter().any(|p| words.contains(&format!(" {p} ")))
}

/// Whether an action submits a form, signs in or pays: `Some("pay" | "sign in"
/// | "submit")`, else `None`.
///
/// A form sent by GET only navigates (a search box), so it counts only when it
/// carries a password or card field. A link never counts; a button counts when
/// it sends a form that matters or says what it does ("Pay", "Log in", "Send").
pub fn classify(act: Act, f: &Facts) -> Option<&'static str> {
    let sends = f.in_form && f.form_method != "get";
    let sensitive = f.has_password || f.has_card;
    let fires = match act {
        Act::Click => {
            let button = f.tag == "button" || f.role == "button" || (f.tag == "input" && matches!(f.kind.as_str(), "submit" | "button" | "image"));
            button
                && ((f.submit_control && f.in_form && (sends || sensitive))
                    || says(&f.label, PAY)
                    || says(&f.label, SIGN_IN)
                    || says(&f.label, SUBMIT))
        }
        Act::Enter => {
            f.in_form && f.tag == "input" && !matches!(f.kind.as_str(), "checkbox" | "radio" | "button" | "file") && (sends || sensitive)
        }
    };
    if !fires {
        return None;
    }
    Some(if f.has_card || says(&f.label, PAY) {
        "pay"
    } else if f.has_password || says(&f.label, SIGN_IN) {
        "sign in"
    } else {
        "submit"
    })
}

/// For the approval step: what this browser call would submit, in words, or
/// `None` when it submits nothing (or there is no browser to ask).
pub async fn submit_check(chat_id: &str, tool: &str, arguments: &str) -> Option<String> {
    let args: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
    let act = match tool {
        "browser_click" => Act::Click,
        "browser_key" if args["key"].as_str().is_some_and(|k| k.eq_ignore_ascii_case("enter")) => Act::Enter,
        "browser_type" if args["enter"] == true => Act::Enter,
        _ => return None,
    };
    let h = get(chat_id).await?;
    let s = h.inner.lock().await;
    let target = match tool {
        "browser_key" => "document.activeElement".to_string(),
        // Typing goes to the named field, else the focused one; never to an element labelled with the text.
        "browser_type" if args.get("ref").is_none() && args.get("field").is_none() => "document.activeElement".to_string(),
        "browser_type" => finder(&json!({ "ref": args.get("ref"), "field": args.get("field") })),
        _ => finder(&args),
    };
    let facts: Facts = serde_json::from_value(s.cdp.eval(&script(&format!("return facts({target});"))).await.ok()?).ok()?;
    let kind = classify(act, &facts)?;
    let what = match kind {
        "pay" => "Pays",
        "sign in" => "Signs in",
        _ => "Submits a form",
    };
    let label = facts.label.trim();
    let on = facts.url.split('?').next().unwrap_or("").trim_start_matches("https://").trim_start_matches("http://");
    Some(if label.is_empty() { format!("{what} on {on}") } else { format!("{what}: “{label}” on {on}") })
}

// ── Page scripts ─────────────────────────────────────────────────────────────

const PRELUDE: &str = r#"
const SEL = 'a[href],button,input:not([type=hidden]),select,textarea,summary,[role=button],[role=link],[role=checkbox],[role=tab],[role=menuitem],[contenteditable=""],[contenteditable=true],[onclick]';
const vis = (el) => { const r = el.getBoundingClientRect(); if (r.width < 1 || r.height < 1) return false; const s = getComputedStyle(el); return s.visibility !== 'hidden' && s.display !== 'none'; };
const label = (el) => { const t = el.tagName.toLowerCase(); const l = (el.labels && el.labels[0] && el.labels[0].innerText) || el.getAttribute('aria-label') || (t !== 'select' && t !== 'textarea' && t !== 'input' ? el.innerText : '') || el.getAttribute('placeholder') || el.getAttribute('title') || el.getAttribute('alt') || el.getAttribute('name') || (t === 'input' && /^(submit|button)$/.test(el.type) ? el.value : '') || ''; return String(l).trim().replace(/\s+/g, ' ').slice(0, 80); };
const byText = (text) => { const q = String(text).toLowerCase(); let best = null; for (const el of document.querySelectorAll(SEL)) { if (!vis(el)) continue; const l = label(el).toLowerCase(); if (l === q) return el; if (!best && l.includes(q)) best = el; } return best; };
const byPoint = (x, y) => { const el = document.elementFromPoint(x, y); return el && (el.closest(SEL) || el); };
const byRef = (r) => document.querySelector('[data-mz-ref="' + r + '"]');
const facts = (el) => { if (!el) return null; const t = el.tagName.toLowerCase(); const f = el.form || el.closest('form'); const scope = f || document; const ins = [...scope.querySelectorAll('input')].filter(i => f || vis(i)); return { tag: t, type: (el.getAttribute('type') || '').toLowerCase(), role: el.getAttribute('role') || '', label: label(el), in_form: !!f, form_method: f ? (f.getAttribute('method') || 'get').toLowerCase() : '', has_password: ins.some(i => i.type === 'password'), has_card: ins.some(i => /^cc-/.test(i.autocomplete || '') || /card|cc-?num|cvc|cvv|expir/i.test((i.name || '') + ' ' + (i.id || ''))), submit_control: (t === 'button' && (el.type === 'submit')) || (t === 'input' && (el.type === 'submit' || el.type === 'image')), url: location.href }; };
"#;

fn script(body: &str) -> String {
    format!("(() => {{ {PRELUDE}\n{body} }})()")
}

/// A JS expression for the element the call names: `ref`, else `text`, else `x`/`y`.
fn finder(args: &Value) -> String {
    if let Some(r) = args.get("ref").filter(|v| !v.is_null()) {
        let r = r.as_u64().map(|n| n.to_string()).or_else(|| r.as_str().map(|s| s.trim_start_matches('[').trim_end_matches(']').to_string())).unwrap_or_default();
        return format!("byRef({})", serde_json::to_string(&r).unwrap_or_default());
    }
    // `field` is browser_type's label; `text` there is what it types.
    if let Some(t) = args.get("field").or(args.get("text")).and_then(Value::as_str) {
        return format!("byText({})", serde_json::to_string(t).unwrap_or_default());
    }
    if let (Some(x), Some(y)) = (args["x"].as_f64(), args["y"].as_f64()) {
        return format!("byPoint({x}, {y})");
    }
    "null".into()
}

const LOOK: &str = r#"
document.querySelectorAll('[data-mz-ref]').forEach(e => e.removeAttribute('data-mz-ref'));
const out = []; let n = 0;
for (const el of document.querySelectorAll(SEL)) {
  if (!vis(el)) continue;
  if (++n > 200) break;
  el.setAttribute('data-mz-ref', String(n));
  const t = el.tagName.toLowerCase(), ty = (el.getAttribute('type') || '').toLowerCase(), r = el.getBoundingClientRect();
  let line = '[' + n + '] ' + (t === 'a' ? 'link' : t) + (t === 'input' && ty ? '[' + ty + ']' : '') + ' "' + label(el) + '"';
  if (/^(input|textarea|select)$/.test(t) && !/^(submit|button|image)$/.test(ty)) {
    const v = ty === 'password' ? (el.value ? '(filled)' : '') : (ty === 'checkbox' || ty === 'radio') ? (el.checked ? 'checked' : 'unchecked') : String(el.value || '');
    line += ' value="' + v.slice(0, 60) + '"';
  }
  if (t === 'a') line += ' -> ' + (el.getAttribute('href') || '').slice(0, 80);
  if (el.disabled) line += ' (disabled)';
  if (r.bottom < 0 || r.top > innerHeight) line += ' (off screen)';
  out.push(line);
}
return { url: location.href, title: document.title, elements: out, scrolled: Math.round(scrollY), page_height: document.documentElement.scrollHeight, view_height: innerHeight };
"#;

// ── Actions ──────────────────────────────────────────────────────────────────

#[derive(Debug, Serialize)]
pub struct View {
    pub open: bool,
    pub url: String,
    pub title: String,
    #[serde(rename = "takenOver")]
    pub taken_over: bool,
    pub browser: String,
    pub profile: String,
    /// A JPEG as a data URL.
    pub image: Option<String>,
}

impl Session {
    async fn wait_settled(&self) {
        tokio::time::sleep(Duration::from_millis(350)).await;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            if self.cdp.eval("document.readyState").await.ok().as_ref().and_then(Value::as_str) == Some("complete") {
                return;
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }

    async fn where_(&self) -> (String, String) {
        let v = self.cdp.eval("[location.href, document.title]").await.unwrap_or(Value::Null);
        (v[0].as_str().unwrap_or("").to_string(), v[1].as_str().unwrap_or("").to_string())
    }

    pub async fn screenshot(&self, quality: u8) -> Result<Vec<u8>, String> {
        use base64::Engine;
        let r = self.cdp.call("Page.captureScreenshot", json!({ "format": "jpeg", "quality": quality })).await?;
        base64::engine::general_purpose::STANDARD
            .decode(r["data"].as_str().unwrap_or(""))
            .map_err(|e| e.to_string())
    }

    async fn mouse(&self, kind: &str, x: f64, y: f64, extra: Value) -> Result<(), String> {
        let mut p = json!({ "type": kind, "x": x, "y": y, "button": "left", "clickCount": 1 });
        if let (Some(p), Some(e)) = (p.as_object_mut(), extra.as_object()) {
            p.extend(e.clone());
        }
        self.cdp.call("Input.dispatchMouseEvent", p).await.map(|_| ())
    }

    pub async fn click_at(&self, x: f64, y: f64) -> Result<(), String> {
        self.mouse("mouseMoved", x, y, json!({ "button": "none" })).await?;
        self.mouse("mousePressed", x, y, json!({})).await?;
        self.mouse("mouseReleased", x, y, json!({})).await
    }

    pub async fn key(&self, key: &str) -> Result<(), String> {
        let (k, code, vk, text) = match key.to_ascii_lowercase().as_str() {
            "enter" | "return" => ("Enter", "Enter", 13, "\r"),
            "tab" => ("Tab", "Tab", 9, ""),
            "escape" | "esc" => ("Escape", "Escape", 27, ""),
            "backspace" => ("Backspace", "Backspace", 8, ""),
            "delete" => ("Delete", "Delete", 46, ""),
            "arrowup" | "up" => ("ArrowUp", "ArrowUp", 38, ""),
            "arrowdown" | "down" => ("ArrowDown", "ArrowDown", 40, ""),
            "arrowleft" | "left" => ("ArrowLeft", "ArrowLeft", 37, ""),
            "arrowright" | "right" => ("ArrowRight", "ArrowRight", 39, ""),
            "pagedown" => ("PageDown", "PageDown", 34, ""),
            "pageup" => ("PageUp", "PageUp", 33, ""),
            "home" => ("Home", "Home", 36, ""),
            "end" => ("End", "End", 35, ""),
            "space" | " " => (" ", "Space", 32, " "),
            _ => return Err(format!("unknown key `{key}`: use Enter, Tab, Escape, Backspace, Delete, ArrowUp/Down/Left/Right, PageUp/Down, Home, End or Space (type text with browser_type)")),
        };
        let mut down = json!({ "type": "keyDown", "key": k, "code": code, "windowsVirtualKeyCode": vk, "nativeVirtualKeyCode": vk });
        if !text.is_empty() {
            down["text"] = json!(text);
        }
        self.cdp.call("Input.dispatchKeyEvent", down).await?;
        self.cdp.call("Input.dispatchKeyEvent", json!({ "type": "keyUp", "key": k, "code": code, "windowsVirtualKeyCode": vk, "nativeVirtualKeyCode": vk })).await?;
        Ok(())
    }

    pub async fn insert_text(&self, text: &str) -> Result<(), String> {
        self.cdp.call("Input.insertText", json!({ "text": text })).await.map(|_| ())
    }

    pub async fn scroll_by(&self, dy: f64) -> Result<(), String> {
        self.cdp.eval(&format!("window.scrollBy(0, {dy})")).await.map(|_| ())
    }

    /// The centre of the element `args` names, scrolled into view.
    async fn locate(&self, args: &Value) -> Result<(f64, f64, String), String> {
        let body = format!(
            "const el = {}; if (!el) return null; el.scrollIntoView({{block: 'center', inline: 'center'}}); const r = el.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2, label(el)];",
            finder(args)
        );
        let v = self.cdp.eval(&script(&body)).await?;
        match (v[0].as_f64(), v[1].as_f64()) {
            (Some(x), Some(y)) => Ok((x, y, v[2].as_str().unwrap_or("").to_string())),
            _ => Err("No such element on the page now. Call browser_look for fresh [ref] numbers (they change when the page changes), or name it by its visible text.".into()),
        }
    }
}

/// One agent step. Returns the result JSON (and a screenshot for a look).
pub async fn act(db: &SqlitePool, chat_id: &str, tool: &str, args: &Value, vision: bool) -> Result<(Value, Option<Vec<u8>>), String> {
    if tool == "browser_close" {
        let deleted = close(chat_id).await;
        return Ok((json!({ "closed": deleted.is_some(), "profile_deleted": deleted.unwrap_or(false) }), None));
    }
    let h = if tool == "browser_open" { ensure(db, chat_id).await? } else {
        get(chat_id).await.ok_or("No browser is open in this chat. Start with browser_open and a URL.")?
    };
    let mut took_over = false;
    let waited = Instant::now();
    while h.taken_over.load(Ordering::Relaxed) {
        took_over = true;
        if waited.elapsed() > TAKEOVER_WAIT {
            return Err("The user has taken over the browser and has not handed it back. Tell them what you were about to do and stop here.".into());
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
    let mut s = h.inner.lock().await;
    s.last_used = Instant::now();
    let mut out = json!({});
    let mut image = None;
    match tool {
        "browser_open" => {
            let url = args["url"].as_str().unwrap_or("").trim();
            if url.is_empty() {
                return Err("browser_open needs a `url`".into());
            }
            let url = if url.contains("://") || url.starts_with("about:") || url.starts_with("data:") { url.to_string() } else { format!("https://{url}") };
            let r = s.cdp.call("Page.navigate", json!({ "url": url })).await?;
            if let Some(e) = r["errorText"].as_str() {
                return Err(format!("could not open {url}: {e}"));
            }
            s.wait_settled().await;
        }
        "browser_look" => {
            let v = s.cdp.eval(&script(LOOK)).await?;
            out = v;
            if vision && args["screenshot"] != false {
                image = Some(s.screenshot(70).await?);
            }
        }
        "browser_read" => {
            let max = args["max_chars"].as_u64().unwrap_or(8000).clamp(500, 40_000);
            let text = s.cdp.eval("document.body ? document.body.innerText : ''").await?;
            let text = text.as_str().unwrap_or("");
            let cut: String = text.chars().take(max as usize).collect();
            out = json!({ "text": cut, "truncated": text.chars().count() > max as usize });
        }
        "browser_click" => {
            let (x, y, label) = match (args["x"].as_f64(), args["y"].as_f64(), args.get("ref").or(args.get("text"))) {
                (Some(x), Some(y), None) => (x, y, String::new()),
                _ => s.locate(args).await?,
            };
            s.click_at(x, y).await?;
            s.wait_settled().await;
            out = json!({ "clicked": label });
        }
        "browser_type" => {
            let text = args["text"].as_str().ok_or("browser_type needs `text`")?;
            if args.get("ref").is_some() || args.get("field").is_some() {
                let mut target = args.clone();
                if let Some(f) = args.get("field") {
                    target = json!({ "text": f });
                }
                let (x, y, _) = s.locate(&target).await?;
                s.click_at(x, y).await?;
            }
            if args["clear"] != false {
                s.cdp.eval("(() => { const el = document.activeElement; if (el && 'value' in el) { el.value = ''; el.dispatchEvent(new Event('input', {bubbles: true})); } else if (el && el.isContentEditable) { el.textContent = ''; } })()").await?;
            }
            s.insert_text(text).await?;
            if args["enter"] == true {
                s.key("Enter").await?;
                s.wait_settled().await;
            }
            out = json!({ "typed": if s.cdp.eval("document.activeElement && document.activeElement.type === 'password'").await.ok() == Some(Value::Bool(true)) { "(a password)".to_string() } else { text.chars().take(80).collect() } });
        }
        "browser_key" => {
            let key = args["key"].as_str().ok_or("browser_key needs `key`")?;
            s.key(key).await?;
            s.wait_settled().await;
        }
        "browser_scroll" => {
            if args.get("ref").is_some() || args.get("text").is_some() {
                s.locate(args).await?;
            } else {
                let pages = args["pages"].as_f64().unwrap_or(1.0);
                let sign = if args["direction"].as_str() == Some("up") { -1.0 } else { 1.0 };
                s.scroll_by(sign * pages * HEIGHT as f64 * 0.8).await?;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        "browser_wait" => {
            let secs = args["seconds"].as_f64().unwrap_or(10.0).clamp(0.1, 60.0);
            let start = Instant::now();
            match args["text"].as_str() {
                Some(t) => {
                    let probe = format!("document.body && document.body.innerText.includes({})", serde_json::to_string(t).unwrap_or_default());
                    loop {
                        if s.cdp.eval(&probe).await? == Value::Bool(true) {
                            out = json!({ "found": t });
                            break;
                        }
                        if start.elapsed().as_secs_f64() > secs {
                            out = json!({ "found": Value::Null, "note": format!("`{t}` did not appear within {secs} s") });
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(250)).await;
                    }
                }
                None => tokio::time::sleep(Duration::from_secs_f64(secs)).await,
            }
        }
        "browser_back" => {
            s.cdp.eval("history.back()").await?;
            s.wait_settled().await;
        }
        other => return Err(format!("unknown browser tool `{other}`")),
    }
    // Every step is on record with what the page looked like after it.
    let (url, title) = s.where_().await;
    let shot = s.screenshot(55).await.ok();
    drop(s);
    let obj = out.as_object_mut().expect("object");
    obj.insert("url".into(), json!(url));
    obj.insert("title".into(), json!(title));
    if let Some(bytes) = &shot {
        if let Ok(id) = record_shot(db, chat_id, tool, &url, &title, bytes).await {
            obj.insert("shot".into(), json!(id));
        }
    }
    if let Some(d) = h.inner.lock().await.cdp.dialog.lock().unwrap().take() {
        obj.insert("dialog".into(), json!(format!("The page showed a dialog and it was accepted: {d}")));
    }
    if took_over {
        obj.insert("note".into(), json!("The user took over the browser and has handed it back; the page may have changed. Look again before going on."));
    }
    changed(chat_id);
    Ok((out, image))
}

/// The live view for the pane (a fresh screenshot) and the API.
pub async fn view(chat_id: &str, with_image: bool) -> View {
    let Some(h) = get(chat_id).await else {
        return View { open: false, url: String::new(), title: String::new(), taken_over: false, browser: String::new(), profile: String::new(), image: None };
    };
    let s = h.inner.lock().await;
    let (url, title) = s.where_().await;
    let image = if with_image {
        use base64::Engine;
        s.screenshot(60).await.ok().map(|b| format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(b)))
    } else {
        None
    };
    View { open: true, url, title, taken_over: h.taken_over.load(Ordering::Relaxed), browser: s.browser.clone(), profile: s.profile.display().to_string(), image }
}

/// Take over or hand back.
pub async fn set_taken_over(chat_id: &str, on: bool) -> Result<(), String> {
    let h = get(chat_id).await.ok_or("No browser is open in this chat.")?;
    h.taken_over.store(on, Ordering::Relaxed);
    h.inner.lock().await.last_used = Instant::now();
    changed(chat_id);
    Ok(())
}

/// The user's own input while they have taken over: `click` at x/y (page
/// pixels), `type` text, `key`, or `scroll` by dy.
pub async fn user_input(chat_id: &str, input: &Value) -> Result<(), String> {
    let h = get(chat_id).await.ok_or("No browser is open in this chat.")?;
    if !h.taken_over.load(Ordering::Relaxed) {
        return Err("Take over first: the agent is driving this browser.".into());
    }
    let mut s = h.inner.lock().await;
    s.last_used = Instant::now();
    match input["kind"].as_str().unwrap_or("") {
        "click" => s.click_at(input["x"].as_f64().ok_or("click needs x")?, input["y"].as_f64().ok_or("click needs y")?).await?,
        "type" => s.insert_text(input["text"].as_str().ok_or("type needs text")?).await?,
        "key" => s.key(input["key"].as_str().ok_or("key needs key")?).await?,
        "scroll" => s.scroll_by(input["dy"].as_f64().unwrap_or(400.0)).await?,
        "open" => {
            s.cdp.call("Page.navigate", json!({ "url": input["url"].as_str().ok_or("open needs url")? })).await?;
        }
        "back" => {
            s.cdp.eval("history.back()").await?;
        }
        k => return Err(format!("unknown input kind `{k}`: use click, type, key, scroll, open or back")),
    }
    drop(s);
    changed(chat_id);
    Ok(())
}

// ── Step screenshots ─────────────────────────────────────────────────────────

async fn record_shot(db: &SqlitePool, chat_id: &str, action: &str, url: &str, title: &str, jpeg: &[u8]) -> Result<String, sqlx::Error> {
    let id = crate::commands::new_id();
    sqlx::query("INSERT INTO browser_shots (id, chat_id, action, url, title, image, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)")
        .bind(&id)
        .bind(chat_id)
        .bind(action)
        .bind(url)
        .bind(title)
        .bind(jpeg)
        .bind(crate::commands::now_ts())
        .execute(db)
        .await?;
    Ok(id)
}

#[derive(Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub id: String,
    pub action: String,
    pub url: String,
    pub title: String,
    pub created_at: i64,
}

pub async fn steps(db: &SqlitePool, chat_id: &str) -> Result<Vec<Step>, sqlx::Error> {
    sqlx::query_as("SELECT id, action, url, title, created_at FROM browser_shots WHERE chat_id = ?1 ORDER BY created_at")
        .bind(chat_id)
        .fetch_all(db)
        .await
}

pub async fn shot(db: &SqlitePool, id: &str) -> Option<Vec<u8>> {
    sqlx::query_scalar("SELECT image FROM browser_shots WHERE id = ?1").bind(id).fetch_optional(db).await.ok().flatten()
}

async fn setting_str(db: &SqlitePool, key: &str) -> Option<String> {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'").fetch_optional(db).await.ok().flatten().flatten();
    raw.and_then(|s| serde_json::from_str::<Value>(&s).ok())?.get(key)?.as_str().map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button(label: &str) -> Facts {
        Facts { tag: "button".into(), kind: "submit".into(), label: label.into(), submit_control: true, ..Default::default() }
    }

    #[test]
    fn a_login_form_is_a_sign_in() {
        let f = Facts { in_form: true, form_method: "post".into(), has_password: true, ..button("Continue") };
        assert_eq!(classify(Act::Click, &f), Some("sign in"));
        let field = Facts { tag: "input".into(), kind: "password".into(), in_form: true, form_method: "post".into(), has_password: true, ..Default::default() };
        assert_eq!(classify(Act::Enter, &field), Some("sign in"), "Enter in the password field signs in too");
        // A login page built without a <form>: the words and the password field on the page say it.
        let spa = Facts { tag: "button".into(), label: "Log in".into(), has_password: true, ..Default::default() };
        assert_eq!(classify(Act::Click, &spa), Some("sign in"));
    }

    #[test]
    fn card_fields_or_pay_words_are_a_payment() {
        let f = Facts { in_form: true, form_method: "post".into(), has_card: true, ..button("Continue") };
        assert_eq!(classify(Act::Click, &f), Some("pay"));
        assert_eq!(classify(Act::Click, &Facts { role: "button".into(), tag: "div".into(), label: "Place order".into(), ..Default::default() }), Some("pay"));
        assert_eq!(classify(Act::Click, &button("Buy now")), Some("pay"));
    }

    #[test]
    fn a_posted_form_is_a_submit_and_a_search_is_not() {
        let post = Facts { in_form: true, form_method: "post".into(), ..button("Next") };
        assert_eq!(classify(Act::Click, &post), Some("submit"));
        let search = Facts { in_form: true, form_method: "get".into(), ..button("Search") };
        assert_eq!(classify(Act::Click, &search), None, "a GET form only navigates");
        let q = Facts { tag: "input".into(), kind: "search".into(), in_form: true, form_method: "get".into(), ..Default::default() };
        assert_eq!(classify(Act::Enter, &q), None);
        // But a GET form carrying a password still signs in.
        let odd = Facts { in_form: true, form_method: "get".into(), has_password: true, ..button("Go") };
        assert_eq!(classify(Act::Click, &odd), Some("sign in"));
    }

    #[test]
    fn links_fields_and_plain_buttons_are_not_submits() {
        let link = Facts { tag: "a".into(), label: "Sign in".into(), ..Default::default() };
        assert_eq!(classify(Act::Click, &link), None, "a link to the login page only navigates");
        let next = Facts { tag: "button".into(), kind: "button".into(), label: "Next step".into(), in_form: true, form_method: "post".into(), ..Default::default() };
        assert_eq!(classify(Act::Click, &next), None, "type=button with no telling words runs page script, not the form");
        let field = Facts { tag: "input".into(), kind: "email".into(), in_form: true, form_method: "post".into(), ..Default::default() };
        assert_eq!(classify(Act::Click, &field), None);
        let area = Facts { tag: "textarea".into(), in_form: true, form_method: "post".into(), ..Default::default() };
        assert_eq!(classify(Act::Enter, &area), None, "Enter in a textarea is a new line");
        let outside = Facts { tag: "input".into(), kind: "text".into(), ..Default::default() };
        assert_eq!(classify(Act::Enter, &outside), None);
    }

    #[test]
    fn words_match_whole_words_only() {
        assert!(says("Send message", SUBMIT));
        assert!(says("LOG-IN", SIGN_IN));
        assert!(!says("Sender details", SUBMIT));
        assert!(!says("Display settings", PAY));
        assert!(!says("Bookmarks", SUBMIT));
    }

    #[test]
    fn profiles_are_deleted_and_only_ours() {
        let root = tempfile::tempdir().unwrap();
        let r = root.path();
        let run = r.join("run-abc");
        std::fs::create_dir_all(run.join("Default/Cache")).unwrap();
        std::fs::write(run.join("Default/Cookies"), b"x").unwrap();
        assert!(remove_profile_in(&run, r));
        assert!(!run.exists());
        assert!(remove_profile_in(&run, r), "already gone counts as deleted");

        let other = r.join("keep-me");
        std::fs::create_dir_all(&other).unwrap();
        assert!(!remove_profile_in(&other, r), "a folder not named run-… is never deleted");
        assert!(other.exists());
        let elsewhere = tempfile::tempdir().unwrap();
        let foreign = elsewhere.path().join("run-x");
        std::fs::create_dir_all(&foreign).unwrap();
        assert!(!remove_profile_in(&foreign, r), "nor one outside the profiles folder");
        assert!(foreign.exists());
    }

    #[test]
    fn the_startup_sweep_removes_leftovers_only() {
        let root = tempfile::tempdir().unwrap();
        let r = root.path();
        for n in ["run-1", "run-2"] {
            std::fs::create_dir_all(r.join(n).join("Default")).unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink("host-999999999", r.join("run-1/SingletonLock")).unwrap();
        std::fs::create_dir_all(r.join("notes")).unwrap();
        std::fs::write(r.join("run-file"), b"").unwrap();
        assert_eq!(sweep(r), 2);
        assert!(!r.join("run-1").exists() && !r.join("run-2").exists());
        assert!(r.join("notes").exists(), "other folders stay");
        assert!(r.join("run-file").exists(), "files are not profiles");
        assert_eq!(sweep(&r.join("missing")), 0);
    }
}
