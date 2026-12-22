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
//! It becomes a real window on the computer on request, and back ([`window`]).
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

mod window;
pub use window::{asks_first, can_show, hide, show};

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

/// The steps that do something to the page they were aimed at.
const ACTS: [&str; 5] = ["browser_click", "browser_type", "browser_key", "browser_upload", "browser_back"];

/// Who has the browser. Shared with its DevTools connections, which notice the
/// person's own clicks and keys in the visible window.
#[derive(Default)]
pub struct Hands {
    chat: String,
    /// The user has the controls; the agent's next step waits for Hand back.
    pub taken: AtomicBool,
    /// The user has had the browser since the agent's last step, so it must look again before acting.
    touched: AtomicBool,
    /// Steps let past the submit approval because the user had the browser: they never run ([`Hands::may_act`]).
    unasked: std::sync::Mutex<Vec<String>>,
    /// It is a window on this computer's screen, not headless.
    shown: AtomicBool,
    /// An unattended run waits for the user's yes to show it: not idle.
    held: AtomicBool,
    /// Clicks and keys of our own going in, and when the last one was done (ms since [`T0`]).
    own: AtomicU64,
    own_until: AtomicU64,
}

fn now_ms() -> u64 {
    static T0: OnceLock<Instant> = OnceLock::new();
    T0.get_or_init(Instant::now).elapsed().as_millis() as u64
}

impl Hands {
    fn on(b: &AtomicBool) -> bool {
        b.load(Ordering::SeqCst)
    }

    /// The controls are the user's from now on.
    fn take(&self) {
        self.taken.store(true, Ordering::SeqCst);
        self.touched.store(true, Ordering::SeqCst);
    }

    /// Whether the step about to act would land on a page the user has had since, and so will not
    /// run. Nobody is asked to approve it then: it is noted here, and skipped whatever happens next.
    fn skips(&self, tool: &str) -> bool {
        let skip = Self::on(&self.taken) || Self::on(&self.touched);
        if skip {
            self.unasked.lock().unwrap().push(tool.to_string());
        }
        skip
    }

    /// `false` when this step was aimed (or approved) at the page as it was before the user had it. Asked once a step.
    fn may_act(&self, tool: &str) -> bool {
        let mut u = self.unasked.lock().unwrap();
        let noted = u.iter().position(|t| t == tool).map(|i| u.remove(i)).is_some();
        let touched = self.touched.swap(false, Ordering::SeqCst);
        !(noted || touched && ACTS.contains(&tool))
    }

    /// A click, tap or key reached the page in the visible window. Not ours, then it is the
    /// user's: using the window is taking over. `true` when that is news.
    fn felt(&self) -> bool {
        if !Self::on(&self.shown) || Self::on(&self.taken) || self.own.load(Ordering::SeqCst) > 0 || now_ms() < self.own_until.load(Ordering::SeqCst) {
            return false;
        }
        self.take();
        true
    }
}

type Pending = Arc<std::sync::Mutex<HashMap<u64, oneshot::Sender<Value>>>>;

struct Cdp {
    tx: mpsc::UnboundedSender<Message>,
    pending: Pending,
    next: AtomicU64,
    /// The last alert/confirm/prompt the page raised; accepted so the page goes on.
    dialog: Arc<std::sync::Mutex<Option<String>>>,
    /// Iframes that run in another process (cross-site), as `(sessionId, frameId)`.
    attached: Arc<std::sync::Mutex<Vec<(String, String)>>>,
    hands: Arc<Hands>,
}

impl Drop for Cdp {
    fn drop(&mut self) {
        let _ = self.tx.send(Message::Close(None)); // lets the old tab's socket tasks end
    }
}

impl Cdp {
    /// `downloads` hears of the downloads the page began (see [`Session::dl`]).
    async fn connect(ws_url: &str, downloads: Arc<Downloads>, hands: Arc<Hands>) -> Result<Self, String> {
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
        let attached: Arc<std::sync::Mutex<Vec<(String, String)>>> = Default::default();
        let (p, d, t, at, hd) = (pending.clone(), dialog.clone(), tx.clone(), attached.clone(), hands.clone());
        tokio::spawn(async move {
            while let Some(Ok(msg)) = stream.next().await {
                let Message::Text(text) = msg else { continue };
                let Ok(v) = serde_json::from_str::<Value>(text.as_str()) else { continue };
                if let Some(id) = v.get("id").and_then(Value::as_u64) {
                    if let Some(s) = p.lock().unwrap().remove(&id) {
                        let _ = s.send(v);
                    }
                } else if v["method"] == "Runtime.bindingCalled" && v["params"]["name"] == window::BINDING {
                    if hd.felt() {
                        changed(&hd.chat);
                    }
                } else if v["method"] == "Runtime.executionContextCreated" && v["params"]["context"]["name"] == window::WORLD {
                    // A page of a new process has the listener but not the binding: put it in each world as it is made.
                    let mut msg = json!({ "id": 0, "method": "Runtime.addBinding", "params": { "name": window::BINDING, "executionContextId": v["params"]["context"]["id"] } });
                    if let Some(sid) = v["sessionId"].as_str() {
                        msg["sessionId"] = json!(sid);
                    }
                    let _ = t.send(Message::text(msg.to_string()));
                } else if v["method"] == "Page.javascriptDialogOpening" {
                    // In the window, with the user driving, the dialog is theirs to answer.
                    if Hands::on(&hd.shown) && Hands::on(&hd.taken) {
                        continue;
                    }
                    let kind = v["params"]["type"].as_str().unwrap_or("dialog");
                    let text = v["params"]["message"].as_str().unwrap_or("");
                    *d.lock().unwrap() = Some(format!("{kind}: {text}"));
                    let mut msg = json!({ "id": 0, "method": "Page.handleJavaScriptDialog", "params": { "accept": true } });
                    if let Some(sid) = v["sessionId"].as_str() {
                        msg["sessionId"] = json!(sid);
                    }
                    let _ = t.send(Message::text(msg.to_string()));
                } else if v["method"] == "Target.attachedToTarget" && v["params"]["targetInfo"]["type"] == "iframe" {
                    let (sid, fid) = (v["params"]["sessionId"].as_str().unwrap_or(""), v["params"]["targetInfo"]["targetId"].as_str().unwrap_or(""));
                    at.lock().unwrap().push((sid.to_string(), fid.to_string()));
                    if Hands::on(&hd.shown) {
                        for (method, params) in window::feel() {
                            let _ = t.send(Message::text(json!({ "id": 0, "sessionId": sid, "method": method, "params": params }).to_string()));
                        }
                    }
                } else if v["method"] == "Target.detachedFromTarget" {
                    let sid = v["params"]["sessionId"].as_str().unwrap_or("");
                    at.lock().unwrap().retain(|(s, _)| s != sid);
                } else if v["method"] == "Fetch.requestPaused" {
                    let mut msg = match v["params"]["request"]["url"].as_str().and_then(closed_page) {
                        Some(_) => json!({ "id": 0, "method": "Fetch.failRequest", "params": { "requestId": v["params"]["requestId"], "errorReason": "AccessDenied" } }),
                        None => json!({ "id": 0, "method": "Fetch.continueRequest", "params": { "requestId": v["params"]["requestId"] } }),
                    };
                    if let Some(sid) = v["sessionId"].as_str() {
                        msg["sessionId"] = json!(sid);
                    }
                    let _ = t.send(Message::text(msg.to_string()));
                } else if v["method"] == "Page.downloadWillBegin" {
                    // `closed` before `begun`, so a step that sees the download has begun knows what it is.
                    let no = no_download(&v);
                    downloads.closed.fetch_or(no.is_some(), Ordering::SeqCst);
                    downloads.begun.fetch_add(1, Ordering::SeqCst);
                    if let Some(msg) = no {
                        tracing::warn!("the agent's browser was stopped from saving {}", v["params"]["url"]);
                        let _ = t.send(Message::text(msg.to_string()));
                    }
                }
            }
            // Dropping the senders wakes every waiting call with "closed".
            p.lock().unwrap().clear();
        });
        Ok(Self { tx, pending, next: AtomicU64::new(1), dialog, attached, hands })
    }

    /// `call` for a click or key of our own, so [`Hands::felt`] doesn't take it for the user's.
    async fn input(&self, method: &str, params: Value) -> Result<(), String> {
        self.hands.own.fetch_add(1, Ordering::SeqCst);
        let r = self.call(method, params).await;
        self.hands.own_until.store(now_ms() + 150, Ordering::SeqCst);
        self.hands.own.fetch_sub(1, Ordering::SeqCst);
        r.map(|_| ())
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        self.call_in(None, method, params).await
    }

    /// `call` inside a child session (an iframe in its own process).
    async fn call_in(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (s, r) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, s);
        let mut msg = json!({ "id": id, "method": method, "params": params });
        if let Some(sid) = session {
            msg["sessionId"] = json!(sid);
        }
        let msg = msg.to_string();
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
        self.eval_in(None, None, expr).await
    }

    /// Evaluate in an iframe's session and/or its execution context.
    async fn eval_in(&self, session: Option<&str>, ctx: Option<i64>, expr: &str) -> Result<Value, String> {
        let mut p = json!({ "expression": expr, "returnByValue": true, "awaitPromise": true });
        if let Some(c) = ctx {
            p["contextId"] = json!(c);
        }
        let r = self.call_in(session, "Runtime.evaluate", p).await?;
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
    exe: PathBuf,
    pub profile: PathBuf,
    cdp: Cdp,
    pub browser: String,
    last_used: Instant,
    port: u16,
    /// The tab the agent and the pane are on, and every tab seen so far.
    target_id: String,
    known: Vec<String>,
    /// Where the browser saves downloads until we take them into the chat's files.
    dl_dir: PathBuf,
    /// Downloads the browser has begun (all tabs).
    dl: Arc<Downloads>,
    /// The frame the last click landed in: where typing goes.
    focus: Option<String>,
    /// The tabs, cookies and half-filled forms of the visible window, kept in memory so that
    /// closing it loses nothing ([`window`]).
    snap: window::Snap,
}

pub struct Handle {
    pub inner: Mutex<Session>,
    pub hands: Arc<Hands>,
    /// Why the agent asked for the window, in its words.
    reason: std::sync::Mutex<Option<String>>,
    pub profile: PathBuf,
    /// A zone's kept profile: closing the browser leaves its folder.
    pub persist: bool,
}

fn sessions() -> &'static Mutex<HashMap<String, Arc<Handle>>> {
    static S: OnceLock<Mutex<HashMap<String, Arc<Handle>>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

pub async fn get(chat_id: &str) -> Option<Arc<Handle>> {
    sessions().lock().await.get(chat_id).cloned()
}

/// The browser's switches. Only `profile` differs from run to run, and it is always one of our own folders.
fn args(headed: bool, restore: bool, profile: &Path) -> Vec<String> {
    let mut a: Vec<String> = [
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
    ]
    .map(String::from)
    .into();
    a.extend(
        match headed {
            false => &["--headless=new", "--hide-scrollbars", "--mute-audio"][..],
            // Covered by another window or minimised, the page still draws for the agent's pictures.
            true => &["--disable-backgrounding-occluded-windows", "--disable-renderer-backgrounding", "--disable-features=CalculateNativeWinOcclusion"][..],
        }
        .iter()
        .map(|s| s.to_string()),
    );
    a.push(format!("--window-size={WIDTH},{HEIGHT}"));
    a.push(format!("--user-data-dir={}", profile.display()));
    a.push(if restore { "--restore-last-session" } else { "about:blank" }.into());
    a
}

/// The chat's browser, started on a fresh profile if it has none.
/// `keep_for_zone`: the zone whose kept profile to use (its folder survives closing); `None` is a throwaway.
pub async fn ensure(db: &SqlitePool, chat_id: &str, keep_for_zone: Option<&str>) -> Result<Arc<Handle>, String> {
    if let Some(h) = get(chat_id).await {
        return Ok(h);
    }
    let setting = setting_str(db, "browserPath").await;
    let exe = find_browser(setting.as_deref()).ok_or_else(|| match &setting {
        Some(p) if !p.trim().is_empty() => format!("app setting browserPath points at `{p}`, which does not exist"),
        _ => "No Chrome or Edge was found on this computer. Install one, or set app setting browserPath (Settings → Agents → Agent browser) to a Chromium-based browser".to_string(),
    })?;
    let persist = keep_for_zone.is_some();
    let profile = match keep_for_zone {
        Some(z) => named_dir(&root(), z),
        None => root().join(format!("run-{}", uuid::Uuid::new_v4().simple())),
    };
    if persist && sessions().lock().await.values().any(|h| h.profile == profile) {
        return Err("This zone's kept browser profile is open in another chat; close that browser first.".into());
    }
    std::fs::create_dir_all(&profile).map_err(|e| format!("could not make a browser profile: {e}"))?;
    let dl_dir = profile.join("mz-downloads");
    let _ = std::fs::create_dir_all(&dl_dir);
    let dl: Arc<Downloads> = Default::default();
    let hands = Arc::new(Hands { chat: chat_id.to_string(), ..Default::default() });
    let (child, cdp, port, target_id) = match launch(&exe, &profile, false, &dl_dir, &dl, &hands).await {
        Ok(c) => c,
        Err(e) => {
            if !persist {
                let p = profile.clone();
                let _ = tokio::task::spawn_blocking(move || remove_profile(&p)).await;
            }
            return Err(e);
        }
    };
    let browser = exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let h = Arc::new(Handle {
        inner: Mutex::new(Session { child, exe, profile: profile.clone(), cdp, browser, last_used: Instant::now(), port, known: vec![target_id.clone()], target_id, dl_dir, dl, focus: None, snap: Default::default() }),
        hands,
        reason: Default::default(),
        profile,
        persist,
    });
    sessions().lock().await.insert(chat_id.to_string(), h.clone());
    start_reaper();
    changed(chat_id);
    Ok(h)
}

/// Start the browser on `profile` (as a window when `hands.shown` says so) and connect to its first tab.
async fn launch(exe: &Path, profile: &Path, restore: bool, dl_dir: &Path, dl: &Arc<Downloads>, hands: &Arc<Hands>) -> Result<(tokio::process::Child, Cdp, u16, String), String> {
    // The profile may hold the last run's port file; the new browser rewrites it.
    let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
    let mut child = tokio::process::Command::new(exe)
        .args(args(Hands::on(&hands.shown), restore, profile))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", exe.display()))?;
    // A crash of ours must not leave it behind, least of all a window on the screen.
    crate::util::children::track(child.id());
    match connect(&mut child, exe, profile, dl_dir, dl, hands).await {
        Ok((cdp, port, id)) => Ok((child, cdp, port, id)),
        Err(e) => {
            let _ = child.kill().await;
            Err(e)
        }
    }
}

async fn connect(child: &mut tokio::process::Child, exe: &Path, profile: &Path, dl_dir: &Path, dl: &Arc<Downloads>, hands: &Arc<Hands>) -> Result<(Cdp, u16, String), String> {
    let port_file = profile.join("DevToolsActivePort");
    let failed = |what: String| {
        let name = exe.file_name().unwrap_or(exe.as_os_str()).to_string_lossy();
        format!("{name} {what}. Pick another browser in Settings → Agents → Runs → Agent browser (setting browserPath)")
    };
    let start = Instant::now();
    let port = loop {
        if let Some(p) = std::fs::read_to_string(&port_file).ok().and_then(|s| s.lines().next()?.trim().parse::<u16>().ok()) {
            break p;
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(failed(format!("closed as soon as it was started ({status})")));
        }
        if start.elapsed() > Duration::from_secs(20) {
            return Err(failed("started but did not answer within 20 s".into()));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let (cdp, id) = attach(port, None, dl_dir, dl, hands).await?;
    Ok((cdp, port, id))
}

/// A DevTools connection to one tab (the first, or `want`).
async fn attach(port: u16, want: Option<&str>, dl_dir: &Path, dl: &Arc<Downloads>, hands: &Arc<Hands>) -> Result<(Cdp, String), String> {
    let mut found = None;
    for _ in 0..50 {
        found = page_targets(port).await.into_iter().find(|t| want.is_none_or(|w| t.id == w));
        if found.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let t = found.ok_or("the browser opened no page")?;
    let cdp = Cdp::connect(&t.ws, dl.clone(), hands.clone()).await?;
    cdp.call("Page.enable", json!({})).await?;
    // Only `file:` loads are held for [`closed_page`]; web pages run untouched.
    cdp.call("Fetch.enable", json!({ "patterns": [{ "urlPattern": "file://*" }] })).await?;
    if Hands::on(&hands.shown) {
        for (method, params) in window::feel() {
            let _ = cdp.call(method, params).await;
        }
    }
    // Cross-site iframes get their own session so the agent can look inside them.
    let _ = cdp.call("Target.setAutoAttach", json!({ "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true })).await;
    // Downloads land in a folder of ours, to be taken into the chat's files.
    let _ = cdp.call("Page.setDownloadBehavior", json!({ "behavior": "allow", "downloadPath": dl_dir.display().to_string() })).await;
    Ok((cdp, t.id))
}

struct Tab {
    id: String,
    url: String,
    title: String,
    ws: String,
}

async fn page_targets(port: u16) -> Vec<Tab> {
    targets(port).await.unwrap_or_default()
}

/// The open tabs; `None` when the browser did not answer, which is not the same as having none.
async fn targets(port: u16) -> Option<Vec<Tab>> {
    let v = devtools(port, "list").await?;
    let tabs = v
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["type"] == "page")
        .filter_map(|t| {
            Some(Tab {
                id: t["id"].as_str()?.to_string(),
                url: t["url"].as_str().unwrap_or("").to_string(),
                title: t["title"].as_str().unwrap_or("").to_string(),
                ws: t["webSocketDebuggerUrl"].as_str()?.to_string(),
            })
        })
        .collect();
    Some(tabs)
}

/// `GET /json/<what>` of the browser's DevTools port.
async fn devtools(port: u16, what: &str) -> Option<Value> {
    // No proxy: a system proxy must never see the browser's control socket.
    let http = reqwest::Client::builder().no_proxy().build().ok()?;
    http.get(format!("http://127.0.0.1:{port}/json/{what}")).send().await.ok()?.json().await.ok()
}

/// Close the chat's browser and delete its profile. `Some(deleted)` when there
/// was one.
pub async fn close(chat_id: &str) -> Option<bool> {
    let h = sessions().lock().await.remove(chat_id)?;
    let mut s = h.inner.lock().await;
    s.quit().await;
    let _ = std::fs::remove_dir_all(s.profile.join("mz-uploads"));
    let p = s.profile.clone();
    // A zone's kept profile stays; a throwaway goes.
    let gone = !h.persist && tokio::task::spawn_blocking(move || remove_profile(&p)).await.unwrap_or(false);
    changed(chat_id);
    Some(gone)
}

/// An unattended run is over: its browser goes, unless the user is in the middle of using it.
pub async fn run_ended(chat_id: &str) {
    if get(chat_id).await.is_some_and(|h| !Hands::on(&h.hands.taken)) {
        close(chat_id).await;
    }
}

/// Keep the browser from closing as idle while an approval waits.
pub async fn hold(chat_id: &str, on: bool) {
    if let Some(h) = get(chat_id).await {
        h.hands.held.store(on, Ordering::SeqCst);
    }
}

/// Whether the user has this chat's browser now: an agent may not look at it then, by any route.
pub async fn is_taken(chat_id: &str) -> bool {
    get(chat_id).await.is_some_and(|h| Hands::on(&h.hands.taken))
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
                let in_use = [&h.hands.taken, &h.hands.shown, &h.hands.held].into_iter().any(Hands::on);
                let idle = !in_use && h.inner.try_lock().is_ok_and(|s| s.last_used.elapsed() > IDLE);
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

/// A zone's kept profile: `zone-<id>` directly inside the profiles root (never the user's own).
fn is_named(dir: &Path, root: &Path) -> bool {
    dir.parent() == Some(root) && dir.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("zone-"))
}

fn named_dir(root: &Path, zone_id: &str) -> PathBuf {
    let safe: String = zone_id.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).collect();
    root.join(format!("zone-{safe}"))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptProfile {
    pub zone_id: String,
    pub path: String,
    pub bytes: u64,
    pub in_use: bool,
}

fn dir_bytes(dir: &Path) -> u64 {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| match e.metadata() {
        Ok(m) if m.is_dir() => dir_bytes(&e.path()),
        Ok(m) => m.len(),
        Err(_) => 0,
    }).sum()
}

/// The zones' kept profiles on disk (Settings lists them, with a wipe button).
pub async fn kept_profiles() -> Vec<KeptProfile> {
    let root = root();
    let open: Vec<PathBuf> = sessions().lock().await.values().map(|h| h.profile.clone()).collect();
    let mut out: Vec<KeptProfile> = std::fs::read_dir(&root).into_iter().flatten().flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && is_named(p, &root))
        .map(|p| KeptProfile {
            zone_id: p.file_name().unwrap().to_string_lossy().trim_start_matches("zone-").to_string(),
            bytes: dir_bytes(&p),
            in_use: open.contains(&p),
            path: p.display().to_string(),
        })
        .collect();
    out.sort_by(|a, b| a.zone_id.cmp(&b.zone_id));
    out
}

/// Close the zone's browser if it is open, then delete its kept profile. `true` when nothing is left.
pub async fn wipe_kept(zone_id: &str) -> bool {
    let dir = named_dir(&root(), zone_id);
    let using: Vec<String> = sessions().lock().await.iter().filter(|(_, h)| h.profile == dir).map(|(c, _)| c.clone()).collect();
    for c in using {
        close(&c).await;
    }
    let root = root();
    tokio::task::spawn_blocking(move || is_named(&dir, &root) && rm_retry(&dir)).await.unwrap_or(false)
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
    rm_retry(dir)
}

fn rm_retry(dir: &Path) -> bool {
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
        if dir.is_dir() && is_named(&dir, root) {
            stop_orphan(&dir); // a kept profile stays, but not with a browser still on it
            continue;
        }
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
    let _ = dir; // Windows ends it with the app: `util::children::track` puts it in a job that closes with us.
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
    if tool == "browser_upload" {
        let names: Vec<&str> = args["files"].as_array()?.iter().filter_map(Value::as_str).collect();
        let h = get(chat_id).await.filter(|h| !h.hands.skips(tool))?;
        let url = h.inner.lock().await.where_().await.0;
        let on = url.split('?').next().unwrap_or("").trim_start_matches("https://").trim_start_matches("http://").to_string();
        return Some(format!("Uploads {} on {on}", names.join(", ")));
    }
    let act = match tool {
        "browser_click" => Act::Click,
        "browser_key" if args["key"].as_str().is_some_and(|k| k.eq_ignore_ascii_case("enter")) => Act::Enter,
        "browser_type" if args["enter"] == true => Act::Enter,
        _ => return None,
    };
    let h = get(chat_id).await.filter(|h| !h.hands.skips(tool))?;
    let s = h.inner.lock().await;
    let frames = s.frames().await;
    let active = matches!(tool, "browser_key") || (tool == "browser_type" && args.get("ref").is_none() && args.get("field").is_none());
    let v = if active {
        // Keys and typing go to the focused element of the frame last clicked in.
        let ff = s.focus_frame().await;
        s.eval_frame(&ff, &script("return facts(document.activeElement);")).await.ok()?
    } else {
        let target = if tool == "browser_type" { finder(&json!({ "ref": args.get("ref"), "field": args.get("field") })) } else { finder(&args) };
        // A click at x/y lands in the top page.
        let scope = if target.starts_with("byPoint") { &frames[..frames.len().min(1)] } else { &frames[..] };
        s.find(scope, &format!("return facts({target});")).await?.0
    };
    let facts: Facts = serde_json::from_value(v).ok()?;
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
const vis = (el) => { if (el.tagName === 'INPUT' && el.type === 'file') return true; const r = el.getBoundingClientRect(); if (r.width < 1 || r.height < 1) return false; const s = getComputedStyle(el); return s.visibility !== 'hidden' && s.display !== 'none'; };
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
const out = []; let n = __START__;
for (const el of document.querySelectorAll(SEL)) {
  if (!vis(el)) continue;
  if (++n > 200) break;
  el.setAttribute('data-mz-ref', String(n));
  const t = el.tagName.toLowerCase(), ty = (el.getAttribute('type') || '').toLowerCase(), r = el.getBoundingClientRect();
  let line = '[' + n + '] ' + (t === 'a' ? 'link' : t) + (t === 'input' && ty ? '[' + ty + ']' : '') + ' "' + label(el) + '"';
  if (/^(input|textarea|select)$/.test(t) && !/^(submit|button|image)$/.test(ty)) {
    const v = ty === 'password' || /password|one-time-code/.test(el.autocomplete || '') ? (el.value ? '(filled)' : '') : (ty === 'checkbox' || ty === 'radio') ? (el.checked ? 'checked' : 'unchecked') : String(el.value || '');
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

/// One frame of the page (see [`Session::frames`]).
#[derive(Clone)]
struct Frame {
    id: String,
    sess: Option<String>,
    ctx: Option<i64>,
    /// Where its top-left corner is in the top page's viewport.
    off: (f64, f64),
    url: String,
}

#[derive(Debug, Serialize)]
pub struct View {
    pub open: bool,
    pub url: String,
    pub title: String,
    #[serde(rename = "takenOver")]
    pub taken_over: bool,
    pub browser: String,
    pub profile: String,
    /// Tabs open (the pane follows the current one).
    pub tabs: usize,
    /// It is in a window of its own on the computer running MultiZone.
    pub shown: bool,
    /// Why the agent opened that window.
    pub reason: Option<String>,
    /// This computer can open one (a phone on its own can't).
    #[serde(rename = "canShow")]
    pub can_show: bool,
    /// A JPEG as a data URL.
    pub image: Option<String>,
}

impl Session {
    /// The page's frames (the top one first) with where each sits on the screen
    /// and how to run script in it: same-process frames through an isolated
    /// world that may touch their document even across origins, cross-site
    /// frames through their own session. Frames that are hidden or have no box are left out.
    async fn frames(&self) -> Vec<Frame> {
        let Ok(t) = self.cdp.call("Page.getFrameTree", json!({})).await else { return vec![] };
        let attached = self.cdp.attached.lock().unwrap().clone();
        let mut out = vec![Frame { id: t["frameTree"]["frame"]["id"].as_str().unwrap_or("").into(), sess: None, ctx: None, off: (0.0, 0.0), url: t["frameTree"]["frame"]["url"].as_str().unwrap_or("").into() }];
        let mut todo: Vec<(&Value, usize)> = vec![(&t["frameTree"], 0)];
        while let Some((node, pi)) = todo.pop() {
            let parent = out[pi].clone();
            for child in node["childFrames"].as_array().into_iter().flatten().take(20) {
                let id = child["frame"]["id"].as_str().unwrap_or("");
                let psess = parent.sess.as_deref();
                let Ok(owner) = self.cdp.call_in(psess, "DOM.getFrameOwner", json!({ "frameId": id })).await else { continue };
                let Ok(bm) = self.cdp.call_in(psess, "DOM.getBoxModel", json!({ "backendNodeId": owner["backendNodeId"] })).await else { continue };
                let c = &bm["model"]["content"];
                let off = (parent.off.0 + c[0].as_f64().unwrap_or(0.0), parent.off.1 + c[1].as_f64().unwrap_or(0.0));
                let own = attached.iter().find(|(_, f)| f == id).map(|(sid, _)| sid.clone());
                let (sess, ctx) = match own {
                    Some(sid) => (Some(sid), None),
                    None => {
                        let Ok(w) = self.cdp.call_in(psess, "Page.createIsolatedWorld", json!({ "frameId": id, "worldName": "mz", "grantUniveralAccess": true })).await else { continue };
                        (parent.sess.clone(), w["executionContextId"].as_i64())
                    }
                };
                out.push(Frame { id: id.into(), sess, ctx, off, url: child["frame"]["url"].as_str().unwrap_or("").into() });
                todo.push((child, out.len() - 1));
            }
        }
        // A cross-site frame is not in the page's own frame tree; its target id is its frame id.
        let local: Vec<String> = out.iter().map(|o| o.id.clone()).collect();
        for (sid, fid) in attached.iter().filter(|(_, f)| !local.contains(f)) {
            for pi in 0..local.len() {
                let parent = out[pi].clone();
                let psess = parent.sess.as_deref();
                let Ok(owner) = self.cdp.call_in(psess, "DOM.getFrameOwner", json!({ "frameId": fid })).await else { continue };
                let Ok(bm) = self.cdp.call_in(psess, "DOM.getBoxModel", json!({ "backendNodeId": owner["backendNodeId"] })).await else { continue };
                let c = &bm["model"]["content"];
                let off = (parent.off.0 + c[0].as_f64().unwrap_or(0.0), parent.off.1 + c[1].as_f64().unwrap_or(0.0));
                let url = self.cdp.eval_in(Some(sid), None, "location.href").await.ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
                out.push(Frame { id: fid.clone(), sess: Some(sid.clone()), ctx: None, off, url });
                break;
            }
        }
        out
    }

    async fn eval_frame(&self, f: &Frame, expr: &str) -> Result<Value, String> {
        self.cdp.eval_in(f.sess.as_deref(), f.ctx, expr).await
    }

    /// Run `body` (with the page helpers) in each frame in turn; the first that answers non-null wins.
    async fn find(&self, frames: &[Frame], body: &str) -> Option<(Value, Frame)> {
        let js = script(body);
        for f in frames {
            if let Ok(v) = self.eval_frame(f, &js).await {
                if !v.is_null() {
                    return Some((v, f.clone()));
                }
            }
        }
        None
    }

    /// The frame typing goes to: the one last clicked in, else the top.
    async fn focus_frame(&self) -> Frame {
        let frames = self.frames().await;
        let top = frames.first().cloned().unwrap_or(Frame { id: String::new(), sess: None, ctx: None, off: (0.0, 0.0), url: String::new() });
        frames.into_iter().find(|f| Some(&f.id) == self.focus.as_ref()).unwrap_or(top)
    }

    /// Open tabs in the order they were first seen (so a number keeps meaning the same tab).
    async fn tabs(&self) -> Vec<Tab> {
        let mut t = page_targets(self.port).await;
        t.sort_by_key(|t| self.known.iter().position(|k| *k == t.id).unwrap_or(usize::MAX));
        t
    }

    /// Move to another tab: the agent and the pane follow it.
    async fn switch_to(&mut self, id: &str) -> Result<(), String> {
        let (cdp, id) = attach(self.port, Some(id), &self.dl_dir, &self.dl, &self.cdp.hands).await?;
        self.cdp = cdp;
        self.target_id = id;
        self.focus = None;
        let _ = self.cdp.call("Page.bringToFront", json!({})).await;
        self.wait_settled().await;
        Ok(())
    }

    /// A page opened a tab (or closed the one we were on): follow it. `Some(url)` of the new tab.
    async fn follow_tabs(&mut self) -> Option<String> {
        let tabs = self.tabs().await;
        if tabs.is_empty() {
            return None;
        }
        self.known.retain(|k| tabs.iter().any(|t| t.id == *k));
        let new: Vec<String> = tabs.iter().filter(|t| !self.known.contains(&t.id)).map(|t| t.id.clone()).collect();
        self.known.extend(new.clone());
        let to = match new.last() {
            Some(t) => t.clone(),
            None if tabs.iter().all(|t| t.id != self.target_id) => tabs.last()?.id.clone(),
            None => return None,
        };
        self.switch_to(&to).await.ok()?;
        Some(self.where_().await.0)
    }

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
        let mut p = json!({ "format": "jpeg", "quality": quality });
        // A window on a scaled screen (150%) is drawn larger than the page's own pixels, which
        // are what a click at x/y on the picture means.
        if Hands::on(&self.cdp.hands.shown) {
            let dpr = self.cdp.eval("devicePixelRatio").await.ok().and_then(|v| v.as_f64()).unwrap_or(1.0);
            let m = self.cdp.call("Page.getLayoutMetrics", json!({})).await?;
            let v = &m["cssVisualViewport"];
            if (dpr - 1.0).abs() > 0.01 && v.is_object() {
                p["clip"] = json!({ "x": v["pageX"], "y": v["pageY"], "width": v["clientWidth"], "height": v["clientHeight"], "scale": 1.0 / dpr });
            }
        }
        let r = self.cdp.call("Page.captureScreenshot", p).await?;
        base64::engine::general_purpose::STANDARD
            .decode(r["data"].as_str().unwrap_or(""))
            .map_err(|e| e.to_string())
    }

    async fn mouse(&self, kind: &str, x: f64, y: f64, extra: Value) -> Result<(), String> {
        let mut p = json!({ "type": kind, "x": x, "y": y, "button": "left", "clickCount": 1 });
        if let (Some(p), Some(e)) = (p.as_object_mut(), extra.as_object()) {
            p.extend(e.clone());
        }
        self.cdp.input("Input.dispatchMouseEvent", p).await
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
        self.cdp.input("Input.dispatchKeyEvent", down).await?;
        self.cdp.input("Input.dispatchKeyEvent", json!({ "type": "keyUp", "key": k, "code": code, "windowsVirtualKeyCode": vk, "nativeVirtualKeyCode": vk })).await?;
        Ok(())
    }

    pub async fn insert_text(&self, text: &str) -> Result<(), String> {
        self.cdp.call("Input.insertText", json!({ "text": text })).await.map(|_| ())
    }

    pub async fn scroll_by(&self, dy: f64) -> Result<(), String> {
        self.cdp.eval(&format!("window.scrollBy(0, {dy})")).await.map(|_| ())
    }

    /// The centre of the element `args` names (in the top page's pixels, whichever frame it is in), scrolled into view.
    async fn locate(&mut self, args: &Value) -> Result<(f64, f64, String), String> {
        let body = format!(
            "const el = {}; if (!el) return null; el.scrollIntoView({{block: 'center', inline: 'center'}}); const r = el.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2, label(el)];",
            finder(args)
        );
        let frames = self.frames().await;
        let Some((v, f)) = self.find(&frames, &body).await else {
            return Err("No such element on the page now. Call browser_look for fresh [ref] numbers (they change when the page changes), or name it by its visible text.".into());
        };
        // Scrolling can have moved a frame inside its parent: measure again.
        let off = self.frames().await.into_iter().find(|g| g.id == f.id).map_or(f.off, |g| g.off);
        self.focus = Some(f.id);
        match (v[0].as_f64(), v[1].as_f64()) {
            (Some(x), Some(y)) => Ok((x + off.0, y + off.1, v[2].as_str().unwrap_or("").to_string())),
            _ => Err("The element has no position on the page.".into()),
        }
    }
}

/// One agent step. Returns the result JSON (and a screenshot for a look).
/// What a step needs to know about the chat it runs for.
pub struct Env<'a> {
    pub vision: bool,
    pub project_dir: Option<&'a str>,
    /// The zone whose kept profile to use, when the zone keeps one.
    pub keep_zone: Option<&'a str>,
}

pub async fn act(db: &SqlitePool, chat_id: &str, tool: &str, args: &Value, env: &Env<'_>) -> Result<(Value, Option<Vec<u8>>), String> {
    let none = || "No browser is open in this chat, so there is nothing on the user's screen either. Start with browser_open and a URL.".to_string();
    let h = match get(chat_id).await {
        Some(h) => h,
        None if tool == "browser_open" => ensure(db, chat_id, env.keep_zone).await?,
        None if tool == "browser_close" => return Ok((json!({ "closed": false, "profile_deleted": false }), None)),
        None => return Err(none()),
    };
    if tool == "browser_show" {
        return show(chat_id, args["reason"].as_str()).await.map(|v| (v, None));
    }
    let waited = Instant::now();
    let mut s = loop {
        while Hands::on(&h.hands.taken) {
            if waited.elapsed() > TAKEOVER_WAIT {
                return Err("The user has taken over the browser and has not handed it back. Tell them what you were about to do and stop here.".into());
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        let s = h.inner.lock().await;
        // Taken while this step waited for the lock (the window opening, say): wait on.
        if !Hands::on(&h.hands.taken) {
            break s;
        }
    };
    if Hands::on(&h.hands.shown) && s.gone().await {
        window::closed_by_hand(&h, &mut s).await?;
    }
    match tool {
        "browser_close" => {
            drop(s);
            let deleted = close(chat_id).await;
            return Ok((json!({ "closed": deleted.is_some(), "profile_deleted": deleted.unwrap_or(false) }), None));
        }
        "browser_hide" => {
            drop(s);
            return hide(chat_id).await.map(|v| (v, None));
        }
        _ => {}
    }
    let touched = Hands::on(&h.hands.touched);
    if !h.hands.may_act(tool) {
        let (url, title) = s.where_().await;
        return Ok((json!({ "skipped": true, "url": url, "title": title, "note": "The user had the browser and has handed it back, so this step was NOT done: the page may have changed. Call browser_look, then decide the next step." }), None));
    }
    s.last_used = Instant::now();
    let mut out = json!({});
    let mut image = None;
    let begun0 = s.dl.begun.load(Ordering::SeqCst);
    match tool {
        "browser_open" => {
            let url = args["url"].as_str().unwrap_or("").trim();
            if url.is_empty() {
                return Err("browser_open needs a `url`".into());
            }
            let url = if url.contains("://") || url.starts_with("about:") || url.starts_with("data:") { url.to_string() } else { format!("https://{url}") };
            if let Some(why) = closed_page(&url) {
                return Err(why);
            }
            // A `javascript:` address would run script in the page that is open.
            if !reqwest::Url::parse(&url).is_ok_and(|u| matches!(u.scheme(), "http" | "https" | "file" | "data" | "about")) {
                return Err(format!("browser_open opens web pages (http, https), files, data: and about: addresses, not {url}"));
            }
            let r = s.cdp.call("Page.navigate", json!({ "url": url })).await?;
            if let Some(e) = r["errorText"].as_str() {
                return Err(format!("could not open {url}: {e}"));
            }
            s.wait_settled().await;
        }
        "browser_look" => {
            let frames = s.frames().await;
            let top = s.eval_frame(frames.first().ok_or("the page has no frame")?, &script(&LOOK.replace("__START__", "0"))).await?;
            out = top;
            // Frames inside the page follow, numbered on from the top page's.
            for f in frames.iter().skip(1) {
                let n = out["elements"].as_array().map_or(0, Vec::len);
                if let Ok(v) = s.eval_frame(f, &script(&LOOK.replace("__START__", &n.to_string()))).await {
                    let els = out["elements"].as_array_mut().expect("elements");
                    els.push(json!(format!("--- inside a frame: {} ---", f.url.chars().take(80).collect::<String>())));
                    els.extend(v["elements"].as_array().cloned().unwrap_or_default());
                }
            }
            if env.vision && args["screenshot"] != false {
                image = Some(s.screenshot(70).await?);
            }
        }
        "browser_read" => {
            let max = args["max_chars"].as_u64().unwrap_or(8000).clamp(500, 40_000);
            let mut text = String::new();
            for (i, f) in s.frames().await.iter().enumerate() {
                if let Ok(Value::String(t)) = s.eval_frame(f, "document.body ? document.body.innerText : ''").await {
                    if i > 0 {
                        text.push_str(&format!("\n--- inside a frame: {} ---\n", f.url));
                    }
                    text.push_str(&t);
                }
            }
            let text = text.as_str();
            let cut: String = text.chars().take(max as usize).collect();
            out = json!({ "text": cut, "truncated": text.chars().count() > max as usize });
        }
        "browser_click" => {
            let (x, y, label) = match (args["x"].as_f64(), args["y"].as_f64(), args.get("ref").or(args.get("text"))) {
                (Some(x), Some(y), None) => {
                    s.focus = None;
                    (x, y, String::new())
                }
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
            let ff = s.focus_frame().await;
            if args["clear"] != false {
                s.eval_frame(&ff, "(() => { const el = document.activeElement; if (el && 'value' in el) { el.value = ''; el.dispatchEvent(new Event('input', {bubbles: true})); } else if (el && el.isContentEditable) { el.textContent = ''; } })()").await?;
            }
            s.insert_text(text).await?;
            if args["enter"] == true {
                s.key("Enter").await?;
                s.wait_settled().await;
            }
            out = json!({ "typed": if s.eval_frame(&ff, "document.activeElement && document.activeElement.type === 'password'").await.ok() == Some(Value::Bool(true)) { "(a password)".to_string() } else { text.chars().take(80).collect() } });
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
                        if Hands::on(&h.hands.taken) {
                            break;
                        }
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
        "browser_tabs" => {
            if let Some(n) = args["switch"].as_u64() {
                let tabs = s.tabs().await;
                let id = tabs.get((n as usize).wrapping_sub(1)).ok_or_else(|| format!("There is no tab {n}; browser_tabs lists them."))?.id.clone();
                s.switch_to(&id).await?;
            }
            let tabs = s.tabs().await;
            let list: Vec<Value> = tabs.iter().enumerate().map(|(i, t)| json!({ "n": i + 1, "title": t.title, "url": t.url, "current": t.id == s.target_id })).collect();
            out = json!({ "tabs": list });
        }
        "browser_upload" => {
            let names: Vec<String> = args["files"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
            if names.is_empty() || names.len() > 10 {
                return Err("browser_upload needs `files`: one to ten names".into());
            }
            let rows: Vec<(String, String)> = sqlx::query_as("SELECT file_name, storage_path FROM attachments WHERE chat_id = ?1 ORDER BY created_at")
                .bind(chat_id)
                .fetch_all(db)
                .await
                .map_err(|e| e.to_string())?;
            let paths = names.iter().map(|n| upload_path(n, &rows, env.project_dir.map(Path::new))).collect::<Result<Vec<_>, _>>()?;
            let frames = s.frames().await;
            let pick = format!("const el = {}; return el && el.tagName === 'INPUT' && el.type === 'file' ? el : null;", finder(args));
            let (_, f) = s.find(&frames, &format!("const el = {}; return el && el.tagName === 'INPUT' && el.type === 'file' ? true : null;", finder(args))).await
                .ok_or("That is not a file field. Use browser_look and pass the ref of an input[file].")?;
            let mut p = json!({ "expression": script(&format!("{pick}")), "returnByValue": false });
            if let Some(c) = f.ctx {
                p["contextId"] = json!(c);
            }
            let obj = s.cdp.call_in(f.sess.as_deref(), "Runtime.evaluate", p).await?;
            let oid = obj["result"]["objectId"].as_str().ok_or("could not reach the file field")?.to_string();
            // An attachment is stored under its id; the page should see the name the user knows.
            let mut files = vec![];
            for (i, (name, path)) in names.iter().zip(&paths).enumerate() {
                if rows.iter().any(|(n, _)| n == name) {
                    let leaf = Path::new(name).file_name().map(|n| n.to_owned()).unwrap_or_else(|| "file".into());
                    let dir = s.profile.join("mz-uploads").join(i.to_string());
                    let _ = std::fs::remove_dir_all(&dir);
                    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                    std::fs::copy(path, dir.join(&leaf)).map_err(|e| e.to_string())?;
                    files.push(dir.join(leaf).display().to_string());
                } else {
                    files.push(path.display().to_string());
                }
            }
            s.cdp.call_in(f.sess.as_deref(), "DOM.setFileInputFiles", json!({ "objectId": oid, "files": files })).await?;
            out = json!({ "uploaded": names });
        }
        "browser_back" => {
            s.cdp.eval("history.back()").await?;
            s.wait_settled().await;
        }
        other => return Err(format!("unknown browser tool `{other}`")),
    }
    // The user took it while this step ran: what is on the page from here on is theirs, so nothing of it is kept or sent.
    if Hands::on(&h.hands.taken) {
        drop(s);
        changed(chat_id);
        let note = "The user took over the browser during this step, so what it read is left out. Your next browser step waits until they hand back; look again then.";
        let mut kept = json!({ "note": note });
        for k in ["clicked", "typed", "uploaded"] {
            if let Some(v) = out.get(k) {
                kept[k] = v.clone();
            }
        }
        return Ok((kept, None));
    }
    // A page may have opened a tab (or closed ours): the agent and the pane go there.
    if tool != "browser_tabs" {
        if let Some(url) = s.follow_tabs().await {
            out["new_tab"] = json!(format!("A new tab opened and is now the current one: {url}"));
        }
    }
    // A tab the page opened may have loaded one before we were attached to it.
    if let Some(why) = s.frames().await.iter().find_map(|f| closed_page(&f.url)) {
        let _ = s.cdp.call("Page.navigate", json!({ "url": "about:blank" })).await;
        return Err(why);
    }
    let (saved, refused) = take_downloads(db, chat_id, &s, begun0).await;
    if !saved.is_empty() {
        out["downloads"] = json!(saved);
    }
    if !refused.is_empty() {
        out["downloads_refused"] = json!(refused);
    }
    // Every step is on record with what the page looked like after it.
    let (url, title) = s.where_().await;
    let shot = s.screenshot(55).await.ok().filter(|_| !Hands::on(&h.hands.taken));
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
    if tool == "browser_open" {
        obj.insert("window".into(), json!(if Hands::on(&h.hands.shown) { window::IS_SHOWN } else { window::IS_HIDDEN }));
    }
    if touched {
        obj.insert("note".into(), json!("The user took over the browser and has handed it back; the page may have changed. Look again before going on."));
    }
    changed(chat_id);
    Ok((out, image))
}

/// The live view for the pane (a fresh screenshot) and the API.
pub async fn view(chat_id: &str, with_image: bool) -> View {
    let can_show = can_show().is_ok();
    let Some(h) = get(chat_id).await else {
        return View { open: false, url: String::new(), title: String::new(), taken_over: false, browser: String::new(), profile: String::new(), tabs: 0, shown: false, reason: None, can_show, image: None };
    };
    let mut s = h.inner.lock().await;
    let (taken_over, shown) = (Hands::on(&h.hands.taken), Hands::on(&h.hands.shown));
    // The user is in the window: what they do there is on their own screen, and theirs to move about in.
    let theirs = taken_over && shown;
    let (url, title, tabs) = if theirs {
        s.snap.front()
    } else {
        s.follow_tabs().await;
        let (url, title) = s.where_().await;
        (url, title, s.tabs().await.len())
    };
    let image = if with_image && !theirs {
        use base64::Engine;
        s.screenshot(60).await.ok().map(|b| format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(b)))
    } else {
        None
    };
    let reason = h.reason.lock().unwrap().clone().filter(|_| theirs);
    View { open: true, url, title, taken_over, browser: s.browser.clone(), profile: s.profile.display().to_string(), tabs, shown, reason, can_show, image }
}

/// Take over or hand back.
pub async fn set_taken_over(chat_id: &str, on: bool) -> Result<(), String> {
    let h = get(chat_id).await.ok_or("No browser is open in this chat.")?;
    if on {
        h.hands.take();
    }
    let mut s = h.inner.lock().await;
    s.last_used = Instant::now();
    if !on {
        if Hands::on(&h.hands.shown) && Hands::on(&h.hands.taken) {
            s.follow_the_user().await;
        }
        h.hands.taken.store(false, Ordering::SeqCst);
    }
    drop(s);
    changed(chat_id);
    Ok(())
}

/// The user's own input while they have taken over: `click` at x/y (page
/// pixels), `type` text, `key`, or `scroll` by dy.
pub async fn user_input(chat_id: &str, input: &Value) -> Result<(), String> {
    let h = get(chat_id).await.ok_or("No browser is open in this chat.")?;
    if !Hands::on(&h.hands.taken) {
        return Err("Take over first: the agent is driving this browser.".into());
    }
    if Hands::on(&h.hands.shown) {
        return Err("The browser is in its own window on the computer: use it there, or hide the window first.".into());
    }
    let mut s = h.inner.lock().await;
    s.last_used = Instant::now();
    match input["kind"].as_str().unwrap_or("") {
        "click" => {
            s.focus = None;
            s.click_at(input["x"].as_f64().ok_or("click needs x")?, input["y"].as_f64().ok_or("click needs y")?).await?
        }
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
    s.follow_tabs().await;
    drop(s);
    changed(chat_id);
    Ok(())
}

// ── Uploads and downloads ────────────────────────────────────────────────────

/// Downloads bigger than this are deleted, not kept.
pub const DOWNLOAD_CAP: u64 = 50 * 1024 * 1024;

/// A file the agent may put in a page's file field: one of this chat's
/// attachments (by file name), or a file inside the project folder (relative or
/// absolute, symlinks resolved). Anything else is refused.
pub fn upload_path(name: &str, attachments: &[(String, String)], project: Option<&Path>) -> Result<PathBuf, String> {
    upload_path_in(name, attachments, project, Some(&crate::secret_places::home()), ROOT.get().and_then(|r| r.parent()))
}

fn upload_path_in(name: &str, attachments: &[(String, String)], project: Option<&Path>, home: Option<&Path>, data: Option<&Path>) -> Result<PathBuf, String> {
    if let Some((_, p)) = attachments.iter().rev().find(|(n, _)| n == name) {
        let p = PathBuf::from(p);
        if home.is_some_and(|h| crate::key_guard::in_place(h, &p)) {
            return Err(format!("`{name}` leads to {KEY_PLACE}, so it is never uploaded"));
        }
        return if p.is_file() { Ok(p) } else { Err(format!("the attachment `{name}` is gone from disk")) };
    }
    let project = project
        .and_then(|p| p.canonicalize().ok())
        .ok_or_else(|| format!("`{name}` is not one of this chat's attachments, and this chat has no project folder to take it from"))?;
    let want = Path::new(name);
    let real = (if want.is_absolute() { want.to_path_buf() } else { project.join(want) })
        .canonicalize()
        .map_err(|_| format!("`{name}` is not one of this chat's attachments and is not a file in the project folder"))?;
    if !real.starts_with(&project) || !real.is_file() {
        return Err(format!("`{name}` is outside the chat's attachments and the project folder: only those can be uploaded"));
    }
    if let Some(why) = sensitive(&real, home, data) {
        return Err(format!("`{name}` is {why}, so it is never uploaded, even from the project folder"));
    }
    Ok(real)
}

/// A saved file is taken into the chat's files, so what a page may not open it may not save either: the word that ends such a download.
fn no_download(event: &Value) -> Option<Value> {
    closed_page(event["params"]["url"].as_str()?)?;
    Some(json!({ "id": 0, "method": "Browser.cancelDownload", "params": { "guid": event["params"]["guid"] } }))
}

/// Why a `file:` page may not open: the app's own files, and what is never uploaded.
fn closed_page(url: &str) -> Option<String> {
    let p = crate::own_data::file_url(url)?;
    crate::own_data::refuse(&p).or_else(|| {
        sensitive(&crate::own_data::real(&p), Some(&crate::secret_places::home()), None).map(|why| format!("{} is {why}, so the browser doesn't open it", p.display()))
    })
}

const KEY_PLACE: &str = "a credentials location (~/.ssh, ~/.aws, keychains, browser profiles and the like)";

/// Why a resolved path must never be uploaded (credentials, keys, the app's own data), if it must not.
fn sensitive(real: &Path, home: Option<&Path>, data: Option<&Path>) -> Option<&'static str> {
    if home.is_some_and(|h| crate::key_guard::in_place(h, real)) {
        return Some(KEY_PLACE);
    }
    if data.and_then(|d| d.canonicalize().ok()).is_some_and(|d| real.starts_with(d)) || crate::own_data::held().has(real) {
        return Some("inside MultiZone's own data folder");
    }
    let n = real.file_name()?.to_string_lossy().to_lowercase();
    if n == ".env" || n == ".envrc" || n.starts_with(".env.") || n.ends_with(".p12") || n.ends_with(".pem") || n.ends_with(".key") || n.starts_with("id_rsa") || n.starts_with("id_ed25519") || n.starts_with("id_ecdsa") || n.starts_with("id_dsa") {
        return Some("a secrets or private-key file (.env, .pem, id_*)");
    }
    None
}

/// What the page's downloads have come to, told by the browser's own events.
#[derive(Default)]
struct Downloads {
    begun: AtomicU64,
    /// One was of a file no page may open ([`no_download`]).
    closed: AtomicBool,
}

#[derive(Debug, Default)]
struct Scan {
    kept: Vec<(PathBuf, u64)>,
    /// Deleted for being over the cap.
    too_big: Vec<(String, u64)>,
    /// A download is still being written.
    busy: bool,
}

/// What is in the browser's download folder: finished files, the ones over `cap`
/// (deleted, even half-written) and whether any is still coming. `closed`: a page went for a file it may not have, and a small one can be
/// whole before the browser hears no. Nothing here says which it is, so every finished one is deleted.
fn scan_downloads(dir: &Path, cap: u64, closed: bool) -> Scan {
    let mut sc = Scan::default();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(m) = e.metadata() else { continue };
        if !m.is_file() {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        let temp = name.starts_with('.') || name.ends_with(".crdownload") || name.ends_with(".tmp");
        if m.len() > cap {
            let _ = std::fs::remove_file(e.path());
            sc.too_big.push((name.trim_end_matches(".crdownload").to_string(), m.len()));
        } else if temp {
            sc.busy = true;
        } else if closed {
            let _ = std::fs::remove_file(e.path());
        } else {
            sc.kept.push((e.path(), m.len()));
        }
    }
    sc
}

/// Take what the step downloaded into the chat's files (an attachment row, never opened or run).
/// Returns `(saved, refused)` as JSON for the step card.
async fn take_downloads(db: &SqlitePool, chat_id: &str, s: &Session, begun0: u64) -> (Vec<Value>, Vec<Value>) {
    let (mut saved, mut refused) = (vec![], vec![]);
    let (start, mut closed) = (Instant::now(), false);
    loop {
        // Looked at again after the folder: the browser may tell of it in between.
        let was = closed;
        closed |= s.dl.closed.swap(false, Ordering::SeqCst);
        let mut sc = scan_downloads(&s.dl_dir, DOWNLOAD_CAP, closed);
        if !closed && s.dl.closed.swap(false, Ordering::SeqCst) {
            closed = true;
            sc = scan_downloads(&s.dl_dir, DOWNLOAD_CAP, closed);
        }
        if closed && !was {
            refused.push(json!({ "name": "file", "size": 0, "why": "the page tried to save a file from a place with saved keys or from MultiZone's own data, so what this step downloaded was deleted" }));
        }
        let started = s.dl.begun.load(Ordering::SeqCst) > begun0;
        let got = !sc.kept.is_empty() || !sc.too_big.is_empty();
        for (name, size) in sc.too_big {
            refused.push(json!({ "name": name, "size": size, "why": format!("over the {} MB limit; deleted", DOWNLOAD_CAP / 1024 / 1024) }));
        }
        for (path, size) in sc.kept {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let ext: String = path.extension().map(|e| e.to_string_lossy().chars().filter(|c| c.is_ascii_alphanumeric()).take(8).collect()).unwrap_or_default();
            let id = crate::commands::new_id();
            let dest = root().with_file_name("attachments").join(format!("{id}.{}", if ext.is_empty() { "bin" } else { &ext }));
            let moved = std::fs::create_dir_all(dest.parent().unwrap()).is_ok() && (std::fs::rename(&path, &dest).is_ok() || (std::fs::copy(&path, &dest).is_ok() && std::fs::remove_file(&path).is_ok()));
            if !moved {
                continue;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o644)); // never executable
            }
            let r = sqlx::query("INSERT INTO attachments (id, message_id, chat_id, file_name, file_type, storage_path, content, page_count, created_at) VALUES (?1, NULL, ?2, ?3, 'other', ?4, NULL, NULL, ?5)")
                .bind(&id).bind(chat_id).bind(&name).bind(dest.display().to_string()).bind(crate::commands::now_ts())
                .execute(db).await;
            if r.is_ok() {
                saved.push(json!({ "name": name, "size": size, "id": id }));
            }
        }
        // Wait for a download that has begun (or is half-written) to finish, up to 10 s.
        if !(sc.busy || (started && !got && saved.is_empty() && refused.is_empty())) || start.elapsed() > Duration::from_secs(10) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    (saved, refused)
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

    #[cfg(unix)]
    async fn start_error(script: &str) -> String {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("Stand-in Browser");
        std::fs::write(&exe, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        launch(&exe, dir.path(), false, dir.path(), &Default::default(), &Default::default()).await.map(|_| ()).unwrap_err()
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_browser_that_does_not_start_is_named_with_the_way_out() {
        let e = start_error("exit 3").await;
        assert!(e.starts_with("Stand-in Browser closed as soon as it was started") && e.contains("Agent browser"), "{e}");
    }

    #[cfg(unix)]
    #[tokio::test]
    #[ignore = "waits the full 20 s"]
    async fn a_browser_that_hangs_at_start_is_named_with_the_way_out() {
        let e = start_error("exec sleep 60").await;
        assert!(e.starts_with("Stand-in Browser started but did not answer") && e.contains("Agent browser"), "{e}");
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

    #[test]
    fn the_sweep_leaves_a_kept_profile_and_a_throwaway_wipe_cannot_touch_it() {
        let root = tempfile::tempdir().unwrap();
        let r = root.path();
        let kept = named_dir(r, "z/../1");
        assert_eq!(kept, r.join("zone-z1"), "the zone id cannot climb out of the folder");
        std::fs::create_dir_all(kept.join("Default")).unwrap();
        std::fs::create_dir_all(r.join("run-1")).unwrap();
        assert_eq!(sweep(r), 1);
        assert!(kept.exists(), "a zone's kept profile survives the sweep");
        assert!(!remove_profile_in(&kept, r), "closing a throwaway never deletes a kept one");
        assert!(is_named(&kept, r) && rm_retry(&kept) && !kept.exists(), "the wipe deletes it");
    }

    #[test]
    fn uploads_come_only_from_the_chats_attachments_or_the_project_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("proj");
        std::fs::create_dir_all(project.join("sub")).unwrap();
        std::fs::write(project.join("sub/cv.txt"), b"cv").unwrap();
        let secret = tmp.path().join("secret.txt");
        std::fs::write(&secret, b"s").unwrap();
        let att = tmp.path().join("abc.txt");
        std::fs::write(&att, b"a").unwrap();
        let rows = vec![("notes.txt".to_string(), att.display().to_string())];
        let p = Some(project.as_path());

        assert_eq!(upload_path("notes.txt", &rows, p).unwrap(), att, "an attachment by its name");
        assert_eq!(upload_path("notes.txt", &rows, None).unwrap(), att, "no project needed for an attachment");
        assert!(upload_path("sub/cv.txt", &rows, p).unwrap().ends_with("sub/cv.txt"), "a project file by relative path");
        let abs = project.canonicalize().unwrap().join("sub/cv.txt");
        assert_eq!(upload_path(&abs.display().to_string(), &rows, p).unwrap(), abs, "or absolute");
        assert!(upload_path(&secret.display().to_string(), &rows, p).is_err(), "a file outside both is refused");
        assert!(upload_path("../secret.txt", &rows, p).is_err(), "so is a climb out of the project");
        assert!(upload_path("sub/cv.txt", &rows, None).is_err(), "no project, no project files");
        assert!(upload_path("sub", &rows, p).is_err(), "a folder is not a file");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&secret, project.join("link.txt")).unwrap();
            assert!(upload_path("link.txt", &rows, p).is_err(), "a symlink out of the project is followed and refused");
        }
    }

    #[test]
    fn credentials_are_never_uploaded_even_when_the_project_is_home() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().canonicalize().unwrap();
        let data = home.join("appdata");
        for (d, f) in [(".ssh", "config"), (".aws", "credentials"), (".gnupg", "k"), (".config/gcloud", "a.json"), (".kube", "config"),
                       (".docker", "config.json"), ("Library/Keychains", "login.keychain"), (".config/gh", "hosts.yml"), (".cargo", "credentials.toml"),
                       ("Library/Application Support/Google/Chrome", "Cookies"), ("work", ".envrc"), ("work", "x.p12"), ("appdata", "db.sqlite"), ("work", ".env"), ("work", "x.pem"), ("work", "id_ed25519")] {
            std::fs::create_dir_all(home.join(d)).unwrap();
            let p = home.join(d).join(f);
            std::fs::write(&p, b"s").unwrap();
            assert!(sensitive(&p, Some(&home), Some(&data)).is_some(), "{d}/{f}");
        }
        for f in [".netrc", ".npmrc", ".pypirc", ".git-credentials"] {
            std::fs::write(home.join(f), b"s").unwrap();
            assert!(sensitive(&home.join(f), Some(&home), Some(&data)).is_some(), "{f}");
        }
        std::fs::write(home.join("work/cv.txt"), b"ok").unwrap();
        assert!(sensitive(&home.join("work/cv.txt"), Some(&home), Some(&data)).is_none());
        #[cfg(unix)]
        {
            // Dotfile managers: the whole folder linked, or a file in it.
            std::fs::remove_dir_all(home.join(".aws")).unwrap();
            std::fs::create_dir_all(home.join("dotfiles/aws")).unwrap();
            std::fs::write(home.join("dotfiles/aws/credentials"), b"s").unwrap();
            std::fs::write(home.join("dotfiles/kubeconf"), b"s").unwrap();
            std::fs::write(home.join("dotfiles/readme"), b"ok").unwrap();
            std::os::unix::fs::symlink(home.join("dotfiles/aws"), home.join(".aws")).unwrap();
            std::os::unix::fs::symlink(home.join("dotfiles/kubeconf"), home.join(".kube/linked")).unwrap();
            let s = |p: &str| sensitive(&home.join(p), Some(&home), Some(&data)).is_some();
            assert!(s("dotfiles/aws/credentials") && s("dotfiles/kubeconf") && !s("dotfiles/readme"));
        }
        // upload_path with the project = home: ordinary files pass, a symlink into ~/.ssh does not
        let up = |n: &str| upload_path_in(n, &[], Some(&home), Some(&home), Some(&data));
        assert!(up("work/cv.txt").is_ok());
        let msg = up(".ssh/config").unwrap_err();
        assert!(msg.contains("never uploaded"), "{msg}");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(home.join(".ssh/config"), home.join("work/innocent.txt")).unwrap();
            assert!(up("work/innocent.txt").is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_key_opens_in_no_page_and_no_upload_by_any_name() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().canonicalize().unwrap().join("me");
        crate::secret_places::fill(&home);
        std::fs::create_dir_all(home.join("work")).unwrap();
        std::fs::write(home.join("work/cv.txt"), "ok").unwrap();
        std::fs::hard_link(home.join(".pypirc"), home.join("work/hard.txt")).unwrap();
        let mut keys: Vec<PathBuf> = [".netrc", ".git-credentials", ".aws/credentials", "work/hard.txt", ".ssh/config"].iter().map(|f| home.join(f)).collect();
        std::fs::write(home.join(".git-credentials"), "s").unwrap();
        #[cfg(target_os = "macos")]
        {
            use std::os::unix::fs::MetadataExt;
            let m = std::fs::metadata(home.join(".netrc")).unwrap();
            keys.extend([PathBuf::from(format!("/System/Volumes/Data{}", home.join(".aws/credentials").display())), format!("/.vol/{}/{}", m.dev(), m.ino()).into()]);
        }
        let mut open = vec![];
        for k in &keys {
            if sensitive(&crate::own_data::real(k), Some(&home), None).is_none() {
                open.push(format!("open {}", k.display()));
            }
            // An attachment row that leads to one is no way round it.
            let row = [("cv.txt".to_string(), k.display().to_string())];
            if upload_path_in("cv.txt", &row, None, Some(&home), None).is_ok() {
                open.push(format!("upload {}", k.display()));
            }
        }
        assert!(sensitive(&home.join("work/cv.txt"), Some(&home), None).is_none());
        // A page, however its address is spelled.
        let key = crate::secret_places::test_home().join(".aws/credentials").display().to_string();
        for u in [format!("file://{key}"), format!("FILE://{key}"), format!("view-source:file://{key}"), format!("View-Source:view-source:file://{key}"), format!("file://localhost{key}"), format!("file://any.host{key}"), format!("file:{key}"), format!("file:///{key}"), format!("file://{}#x", key.replace("aws", "%61ws"))] {
            if closed_page(&u).is_none() {
                open.push(format!("page {u}"));
            }
        }
        assert!(open.is_empty(), "{open:#?}");
        let fine = crate::secret_places::test_home().join(".zshrc");
        assert!(closed_page(&format!("file://{}", fine.display())).is_none() && closed_page("https://a.b/c").is_none() && closed_page("about:blank").is_none());
        // Nor does a page save one: that download is ended by its own id, and no other is.
        let saves = |url: &str| no_download(&json!({ "method": "Page.downloadWillBegin", "params": { "url": url, "guid": "g1" } }));
        let end = saves(&format!("file://{key}")).expect("a download of saved keys is ended");
        assert!(end["method"] == "Browser.cancelDownload" && end["params"]["guid"] == "g1", "{end}");
        assert!(saves(&format!("file://{}", fine.display())).is_none() && saves("https://a.b/c.zip").is_none() && saves("blob:https://a.b/1").is_none());
        // One that was whole before the browser heard no is not taken into the chat.
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("credentials"), "x").unwrap();
        assert!(scan_downloads(d.path(), 100, true).kept.is_empty() && !d.path().join("credentials").exists());
    }

    #[test]
    fn downloads_over_the_cap_are_deleted_and_partial_ones_wait() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("small.csv"), vec![0u8; 10]).unwrap();
        std::fs::write(d.path().join("big.bin"), vec![0u8; 101]).unwrap();
        std::fs::write(d.path().join("growing.zip.crdownload"), vec![0u8; 5]).unwrap();
        std::fs::write(d.path().join("huge.iso.crdownload"), vec![0u8; 500]).unwrap();
        let sc = scan_downloads(d.path(), 100, false);
        assert_eq!(sc.kept.len(), 1);
        assert!(sc.kept[0].0.ends_with("small.csv") && sc.kept[0].1 == 10);
        assert!(sc.busy, "a partial file under the cap means a download is still coming");
        let mut big: Vec<_> = sc.too_big.iter().map(|(n, s)| (n.as_str(), *s)).collect();
        big.sort();
        assert_eq!(big, vec![("big.bin", 101), ("huge.iso", 500)]);
        assert!(!d.path().join("big.bin").exists() && !d.path().join("huge.iso.crdownload").exists(), "over the cap is deleted, even half written");
        assert!(d.path().join("small.csv").exists());
    }
}
