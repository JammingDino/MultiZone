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
    if !crate::util::children::another_copy() {
        std::thread::spawn(move || sweep(&d));
    }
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

/// A browser that hangs takes the connection and says nothing: asked no longer than this.
const ANSWERS: Duration = Duration::from_secs(5);
const NO_ANSWER: &str = "the browser started but does not answer. Close it and try again";

struct Cdp {
    tx: mpsc::UnboundedSender<Message>,
    pending: Pending,
    next: AtomicU64,
    /// The last alert, confirm or prompt the page raised, and whether it was told yes.
    dialog: Arc<std::sync::Mutex<Option<(bool, String)>>>,
    /// Which of the page's questions the step under way may answer yes to.
    yes: Arc<std::sync::Mutex<Yes>>,
    /// Iframes that run in another process (cross-site), as `(sessionId, frameId)`.
    attached: Arc<std::sync::Mutex<Vec<(String, String)>>>,
    hands: Arc<Hands>,
}

impl Drop for Cdp {
    fn drop(&mut self) {
        let _ = self.tx.send(Message::Close(None)); // lets the old tab's socket tasks end
    }
}

/// A message of the browser's. Text cut in the middle of an emoji (a label at its 80th letter, or the page's own) comes with half a
/// letter in it, which is no JSON to us: unread, whoever asked would wait their whole 30 s.
fn message(text: &str) -> Option<Value> {
    static ESCAPES: OnceLock<regex::Regex> = OnceLock::new();
    let escapes = ESCAPES.get_or_init(|| regex::Regex::new(r"\\(?:u[dD][89abAB][0-9a-fA-F]{2}\\u[dD][c-fC-F][0-9a-fA-F]{2}|(u[dD][89a-fA-F][0-9a-fA-F]{2})|.)").unwrap());
    serde_json::from_str(text).ok().or_else(|| {
        let whole = escapes.replace_all(text, |c: &regex::Captures| if c.get(1).is_some() { r"\ufffd".to_string() } else { c[0].to_string() });
        serde_json::from_str(&whole).ok()
    })
}

impl Cdp {
    /// `downloads` hears of the downloads the page began (see [`Session::dl`]).
    async fn connect(ws_url: &str, downloads: Arc<Downloads>, hands: Arc<Hands>) -> Result<Self, String> {
        let (ws, _) = tokio::time::timeout(ANSWERS, tokio_tungstenite::connect_async(ws_url))
            .await
            .map_err(|_| NO_ANSWER.to_string())?
            .map_err(|e| format!("could not connect to the browser: {e}"))?;
        let (mut sink, mut stream) = ws.split();
        let (tx, mut rx) = mpsc::unbounded_channel::<Message>();
        let writer = tokio::spawn(async move {
            while let Some(m) = rx.recv().await {
                if sink.send(m).await.is_err() {
                    break;
                }
            }
        });
        let pending: Pending = Default::default();
        let dialog: Arc<std::sync::Mutex<Option<(bool, String)>>> = Default::default();
        let yes: Arc<std::sync::Mutex<Yes>> = Default::default();
        let said = yes.clone();
        let attached: Arc<std::sync::Mutex<Vec<(String, String)>>> = Default::default();
        let (p, d, t, at, hd) = (pending.clone(), dialog.clone(), tx.clone(), attached.clone(), hands.clone());
        tokio::spawn(async move {
            while let Some(Ok(msg)) = stream.next().await {
                let Message::Text(text) = msg else { continue };
                let Some(v) = message(text.as_str()) else { continue };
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
                    // "Delete all 12 photos?" is the user's to answer, unless they said yes to this step.
                    let accept = !matches!(kind, "confirm" | "prompt") || Hands::on(&hd.taken) || said.lock().unwrap().covers(text);
                    {
                        let mut d = d.lock().unwrap();
                        // A "no" is not talked over by the "Cancelled." that follows it.
                        if d.as_ref().is_none_or(|(ok, _)| *ok) {
                            *d = Some((accept, if accept { format!("{kind}: {text}") } else { text.to_string() }));
                        }
                    }
                    let mut msg = json!({ "id": 0, "method": "Page.handleJavaScriptDialog", "params": { "accept": accept } });
                    if let Some(sid) = v["sessionId"].as_str() {
                        msg["sessionId"] = json!(sid);
                    }
                    let _ = t.send(Message::text(msg.to_string()));
                } else if v["method"] == "Target.attachedToTarget" && v["params"]["targetInfo"]["type"] == "iframe" {
                    let (sid, fid) = (v["params"]["sessionId"].as_str().unwrap_or(""), v["params"]["targetInfo"]["targetId"].as_str().unwrap_or(""));
                    at.lock().unwrap().push((sid.to_string(), fid.to_string()));
                    // And the frames of other sites inside this one.
                    let inside = json!({ "id": 0, "sessionId": sid, "method": "Target.setAutoAttach", "params": { "autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true } });
                    let _ = t.send(Message::text(inside.to_string()));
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
            // Nothing more can be asked: a call made from here on is told so at once, not after its 30 s.
            writer.abort();
            let _ = writer.await;
            // Dropping the senders wakes every waiting call with "closed".
            p.lock().unwrap().clear();
        });
        Ok(Self { tx, pending, next: AtomicU64::new(1), dialog, yes, attached, hands })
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
    /// What the approval step found each step about to run would press.
    judged: HashMap<String, Verdict>,
    /// The step whose page asked something and was told no, and what it asked: the next try asks the user.
    asked: Option<(String, String)>,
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
    // One at a time: two starting at once would share a kept profile, or leave the first browser running unseen.
    static STARTING: Mutex<()> = Mutex::const_new(());
    let _one = STARTING.lock().await;
    if let Some(h) = get(chat_id).await {
        return Ok(h);
    }
    let setting = setting_str(db, "browserPath").await;
    let exe = find_browser(setting.as_deref()).ok_or_else(|| match &setting {
        Some(p) if !p.trim().is_empty() => format!("The browser chosen in Settings → Runs → Agent browser does not exist: `{p}`"),
        _ => "No Chrome or Edge was found on this computer. Install one, or pick a Chromium-based browser in Settings → Runs → Agent browser".to_string(),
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
        inner: Mutex::new(Session { child, exe, profile: profile.clone(), cdp, browser, last_used: Instant::now(), port, known: vec![target_id.clone()], target_id, dl_dir, dl, focus: None, judged: Default::default(), asked: None, snap: Default::default() }),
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
    // opens its own window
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
    #[cfg(all(test, unix))]
    crate::util::children::ends_with_the_test(child.id());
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
        format!("{name} {what}. If the agent's browser is already open, close it and try again. Otherwise pick another browser in Settings → Runs → Agent browser")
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
    let (mut found, start) = (None, Instant::now());
    while start.elapsed() < ANSWERS * 3 {
        found = page_targets(port).await.into_iter().find(|t| want.is_none_or(|w| t.id == w));
        if found.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let Some(t) = found else {
        return Err(if targets(port).await.is_none() { NO_ANSWER } else { "the browser opened no page" }.into());
    };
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
    let http = reqwest::Client::builder().no_proxy().timeout(ANSWERS).build().ok()?;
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
    /// What it shows, when `label` is an accessible name instead.
    pub text: String,
    /// A link, a button, or anything else made to be clicked.
    pub clickable: bool,
    /// Its form is sent as soon as its value changes.
    pub changes: bool,
    /// A link to another page at an ordinary address, with no handler in the markup.
    pub goes: bool,
    /// The words of its form's own button, the one Enter in a field presses; with no form, of a Send
    /// button beside it.
    pub form_button: String,
    /// Its form names no method, so a script likely sends it.
    pub scripted: bool,
    /// Text is written in it, over more than one line.
    pub writes: bool,
    /// What is around it is about cookies.
    pub cookies: bool,
    /// It has the keys, and holds a tree of its own that can't be read.
    pub closed: bool,
    /// The address of a frame here that is too deep to be read.
    pub unread: String,
    pub url: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    Click,
    Enter,
    Space,
    /// Arrows and the like, which change a list's choice.
    Arrow,
}

const PAY: &[&str] = &["pay", "pay now", "buy", "buy now", "purchase", "checkout", "check out", "place order", "order now", "complete order", "confirm order", "complete purchase", "subscribe", "donate", "place bid"];
const SIGN_IN: &[&str] = &["sign in", "signin", "log in", "login", "sign up", "signup", "register", "create account", "log on", "continue with"];
const SUBMIT: &[&str] = &["submit", "send", "post", "publish", "confirm", "delete", "apply", "book", "reserve", "transfer", "erase", "remove account", "close account"];

/// What a link or other clickable thing has to be called, and nothing more, to count: these act.
/// Links that only lead somewhere ("Sign in", "Checkout", "How to send money") don't.
const ACT_LABELS: &[&str] = &[
    "pay", "pay now", "buy", "buy now", "buy it now", "purchase", "place order", "place your order", "order now", "complete order", "confirm order", "submit order",
    "complete purchase", "confirm purchase", "confirm payment", "confirm and pay", "donate now", "send", "send now", "send message", "send email", "send money",
    "delete", "delete account", "delete my account", "delete your account", "publish", "transfer", "transfer money",
];

/// What a link that runs a script, or a menu item, starts with when it acts ("Delete message", "Send invite").
const ACT_VERBS: &[&str] = &["pay", "buy", "purchase", "send", "post", "publish", "submit", "delete", "erase", "transfer", "donate"];

/// What a chat box's own button says; Enter in the box presses it.
const WRITES: &[&str] = &["send", "post", "publish", "reply", "comment", "submit", "tweet"];

/// What the buttons of a cookie banner start with, and what else one that "saves" or "confirms" has to say.
const COOKIES: &[&str] = &["accept", "allow", "agree", "i", "got", "reject", "decline", "deny", "refuse", "disagree", "only", "use", "necessary", "essential", "manage"];
const COOKIE_CHOICES: &[&str] = &["choice", "choices", "preferences", "settings", "selection", "cookies"];

/// Cookie, basket and search buttons: they send a form, and nothing a person would be asked about.
const HARMLESS: &[&str] = &["search", "find", "accept all", "accept all cookies", "accept cookies", "allow all", "allow all cookies", "reject all", "reject all cookies", "reject cookies", "add to cart", "add to basket", "add to bag"];

fn words(label: &str) -> Vec<String> {
    let spaced: String = label.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
    spaced.split_whitespace().map(String::from).collect()
}

fn says(label: &str, phrases: &[&str]) -> bool {
    let words = format!(" {} ", words(label).join(" "));
    phrases.iter().any(|p| words.contains(&format!(" {p} ")))
}

/// The whole label is one of [`ACT_LABELS`], prices aside ("Pay $12.00", "Buy now for €5").
fn names_act(label: &str) -> bool {
    let mut w = words(label);
    w.retain(|w| !w.chars().all(|c| c.is_ascii_digit()) && !matches!(w.as_str(), "usd" | "nzd" | "aud" | "cad" | "eur" | "gbp" | "nz" | "us"));
    if w.last().is_some_and(|l| l == "for") {
        w.pop();
    }
    ACT_LABELS.contains(&w.join(" ").as_str())
}

/// A short label that starts with what it does. Only for what leads to no other page: a headline can start so too.
fn starts_act(label: &str) -> bool {
    let w = words(label);
    (2..=4).contains(&w.len()) && ACT_VERBS.contains(&w[0].as_str())
}

/// A button of a cookie banner, by its own words and by what is around it.
fn cookie_button(f: &Facts) -> bool {
    let one = |n: &str| (words(n).first().is_some_and(|w| COOKIES.contains(&w.as_str())) || says(n, &["confirm", "save", "submit"]) && says(n, COOKIE_CHOICES)) && !says(n, PAY) && !says(n, SIGN_IN) && !says(n, &["send", "post", "publish", "delete", "transfer", "book"]);
    f.cookies && [&f.label, &f.text].into_iter().filter(|n| !words(n).is_empty()).all(|n| one(n))
}

/// Enter here presses a button that says what it does, whatever the form says it does.
fn by_button(act: Act, f: &Facts) -> bool {
    let button = matches!(f.kind.as_str(), "submit" | "button" | "image" | "reset");
    act == Act::Enter && (f.tag == "input" && !button || f.writes) && f.scripted && [PAY, SIGN_IN, SUBMIT, WRITES].iter().any(|p| says(&f.form_button, p))
}

/// Whether an action submits a form, signs in or pays: `Some("pay" | "sign in"
/// | "submit")`, else `None`.
///
/// A form sent by GET only navigates (a search box), so it counts only when it
/// carries a password or card field. A button counts when it sends a form that
/// matters or says what it does ("Pay", "Log in", "Send"); a link or other
/// clickable thing only when its whole label is one of [`ACT_LABELS`], or it leads
/// nowhere and starts with one of [`ACT_VERBS`].
pub fn classify(act: Act, f: &Facts) -> Option<&'static str> {
    let sends = f.in_form && !matches!(f.form_method.as_str(), "get" | "dialog");
    let sensitive = f.has_password || f.has_card;
    let input = f.tag == "input";
    let input_button = input && matches!(f.kind.as_str(), "submit" | "button" | "image" | "reset");
    let by_button = by_button(act, f);
    let marks = |phrases| says(&f.label, phrases) || says(&f.text, phrases) || (by_button && says(&f.form_button, phrases));
    // A button with no words at all is not known to be harmless.
    let named: Vec<_> = [&f.label, &f.text].into_iter().filter(|n| !words(n).is_empty()).collect();
    let harmless = !sensitive && !named.is_empty() && named.iter().all(|n| HARMLESS.contains(&words(n).join(" ").as_str()));
    let cookies = !sensitive && !named.is_empty() && cookie_button(f);
    let searches = !sensitive && matches!(words(&f.form_button).join(" ").as_str(), "search" | "find");
    let pressed = if f.tag == "button" || f.role == "button" || input_button {
        !cookies && ((f.submit_control && f.in_form && (sends || sensitive) && !harmless) || marks(PAY) || marks(SIGN_IN) || marks(SUBMIT))
    } else {
        // A "Buy", "Pay" or "Send" link to another page only opens it, as `browser_open` would.
        let only_opens = |n: &str| f.goes && words(n).first().is_some_and(|w| matches!(w.as_str(), "buy" | "pay" | "send"));
        let acts = |n: &str| names_act(n) && !only_opens(n) || !f.goes && f.tag != "summary" && starts_act(n);
        // "Sign in" beside a password box signs in; elsewhere it leads to one.
        let signs_in = |n: &str| !f.goes && f.has_password && SIGN_IN.contains(&words(n).join(" ").as_str());
        f.clickable && [&f.label, &f.text].iter().any(|n| acts(n) || signs_in(n))
    };
    let tick = input && matches!(f.kind.as_str(), "checkbox" | "radio");
    let on_change = f.changes && (sends || sensitive);
    let fires = match act {
        Act::Click | Act::Space => pressed || (tick && on_change),
        Act::Enter => pressed || by_button || (f.in_form && input && !input_button && f.kind != "file" && (sends || sensitive) && !searches),
        Act::Arrow => on_change && (f.tag == "select" || tick),
    };
    if !fires {
        return None;
    }
    // Fields elsewhere on the page don't name what a link does.
    Some(if f.has_card && f.in_form || marks(PAY) {
        "pay"
    } else if f.has_password && f.in_form || marks(SIGN_IN) {
        "sign in"
    } else {
        "submit"
    })
}

/// Where a `browser_click` at x/y lands; `None` when the call names an element instead.
fn click_point(args: &Value) -> Option<(f64, f64)> {
    let named = ["ref", "text"].iter().any(|k| args.get(k).is_some_and(|v| !v.is_null()));
    if named {
        return None;
    }
    Some((args["x"].as_f64()?, args["y"].as_f64()?))
}

/// The field a `browser_type` call names (its label goes first), if it names one.
fn typed_field(args: &Value) -> Option<Value> {
    let given = |k: &str| args.get(k).filter(|v| !v.is_null());
    given("field").map(|f| json!({ "text": f })).or_else(|| given("ref").map(|r| json!({ "ref": r })))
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
    if !matches!(tool, "browser_click" | "browser_type" | "browser_key") {
        return None;
    }
    let h = get(chat_id).await.filter(|h| !h.hands.skips(tool))?;
    let mut s = h.inner.lock().await;
    let mut verdict = s.verdict(tool, &args).await;
    let card = match (&verdict.click.card, &verdict.press.card) {
        (Some(c), Some(p)) if c != p => Some(format!("{c}; then {p}")),
        (c, p) => c.clone().or_else(|| p.clone()),
    };
    let key = step_key(tool, &args);
    let question = s.asked.take_if(|(k, _)| *k == key).map(|(_, q)| q);
    let card = match (card, question) {
        (None, Some(q)) => {
            let card = format!("On {}: Answers yes to the page's question “{}”", site(&s.where_().await.0, true), clean(&q));
            verdict.yes = Yes::To(q);
            Some(card)
        }
        (card, _) => {
            verdict.yes = if card.is_some() { Yes::All } else { Yes::No };
            card
        }
    };
    s.judged.insert(key, verdict);
    card
}

/// What a step would press: by its click, then by its key.
#[derive(Default)]
struct Verdict {
    click: Seen,
    press: Seen,
    yes: Yes,
}

/// Which of a page's own questions ("Delete this?") a step may answer yes to.
#[derive(Default, Clone, PartialEq, Debug)]
enum Yes {
    #[default]
    No,
    /// The one the user was shown.
    To(String),
    /// The user approved the press itself.
    All,
}

impl Yes {
    fn covers(&self, question: &str) -> bool {
        match self {
            Yes::No => false,
            Yes::To(q) => q == question,
            Yes::All => true,
        }
    }
}

/// Lets a page's questions be answered for one step, and no longer.
struct OneStep(Arc<std::sync::Mutex<Yes>>);

impl Drop for OneStep {
    fn drop(&mut self) {
        *self.0.lock().unwrap() = Yes::No;
    }
}

/// One press, judged. `card` is `None` when it needs no yes; with `at` (an unread frame's whole
/// address) it is what a yes covers. `words` are only for saying what changed.
#[derive(Default)]
struct Seen {
    card: Option<String>,
    at: String,
    words: String,
    /// The element a yes is for, when one is needed.
    spot: Option<Spot>,
}

/// Which element, not only which words: two "Buy" buttons in a list read the same.
#[derive(Default)]
struct Spot {
    /// The browser's own number for the node.
    node: i64,
    /// Its place in the page, with what is around it: enough to know it again when it is drawn anew.
    place: Value,
}

impl Spot {
    /// The same node with the same around it, or another drawn in its place. `typed`: we have just
    /// typed in that very node, and what a page writes around a field as you type is no matter.
    fn holds(&self, now: &Spot, typed: bool) -> bool {
        let same = self.node == now.node;
        typed && same || self.place["around"] == now.place["around"] && (same || self.place["path"] == now.place["path"])
    }
}

/// Something pressed rather than typed in: `browser_type` would press it twice on one yes.
fn is_button(f: &Facts) -> bool {
    matches!(f.tag.as_str(), "button" | "a") || matches!(f.role.as_str(), "button" | "link") || f.tag == "input" && matches!(f.kind.as_str(), "submit" | "button" | "image" | "reset")
}

fn step_key(tool: &str, args: &Value) -> String {
    format!("{tool} {}", json!(["ref", "text", "field", "x", "y", "enter", "key"].map(|k| &args[k])))
}

/// The keys that can press something, by every name `Session::key` takes.
fn key_act(key: &str) -> Option<Act> {
    Some(match key.to_ascii_lowercase().as_str() {
        "enter" | "return" => Act::Enter,
        "space" | " " => Act::Space,
        "arrowup" | "up" | "arrowdown" | "down" | "arrowleft" | "left" | "arrowright" | "right" | "home" | "end" | "pageup" | "pagedown" => Act::Arrow,
        _ => return None,
    })
}

/// A page's own words, for the card: no quote marks to close ours with, nothing unseen or right-to-left.
fn clean(text: &str) -> String {
    crate::util::names::isolated(&said(text), false)
}

/// The same words for the model, and to compare: no character of ours in them.
fn said(text: &str) -> String {
    clean_to(text, 60, &['"', '“', '”', '„', '«', '»'])
}

/// Text that isn't the app's, on one line, at most `most` characters, without `marks` (what we quote it with) and what can't be seen
/// or turns the text round it about (the page's `plainly` spells the same ones out).
pub(crate) fn clean_to(text: &str, most: usize, marks: &[char]) -> String {
    let odd = |c: char| {
        c.is_control() || marks.contains(&c)
            || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0e}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
    };
    let kept: String = text.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !odd(*c)).collect();
    let kept = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    if kept.chars().count() > most {
        format!("{}…", crate::util::names::cut(&kept, most - 1))
    } else {
        kept
    }
}

/// Host (and port) of an address, and its path when asked.
fn site(url: &str, path: bool) -> String {
    let Ok(u) = reqwest::Url::parse(url) else { return "this page".into() };
    let host = match (u.host_str(), u.port()) {
        (Some(h), Some(p)) => format!("{h}:{p}"),
        (Some(h), None) => h.to_string(),
        (None, _) => format!("{}:", u.scheme()),
    };
    let tail: String = u.path().chars().take(40).collect();
    if path && tail != "/" { format!("{host}{tail}") } else { host }
}

/// What the approval card says: where first, then what would be pressed, in the words on screen and,
/// when it differs, the name the page gives it.
fn card(act: Act, kind: &str, facts: &Facts, page: &str) -> String {
    let by_button = by_button(act, facts);
    let what = match kind {
        "pay" => "Pays",
        "sign in" => "Signs in",
        _ if facts.in_form && (by_button || facts.submit_control || matches!(facts.tag.as_str(), "input" | "select")) => "Submits a form",
        _ => "Presses",
    };
    let (mut shown, mut named) = (clean(if by_button { &facts.form_button } else { &facts.text }), clean(&facts.label));
    if shown.is_empty() {
        shown = std::mem::take(&mut named);
    }
    let framed = Some(site(&facts.url, false)).filter(|f| *f != site(page, false)).map(|f| format!(" (in a frame from {f})")).unwrap_or_default();
    let mut out = format!("On {}{framed}: {what}", site(page, true));
    if !shown.is_empty() {
        out += &format!(" “{shown}”");
    }
    if !by_button && !named.is_empty() && words(&named) != words(&shown) {
        out += &format!(" (named “{named}” in the page)");
    }
    out
}

// ── Page scripts ─────────────────────────────────────────────────────────────

const PRELUDE: &str = r#"
const SEL = 'a[href],button,input:not([type=hidden]),select,textarea,summary,[role=button],[role=link],[role=checkbox],[role=tab],[role=menuitem],[contenteditable=""],[contenteditable=true],[onclick]';
const vis = (el) => { if (el.tagName === 'INPUT' && el.type === 'file') return true; const r = el.getBoundingClientRect(); if (r.width < 1 || r.height < 1) return false; const s = getComputedStyle(el); return s.visibility !== 'hidden' && s.display !== 'none'; };
const label = (el) => { const t = el.tagName.toLowerCase(); const l = (el.labels && el.labels[0] && el.labels[0].innerText) || el.getAttribute('aria-label') || (t === 'input' && /^(submit|button|reset)$/.test(el.type) ? el.value : '') || (t !== 'select' && t !== 'textarea' && t !== 'input' ? el.innerText || el.querySelector('img[alt]')?.alt : '') || el.getAttribute('placeholder') || el.getAttribute('title') || el.getAttribute('alt') || el.getAttribute('name') || ''; return String(l).trim().replace(/\s+/g, ' ').slice(0, 80); };
const byText = (text) => { const q = String(text).toLowerCase(); let best = null; for (const el of document.querySelectorAll(SEL)) { if (!vis(el)) continue; const l = label(el).toLowerCase(); if (l === q) return el; if (!best && l.includes(q)) best = el; } return best; };
const deep = (x, y) => { let el = document.elementFromPoint(x, y); while (el && el.shadowRoot) { const i = el.shadowRoot.elementFromPoint(x, y); if (!i || i === el) break; el = i; } return el; };
const byPoint = (x, y) => { const el = deep(x, y); for (let n = el; n; n = n.getRootNode().host) { const c = n.closest(SEL); if (c) return c; } return el; };
const focused = () => { let el = document.activeElement; while (el && el.shadowRoot && el.shadowRoot.activeElement) el = el.shadowRoot.activeElement; return el || document.documentElement; };
const place = (el) => { if (!el) return null; if (el.tagName === 'LABEL' && el.control) el = el.control; const path = []; for (let n = el; n; n = n.parentElement || n.getRootNode().host) { let i = 0; for (let s = n.previousElementSibling; s; s = s.previousElementSibling) if (s.tagName === n.tagName) i++; path.push(n.tagName + i); } const say = (e) => String(e.innerText || (/^(submit|button|reset)$/.test(e.type) ? e.value : '') || '').trim().replace(/\s+/g, ' '); const mine = say(el); const twins = (p) => [...p.querySelectorAll(el.tagName)].filter(o => say(o) === mine).length; let item = el; while (item.parentElement && item.parentElement !== document.body && twins(item.parentElement) < 2 && say(item.parentElement).length <= 300) item = item.parentElement; const attrs = ['href', 'name', 'formaction', 'data-id'].map(a => el.getAttribute(a)).concat(el.form ? el.form.getAttribute('action') : null); return { path: path.join('>'), around: JSON.stringify([location.href.split('#')[0], say(item).slice(0, 300), attrs]) }; };
const byNode = () => { let n = globalThis.mzHit; if (n && n.nodeType !== 1) n = n.parentElement || n.getRootNode().host; const el = n; for (; n; n = n.getRootNode().host) { const c = n.closest(SEL); if (c) return c; } return el || null; };
const drawn = (el) => ['::before', '::after'].map(p => (/^"(.*)"$/.exec(getComputedStyle(el, p).content) || [])[1] || '').join(' ');
const ends = (s) => { s = String(s || '').trim().replace(/\s+/g, ' '); return s.length > 160 ? s.slice(0, 80) + ' … ' + s.slice(-80) : s; };
const sender = (el) => { for (let n = el.parentElement, i = 0; n && i < 4; n = n.parentElement, i++) { const b = [...n.querySelectorAll('button,[role=button],input[type=submit]')].find(b => vis(b) && /^(send|post|publish|reply|comment|submit|tweet)\b/i.test(label(b))); if (b) return b; } return null; };
const byRef = (r) => document.querySelector('[data-mz-ref="' + r + '"]');
const facts = (el) => { if (!el) return null; if (el.tagName === 'LABEL' && el.control) el = el.control; const t = el.tagName.toLowerCase(); const f = el.form || el.closest('form'); const writes = t === 'textarea' || el.isContentEditable; const field = t === 'input' && !/^(submit|button|image|reset)$/.test(el.type); const line = field && /^(text|email|tel|url)$/.test(el.type) && !/search|find/i.test(label(el)); const def = f ? [...f.getRootNode().querySelectorAll('button,input')].find(b => b.form === f && (b.type === 'submit' || b.type === 'image')) : writes || line ? sender(el) : null; const near = el.closest('dialog,[role=dialog],[role=alertdialog],[id*=cookie i],[class*=cookie i],[id*=consent i],[class*=consent i]') || f || el.closest('section'); const scope = f || document; const ins = [...scope.querySelectorAll('input')].filter(i => f || vis(i)); return { tag: t, type: (el.getAttribute('type') || '').toLowerCase(), role: el.getAttribute('role') || '', label: label(el), in_form: !!f, form_method: f ? (el.getAttribute('formmethod') || (field && def && def.getAttribute('formmethod')) || f.getAttribute('method') || 'get').toLowerCase() : '', has_password: ins.some(i => i.type === 'password'), has_card: ins.some(i => /^cc-/.test(i.autocomplete || '') || /card|cc-?num|cvc|cvv|expir/i.test((i.name || '') + ' ' + (i.id || ''))), submit_control: (t === 'button' && (el.type === 'submit')) || (t === 'input' && (el.type === 'submit' || el.type === 'image')), text: ends(t === 'input' ? (/^(submit|button|reset)$/.test(el.type) ? el.value : '') : /^(select|textarea)$/.test(t) ? '' : (el.innerText || '') + ' ' + drawn(el)), writes, cookies: /\bcookies?\b/i.test(label(el)) || (!!near && ![...near.querySelectorAll('input,textarea,select')].some(i => vis(i) && !/^(checkbox|radio|submit|button)$/.test(i.type)) && /\bcookies?\b/i.test(String(near.innerText || '').slice(0, 3000))), clickable: !!el.closest('a[href],button,summary,[role=button],[role=link],[role=menuitem],[onclick]') || (t === 'input' && /^(submit|button|image|reset)$/.test(el.type)) || getComputedStyle(el).cursor === 'pointer', goes: !el.closest('[onclick],[role],[data-method],[data-turbo-method]') && !!el.closest('a[href]') && /^https?:$/.test(el.closest('a[href]').protocol) && el.closest('a[href]').href.split('#')[0] !== location.href.split('#')[0], form_button: def ? String([def.innerText, def.value, label(def)].find(s => /\p{L}/u.test(s || '')) || '').trim().replace(/\s+/g, ' ').slice(0, 80) : '', scripted: f ? !f.hasAttribute('method') : !!def, changes: /submit\s*\(/i.test((el.getAttribute('onchange') || '') + ((el.form && el.form.getAttribute('onchange')) || '')), url: location.href }; };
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
        // Each process's own tree, with the index of its root: box models are measured from that.
        let mut roots: Vec<(Option<String>, usize, Value)> = vec![(None, 0, t)];
        let mut next = 0;
        while next < roots.len() {
            let (sess, root, tree) = roots[next].clone();
            next += 1;
            let from = out[root].off;
            let mut todo = vec![&tree["frameTree"]];
            while let Some(node) = todo.pop() {
                for child in node["childFrames"].as_array().into_iter().flatten().take(20) {
                    let id = child["frame"]["id"].as_str().unwrap_or("");
                    // One with a process of its own is taken up below.
                    if attached.iter().any(|(_, f)| f == id) {
                        continue;
                    }
                    let Some(off) = self.frame_at(sess.as_deref(), id, from).await else { continue };
                    let Ok(w) = self.cdp.call_in(sess.as_deref(), "Page.createIsolatedWorld", json!({ "frameId": id, "worldName": "mz", "grantUniveralAccess": true })).await else { continue };
                    out.push(Frame { id: id.into(), sess: sess.clone(), ctx: w["executionContextId"].as_i64(), off, url: child["frame"]["url"].as_str().unwrap_or("").into() });
                    todo.push(child);
                }
            }
            if next < roots.len() {
                continue;
            }
            // A cross-site frame is in no tree of its parent's; its target id is its frame id.
            for (sid, fid) in &attached {
                if out.len() >= 60 || out.iter().any(|f| &f.id == fid) {
                    continue;
                }
                for (psess, proot, _) in roots.clone() {
                    let Some(off) = self.frame_at(psess.as_deref(), fid, out[proot].off).await else { continue };
                    let url = self.cdp.eval_in(Some(sid), None, "location.href").await.ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
                    let inside = self.cdp.call_in(Some(sid), "Page.getFrameTree", json!({})).await.unwrap_or_default();
                    roots.push((Some(sid.clone()), out.len(), inside));
                    out.push(Frame { id: fid.clone(), sess: Some(sid.clone()), ctx: None, off, url });
                    break;
                }
            }
        }
        out
    }

    /// Where frame `id` sits, if its `<iframe>` is in the process of `sess`, whose root is at `from`.
    async fn frame_at(&self, sess: Option<&str>, id: &str, from: (f64, f64)) -> Option<(f64, f64)> {
        let owner = self.cdp.call_in(sess, "DOM.getFrameOwner", json!({ "frameId": id })).await.ok()?;
        let bm = self.cdp.call_in(sess, "DOM.getBoxModel", json!({ "backendNodeId": owner["backendNodeId"] })).await.ok()?;
        let c = &bm["model"]["content"];
        Some((from.0 + c[0].as_f64().unwrap_or(0.0), from.1 + c[1].as_f64().unwrap_or(0.0)))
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

    /// The frame inside `f` that the element `expr` names holds, if it is one.
    async fn frame_in(&self, f: &Frame, expr: &str) -> Option<String> {
        let mut p = json!({ "expression": script(&format!("const el = {expr}; return el && /^I?FRAME$/.test(el.tagName) ? el : null;")), "returnByValue": false });
        if let Some(c) = f.ctx {
            p["contextId"] = json!(c);
        }
        let v = self.cdp.call_in(f.sess.as_deref(), "Runtime.evaluate", p).await.ok()?;
        let node = self.cdp.call_in(f.sess.as_deref(), "DOM.describeNode", json!({ "objectId": v["result"]["objectId"].as_str()? })).await.ok()?;
        node["node"]["frameId"].as_str().map(String::from)
    }

    /// Whether the element `expr` names keeps a closed shadow tree.
    async fn closed(&self, f: &Frame, expr: &str) -> bool {
        let mut p = json!({ "expression": script(&format!("return {expr};")), "returnByValue": false });
        if let Some(c) = f.ctx {
            p["contextId"] = json!(c);
        }
        let Ok(v) = self.cdp.call_in(f.sess.as_deref(), "Runtime.evaluate", p).await else { return false };
        let node = self.cdp.call_in(f.sess.as_deref(), "DOM.describeNode", json!({ "objectId": v["result"]["objectId"] })).await.unwrap_or_default();
        node["node"]["shadowRoots"].as_array().is_some_and(|r| r.iter().any(|r| r["shadowRootType"] == "closed"))
    }

    /// Hand the scripts what the browser itself finds at a point of `f`'s process, for `byNode()`.
    async fn pick(&self, f: &Frame, x: f64, y: f64) -> Option<()> {
        let sess = f.sess.as_deref();
        let at = self.cdp.call_in(sess, "DOM.getNodeForLocation", json!({ "x": x as i64, "y": y as i64 })).await.ok()?;
        let node = self.cdp.call_in(sess, "DOM.resolveNode", json!({ "backendNodeId": at["backendNodeId"], "executionContextId": f.ctx? })).await.ok()?;
        self.cdp.call_in(sess, "Runtime.callFunctionOn", json!({ "objectId": node["object"]["objectId"], "functionDeclaration": "function () { globalThis.mzHit = this; }" })).await.ok().map(|_| ())
    }

    /// The [`Spot`] of the element `expr` names in `f`.
    async fn spot(&self, f: &Frame, expr: &str) -> Option<Spot> {
        let mut p = json!({ "expression": script(&format!("return {expr};")), "returnByValue": false });
        if let Some(c) = f.ctx {
            p["contextId"] = json!(c);
        }
        let v = self.cdp.call_in(f.sess.as_deref(), "Runtime.evaluate", p).await.ok()?;
        let node = self.cdp.call_in(f.sess.as_deref(), "DOM.describeNode", json!({ "objectId": v["result"]["objectId"].as_str()? })).await.ok()?;
        let place = self.eval_frame(f, &script(&format!("return place({expr});"))).await.ok()?;
        Some(Spot { node: node["node"]["backendNodeId"].as_i64()?, place })
    }

    /// [`Facts`] of what a click at `point` lands on, or (`None`) of what has the keys, in whichever frame that is.
    async fn reached(&self, point: Option<(f64, f64)>) -> Option<(Value, Frame, String)> {
        let frames = self.frames().await;
        let mut f = self.apart(frames.first()?).await?;
        let expr = |f: &Frame, inner: bool| match point {
            Some((x, y)) => format!("{}({}, {})", if inner { "deep" } else { "byPoint" }, x - f.off.0, y - f.off.1),
            None => "focused()".into(),
        };
        // Frames inside frames, but not for ever.
        let mut unread = None;
        for _ in 0..8 {
            let Some(id) = self.frame_in(&f, &expr(&f, true)).await else { break };
            match frames.iter().find(|g| g.id == id) {
                Some(child) => f = self.apart(child).await?,
                None => {
                    unread = Some(self.address_of(&f, &id).await.filter(|u| !u.is_empty())?);
                    break;
                }
            }
        }
        let mut el = expr(&f, false);
        // A closed tree shows a script only its host; the browser itself says what is inside.
        let closed = unread.is_none() && self.closed(&f, &el).await;
        if closed && point.is_some() {
            let from = frames.iter().find(|g| g.sess == f.sess).map_or((0.0, 0.0), |g| g.off);
            let (x, y) = point?;
            self.pick(&f, x - from.0, y - from.1).await?;
            el = "byNode()".into();
        }
        let mut v = self.eval_frame(&f, &script(&format!("return facts({el});"))).await.ok().filter(|v| !v.is_null())?;
        if let Some(u) = unread {
            v["unread"] = json!(u);
        }
        v["closed"] = json!(closed && point.is_none());
        Some((v, f, el))
    }

    /// `f`, run in a script world of its own: a page that rewrites `elementFromPoint` isn't believed.
    async fn apart(&self, f: &Frame) -> Option<Frame> {
        let mut f = f.clone();
        if f.ctx.is_none() {
            let w = self.cdp.call_in(f.sess.as_deref(), "Page.createIsolatedWorld", json!({ "frameId": f.id, "worldName": "mz", "grantUniveralAccess": true })).await.ok()?;
            f.ctx = Some(w["executionContextId"].as_i64()?);
        }
        Some(f)
    }

    async fn facts(&self, point: Option<(f64, f64)>) -> Result<Facts, ()> {
        self.reached(point).await.and_then(|r| serde_json::from_value(r.0).ok()).ok_or(())
    }

    /// Judge `act` on what is at `point`, or (`None`) on what has the keys. `Err` when that can't be told.
    async fn judge(&self, act: Act, point: Option<(f64, f64)>) -> Result<Seen, ()> {
        let (v, frame, el) = self.reached(point).await.ok_or(())?;
        let facts: Facts = serde_json::from_value(v).map_err(|_| ())?;
        let page = self.where_().await.0;
        // Arrows and the like only move about in there.
        if !facts.unread.is_empty() {
            let card = (act != Act::Arrow).then(|| {
                let framed = Some(site(&facts.url, false)).filter(|f| *f != site(&page, false)).map(|f| format!(" (in a frame from {f})")).unwrap_or_default();
                format!("On {}{framed}: MultiZone can't read what this presses, inside a frame from {}", site(&page, true), site(&facts.unread, true))
            });
            let spot = if card.is_some() { Some(self.spot(&frame, &el).await.ok_or(())?) } else { None };
            return Ok(Seen { card, at: facts.unread, words: String::new(), spot });
        }
        if facts.closed && act != Act::Arrow {
            let spot = Some(self.spot(&frame, &el).await.ok_or(())?);
            return Ok(Seen { card: Some(format!("On {}: MultiZone can't read what this presses: the page keeps it closed", site(&page, true))), spot, ..Default::default() });
        }
        // Still a frame: the check didn't get through.
        if matches!(facts.tag.as_str(), "iframe" | "frame") {
            return Err(());
        }
        let words = said(Some(&facts.text).filter(|t| !t.is_empty()).unwrap_or(&facts.label));
        let card = classify(act, &facts).map(|kind| card(act, kind, &facts, &page));
        // Only a press that needs a yes pays for this.
        let spot = if card.is_some() { Some(self.spot(&frame, &el).await.ok_or(())?) } else { None };
        Ok(Seen { card, at: String::new(), words, spot })
    }

    /// The address a frame holds, when `frames` doesn't list it.
    async fn address_of(&self, parent: &Frame, id: &str) -> Option<String> {
        fn find<'a>(tree: &'a Value, id: &str) -> Option<&'a str> {
            if tree["frame"]["id"] == id {
                return tree["frame"]["url"].as_str();
            }
            tree["childFrames"].as_array()?.iter().find_map(|c| find(c, id))
        }
        let tree = self.cdp.call_in(parent.sess.as_deref(), "Page.getFrameTree", json!({})).await.ok()?;
        if let Some(url) = find(&tree["frameTree"], id) {
            return Some(url.to_string());
        }
        // Another site again: it has a process, and a target, of its own.
        let all = self.cdp.call("Target.getTargets", json!({ "filter": [{}] })).await.ok()?;
        all["targetInfos"].as_array()?.iter().find(|t| t["targetId"] == id)?["url"].as_str().map(String::from)
    }

    /// Judge a step before it runs. An element that isn't there, or can't be judged, approves nothing.
    async fn verdict(&mut self, tool: &str, args: &Value) -> Verdict {
        let mut v = Verdict::default();
        // The step itself will say so.
        if self.stuck(10).await {
            return v;
        }
        let target = match tool {
            "browser_click" if click_point(args).is_none() => Some(args.clone()),
            "browser_type" => typed_field(args),
            _ => None,
        };
        let point = match target {
            Some(t) => match self.locate(&t).await {
                Ok((x, y, _)) => Some((x, y)),
                Err(_) => return v,
            },
            None if tool == "browser_click" => click_point(args),
            None => None,
        };
        if let Some((x, y)) = point {
            if self.hover(x, y).await.is_err() {
                return v;
            }
        }
        // Refused by the step itself, so nothing to ask about.
        if tool == "browser_type" && point.is_some() && self.facts(point).await.is_ok_and(|f| is_button(&f)) {
            return v;
        }
        if point.is_some() {
            v.click = self.judge(Act::Click, point).await.unwrap_or_default();
        }
        let key = match tool {
            "browser_type" if args["enter"] == true => Some(Act::Enter),
            "browser_key" => args["key"].as_str().and_then(key_act),
            _ => None,
        };
        if let Some(act) = key {
            v.press = self.judge(act, point).await.unwrap_or_default();
        }
        v
    }

    /// Just before a press: it must still be what `approved` said (nothing, for an ordinary one).
    async fn hold_to(&self, act: Act, point: Option<(f64, f64)>, approved: &Seen, typed: bool) -> Result<(), String> {
        let same = |now: &Seen| now.at == approved.at && matches!((&approved.spot, &now.spot), (Some(a), Some(n)) if a.holds(n, typed));
        match self.judge(act, point).await {
            Ok(now) if now.card == approved.card && (now.card.is_none() || same(&now)) => Ok(()),
            Ok(now) => {
                let what = match (approved.words.as_str(), now.words.as_str()) {
                    (was, is) if !was.is_empty() && !is.is_empty() && was != is => format!(": what read “{was}” now reads “{is}”"),
                    (_, is) if !is.is_empty() => format!(": it reads “{is}”"),
                    _ => String::new(),
                };
                Err(format!("The page changed{what}, so nothing was pressed. Call browser_look, then decide the step again. If it keeps changing, the user can press it themselves: show them the browser with browser_show."))
            }
            Err(()) => Err("What is there couldn't be checked (the page changed, or it is inside a frame that can't be read), so nothing was pressed. Call browser_look, then try again.".into()),
        }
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
        let settled = async {
            while self.cdp.eval("document.readyState").await.ok().as_ref().and_then(Value::as_str) != Some("complete") {
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
        };
        let _ = tokio::time::timeout(Duration::from_secs(10), settled).await;
    }

    /// Does the page say nothing at all for this long: a script of its own never ends? Every question to it would wait its 30 s.
    async fn stuck(&self, wait: u64) -> bool {
        tokio::time::timeout(Duration::from_secs(wait), self.cdp.eval("1")).await.is_err()
    }

    /// Leave a stuck page: it holds its tab, so a new one takes its place.
    async fn new_tab(&mut self) -> Result<(), String> {
        let old = self.target_id.clone();
        // Its script goes on until its process ends, and it closes no sooner.
        let _ = self.cdp.tx.send(Message::text(json!({ "id": 0, "method": "Page.crash" }).to_string()));
        let made = self.cdp.call("Target.createTarget", json!({ "url": "about:blank" })).await?;
        self.switch_to(made["targetId"].as_str().unwrap_or("")).await?;
        self.known.push(self.target_id.clone());
        // Asked while its process is still ending, a tab may not hear it.
        for _ in 0..50 {
            let _ = self.cdp.call("Target.closeTarget", json!({ "targetId": old })).await;
            if !page_targets(self.port).await.iter().any(|t| t.id == old) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Ok(())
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

    /// The mouse over the spot: a page may change what it says on hover, so it is judged from here.
    async fn hover(&self, x: f64, y: f64) -> Result<(), String> {
        self.mouse("mouseMoved", x, y, json!({ "button": "none" })).await
    }

    pub async fn click_at(&self, x: f64, y: f64) -> Result<(), String> {
        self.hover(x, y).await?;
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
        // No `nativeVirtualKeyCode`: that is the system's own numbering, where 40 is not the down arrow.
        let mut down = json!({ "type": "keyDown", "key": k, "code": code, "windowsVirtualKeyCode": vk });
        if !text.is_empty() {
            down["text"] = json!(text);
        }
        self.cdp.input("Input.dispatchKeyEvent", down).await?;
        self.cdp.input("Input.dispatchKeyEvent", json!({ "type": "keyUp", "key": k, "code": code, "windowsVirtualKeyCode": vk })).await?;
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
            "const el = {}; if (!el) return null; el.scrollIntoView({{block: 'center', inline: 'center', behavior: 'instant'}}); return (async () => {{ let r = el.getBoundingClientRect(); for (let i = 0; i < 40; i++) {{ await new Promise(done => setTimeout(done, 30)); const n = el.getBoundingClientRect(); const still = n.top === r.top && n.left === r.left; r = n; if (still) break; }} return [r.left + r.width / 2, r.top + r.height / 2, label(el)]; }})();",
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

const STUCK: &str = "The page does not answer: a script on it may be stuck. Wait a little and look again, or go on with browser_open.";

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
    let mut found = get(chat_id).await;
    if let Some(h) = found.as_ref().filter(|h| tool == "browser_open" && ![&h.hands.taken, &h.hands.shown].into_iter().any(Hands::on)) {
        // It crashed, or we lost it: opening a page starts a new one.
        let mut s = h.inner.lock().await;
        if s.cdp.tx.is_closed() || s.gone().await {
            drop(s);
            close(chat_id).await;
            found = None;
        }
    }
    let h = match found {
        Some(h) => h,
        None if tool == "browser_open" => ensure(db, chat_id, env.keep_zone).await?,
        None if tool == "browser_close" => return Ok((json!({ "closed": false, "profile_deleted": false }), None)),
        None => return Err(none()),
    };
    if tool == "browser_show" {
        return show(chat_id, args["reason"].as_str()).await.map(|v| (v, None));
    }
    // Closed while this step waited its turn.
    let closed = || async { !get(chat_id).await.is_some_and(|now| Arc::ptr_eq(&now, &h)) };
    let waited = Instant::now();
    let mut s = loop {
        while Hands::on(&h.hands.taken) {
            if closed().await {
                return Err(none());
            }
            if waited.elapsed() > TAKEOVER_WAIT {
                return Err("The user has taken over the browser and has not handed it back. Tell them what you were about to do and stop here.".into());
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        let s = h.inner.lock().await;
        if closed().await {
            return Err(none());
        }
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
    let approved = s.judged.remove(&step_key(tool, args)).unwrap_or_default();
    // What a page asks as it opens ("Are you over 18?") answers no press.
    *s.cdp.yes.lock().unwrap() = if tool == "browser_open" { Yes::All } else { approved.yes.clone() };
    let _one = OneStep(s.cdp.yes.clone());
    let mut out = json!({});
    let mut image = None;
    let begun0 = s.dl.begun.load(Ordering::SeqCst);
    // Opening a page or changing tab is the way out of one.
    if !matches!(tool, "browser_open" | "browser_tabs") && s.stuck(10).await {
        return Err(STUCK.into());
    }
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
            // Nothing the agent writes itself: not `javascript:`, not a `data:` page.
            if !url.eq_ignore_ascii_case("about:blank") && !reqwest::Url::parse(&url).is_ok_and(|u| matches!(u.scheme(), "http" | "https" | "file")) {
                return Err(format!("browser_open opens web pages (http, https), files and about:blank, not {url}"));
            }
            if s.stuck(5).await {
                s.new_tab().await?;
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
            // Cut in the page: a very long one is more than the connection takes in one message.
            let read = format!("(document.body ? document.body.innerText : '').slice(0, {})", max * 2 + 2);
            for (i, f) in s.frames().await.iter().enumerate() {
                if let Ok(Value::String(t)) = s.eval_frame(f, &read).await {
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
            let (x, y, label) = match click_point(args) {
                Some((x, y)) => {
                    s.focus = None;
                    (x, y, String::new())
                }
                _ => s.locate(args).await?,
            };
            s.hover(x, y).await?;
            s.hold_to(Act::Click, Some((x, y)), &approved.click, false).await?;
            s.click_at(x, y).await?;
            s.wait_settled().await;
            out = json!({ "clicked": label });
        }
        "browser_type" => {
            let text = args["text"].as_str().ok_or("browser_type needs `text`")?;
            if let Some(target) = typed_field(args) {
                let (x, y, _) = s.locate(&target).await?;
                s.hover(x, y).await?;
                if s.facts(Some((x, y))).await.is_ok_and(|f| is_button(&f)) {
                    return Err("That is a button or a link, not a field, so nothing was typed or pressed. Press it with browser_click.".into());
                }
                s.hold_to(Act::Click, Some((x, y)), &approved.click, false).await?;
                s.click_at(x, y).await?;
            }
            let ff = s.focus_frame().await;
            if args["clear"] != false {
                s.eval_frame(&ff, "(() => { const el = document.activeElement; if (el && 'value' in el) { el.value = ''; el.dispatchEvent(new Event('input', {bubbles: true})); } else if (el && el.isContentEditable) { el.textContent = ''; } })()").await?;
            }
            s.insert_text(text).await?;
            if args["enter"] == true {
                s.hold_to(Act::Enter, None, &approved.press, true).await.map_err(|e| format!("{e} The text is already typed."))?;
                s.key("Enter").await?;
                s.wait_settled().await;
            }
            out = json!({ "typed": if s.eval_frame(&ff, "document.activeElement && document.activeElement.type === 'password'").await.ok() == Some(Value::Bool(true)) { "(a password)".to_string() } else { text.chars().take(80).collect() } });
        }
        "browser_key" => {
            let key = args["key"].as_str().ok_or("browser_key needs `key`")?;
            if let Some(act) = key_act(key) {
                s.hold_to(act, None, &approved.press, false).await?;
            }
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
                    let leaf = Path::new(name).file_name().unwrap_or_default().to_string_lossy();
                    let leaf = &*crate::util::names::plain(&leaf);
                    let dir = s.profile.join("mz-uploads").join(i.to_string());
                    let _ = std::fs::remove_dir_all(&dir);
                    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                    std::fs::copy(path, dir.join(leaf)).map_err(|e| e.to_string())?;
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
    // What was done, without what was read.
    let did = |note: &str| {
        let mut kept = json!({ "note": note });
        for k in ["clicked", "typed", "uploaded"] {
            if let Some(v) = out.get(k) {
                kept[k] = v.clone();
            }
        }
        kept
    };
    // The user took it while this step ran: what is on the page from here on is theirs, so nothing of it is kept or sent.
    if Hands::on(&h.hands.taken) {
        drop(s);
        changed(chat_id);
        let note = "The user took over the browser during this step, so what it read is left out. Your next browser step waits until they hand back; look again then.";
        return Ok((did(note), None));
    }
    if s.stuck(10).await {
        drop(s);
        changed(chat_id);
        return Ok((did(STUCK), None));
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
    {
        let mut s = h.inner.lock().await;
        let said = s.cdp.dialog.lock().unwrap().take();
        match said {
            Some((true, d)) => {
                obj.insert("dialog".into(), json!(format!("The page showed a dialog and it was accepted: {d}")));
            }
            Some((false, q)) => {
                obj.insert("dialog".into(), json!(format!("The page asked “{q}” and was told no, because only the user can say yes to that. If it is what they want, do the step that brought it up again, in the same words: they are asked then.")));
                s.asked = Some((step_key(tool, args), q));
            }
            None => {}
        }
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
    let mut stuck = false;
    let (url, title, tabs) = if theirs {
        s.snap.front()
    } else {
        s.follow_tabs().await;
        stuck = s.stuck(3).await;
        let tabs = s.tabs().await;
        let (url, title) = match tabs.iter().find(|t| stuck && t.id == s.target_id) {
            Some(t) => (t.url.clone(), t.title.clone()),
            None if stuck => Default::default(),
            None => s.where_().await,
        };
        (url, title, tabs.len())
    };
    let image = if with_image && !theirs && !stuck {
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
    // Last, after the checks: on Windows the real path starts with `\\?\`, which Chrome may refuse.
    Ok(crate::grants::strip_verbatim(&real))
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
    }).or_else(|| crate::tools::outputs::within(&p).then(|| format!("{} is a chat's saved output: `read` opens this chat's own", p.display())))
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

    const PAGE: &str = r##"<!doctype html><meta charset=utf-8><style>*{margin:4px}iframe{width:240px;height:60px}</style>
<script>window.hits=[];const hit=(n)=>{hits.push(n);return false}</script>
<form method=post action=/done onsubmit="return hit('post')"><button id=b>Continue</button><input type=checkbox id=c><label id=lab for=b>Next step</label></form>
<form method=post action=/done id=sf onsubmit="return hit('select')"><select id=s name=n onchange="this.form.requestSubmit()"><option>a<option>b</select></form>
<form method=get action=/done onsubmit="return hit('formmethod')"><button id=fm formmethod=post>Continue</button></form>
<a id=buy href="#" onclick="return hit('buy')">Buy now</a> <a id=del href="#" onclick="return hit('delete')">Delete account</a>
<div id=send style="cursor:pointer;width:80px" onclick="hit('send')">Send</div>
<input type=button id=order name=commit value="Place order" onclick="hit('order')">
<div id=host></div><script>const r=host.attachShadow({mode:'open'});r.innerHTML='<button>Pay now</button>';r.querySelector('button').onclick=()=>hit('shadow')</script>
<br><iframe id=same src="/frame"></iframe><iframe id=cross></iframe><script>cross.src=location.href.replace('127.0.0.1','localhost').replace('/page','/frame')</script>
<br><a id=o1 href="#">Next page</a> <a id=o2 href="#">Sign in</a> <a id=o3 href="#">Checkout</a> <a id=o4 href="#">How to send money abroad</a>
<button id=o5>Accept all cookies</button> <a id=o6 href="/guides">Buy guides</a> <div id=o7 style="width:200px">Send us your thoughts some day</div>
<form action=/done onsubmit="return hit('search')"><input id=q name=q><button id=go>Search</button></form>
"##;
    const FRAME: &str = r##"<!doctype html><script>window.hits=[]</script><button style="width:120px;height:30px" onclick="hits.push('framed')">Pay now</button>"##;

    async fn serve() -> u16 {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut c, _)) = l.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = c.read(&mut buf).await.unwrap_or(0);
                    let body = if buf[..n].starts_with(b"GET /odd") { ODD } else if buf[..n].starts_with(b"GET /frame") { FRAME } else if buf[..n].starts_with(b"GET /more") { MORE } else if buf[..n].starts_with(b"GET /last") { LAST } else if buf[..n].starts_with(b"GET /nest") { NEST } else if buf[..n].starts_with(b"GET /inner") { INNER } else if buf[..n].starts_with(b"GET /list") { LIST } else if buf[..n].starts_with(b"GET /hover") { HOVER } else if buf[..n].starts_with(b"GET /smooth") { SMOOTH } else if buf[..n].starts_with(b"GET /deep") { DEEP } else if buf[..n].starts_with(b"GET /twice") { TWICE } else if buf[..n].starts_with(b"GET /loop") { "<script>while (true);</script>" } else { PAGE };
                    // A server can't send the page on to a script either.
                    if buf[..n].starts_with(b"GET /redirect") {
                        let _ = c.write_all(b"HTTP/1.1 302 Found\r\nlocation: javascript:window.hits.push('address')\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").await;
                        return;
                    }
                    let _ = c.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
                });
            }
        });
        port
    }

    /// The Chromium the browser checks use, never the user's own browser. Without it the test says so and passes.
    fn test_browser() -> Option<PathBuf> {
        let p = std::env::var_os("MZ_TEST_CHROMIUM").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("Library/Caches/ms-playwright/chromium-1148/chrome-mac/Chromium.app/Contents/MacOS/Chromium"));
        p.is_file().then_some(p)
    }

    #[tokio::test]
    async fn every_way_of_pressing_asks_first_and_ordinary_browsing_does_not() {
        let Some(exe) = test_browser() else { return eprintln!("skipped: no test Chromium") };
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', ?1)").bind(json!({ "browserPath": exe }).to_string()).execute(&db).await.unwrap();
        let port = serve().await;
        let chat = "press-test";
        let env = Env { vision: false, project_dir: None, keep_zone: None };
        let page = format!("http://127.0.0.1:{port}/page");
        let open = || async { act(&db, chat, "browser_open", &json!({ "url": page }), &env).await.unwrap() };
        let js = |code: String| async move { get(chat).await.unwrap().inner.lock().await.cdp.eval(&code).await.unwrap() };
        // The middle of an element, `inner` pixels into it for a frame's button.
        let at = |id: &'static str, frame: bool| async move {
            let code = format!("(()=>{{const e=document.getElementById('{id}')||null;e.scrollIntoView({{block:'center'}});const r=e.getBoundingClientRect();return {}}})()", if frame { "[r.left+50,r.top+20]" } else { "[r.left+r.width/2,r.top+r.height/2]" });
            let v = js(code).await;
            (v[0].as_f64().unwrap(), v[1].as_f64().unwrap())
        };
        let mut wrong: Vec<String> = vec![];
        // (name, element, how: "key:X" on the focused element, "xy" a click on it, "xy-field" with a stray label, "frame" x/y in a frame, "frame-enter"; what the page records when pressed)
        let risky: &[(&str, &str, &str, &str)] = &[
            ("Space on a button", "b", "key:Space", "post"),
            ("Enter on a button", "b", "key:Enter", "post"),
            ("Return, Enter's other name", "b", "key:Return", "post"),
            ("Enter on a checkbox in a form", "c", "key:Enter", "post"),
            ("a label that presses a button", "lab", "xy", "post"),
            ("a button that posts a GET form", "fm", "xy", "formmethod"),
            ("x/y with a stray field name", "b", "xy-field", "post"),
            // (macOS opens the list instead of changing it, so nothing is recorded here.)
            ("a select that sends on change", "s", "key:ArrowDown", ""),
            ("a Buy now link", "buy", "xy", "buy"),
            ("Enter on a Buy now link", "buy", "key:Enter", "buy"),
            ("a Delete account link", "del", "xy", "delete"),
            ("a clickable Send", "send", "xy", "send"),
            ("an input button's words", "order", "xy", "order"),
            ("a button in a shadow tree", "host", "frame", "shadow"),
            ("x/y in a frame", "same", "frame", "framed"),
            ("x/y in another site's frame", "cross", "frame", "framed"),
            ("Enter on a button in a frame", "same", "frame-enter", "framed"),
        ];
        for &(name, id, how, record) in risky {
            open().await;
            tokio::time::sleep(Duration::from_millis(300)).await;
            let (tool, args) = match how {
                "xy" | "frame" | "xy-field" => {
                    let (x, y) = at(id, how == "frame").await;
                    ("browser_click", if how == "xy-field" { json!({ "x": x, "y": y, "field": "Next page" }) } else { json!({ "x": x, "y": y }) })
                }
                "frame-enter" => {
                    // A click focuses the button, then the key is what is judged.
                    let (x, y) = at(id, true).await;
                    submit_check(chat, "browser_click", &json!({ "x": x, "y": y }).to_string()).await;
                    act(&db, chat, "browser_click", &json!({ "x": x, "y": y }), &env).await.unwrap();
                    ("browser_key", json!({ "key": "Enter" }))
                }
                key => {
                    js(format!("document.getElementById('{id}').focus()")).await;
                    ("browser_key", json!({ "key": &key[4..] }))
                }
            };
            let asked = submit_check(chat, tool, &args.to_string()).await;
            if asked.as_ref().is_none_or(|a| !a.contains("127.0.0.1") && !a.contains("localhost")) {
                wrong.push(format!("no card for {name}: {asked:?}"));
            }
            // It is a real press: the page records it.
            act(&db, chat, tool, &args, &env).await.unwrap();
            let h = get(chat).await.unwrap();
            let s = h.inner.lock().await;
            let mut hits = String::new();
            // A same-site frame's own list is out of reach of the isolated world we look from.
            hits += s.cdp.eval("document.getElementById('same').contentWindow.hits?.join() || ''").await.unwrap().as_str().unwrap_or("");
            for f in s.frames().await {
                hits += s.eval_frame(&f, "(window.hits||[]).join()").await.ok().and_then(|v| v.as_str().map(String::from)).as_deref().unwrap_or("");
            }
            if !hits.contains(record) {
                wrong.push(format!("{name} pressed nothing: {hits:?}"));
            }
        }
        open().await;
        for (id, how) in [("o1", "xy"), ("o2", "xy"), ("o3", "xy"), ("o4", "xy"), ("o5", "xy"), ("o6", "xy"), ("o7", "xy"), ("q", "key:Enter"), ("go", "xy"), ("go", "key:Space"), ("o1", "key:Enter"), ("q", "key:Space"), ("c", "xy"), ("s", "xy")] {
            let args = if how == "xy" {
                let (x, y) = at(id, false).await;
                json!({ "x": x, "y": y })
            } else {
                js(format!("document.getElementById('{id}').focus()")).await;
                json!({ "key": &how[4..] })
            };
            let asked = submit_check(chat, if how == "xy" { "browser_click" } else { "browser_key" }, &args.to_string()).await;
            if asked.is_some() {
                wrong.push(format!("asked for ordinary {id} {how}: {asked:?}"));
            }
        }
        // Typing in a search box and pressing Enter, by either way the agent can.
        for args in [json!({ "field": "q", "text": "boots", "enter": true }), json!({ "text": "boots", "enter": true })] {
            open().await;
            js("document.getElementById('q').focus()".into()).await;
            if let Some(asked) = submit_check(chat, "browser_type", &args.to_string()).await {
                wrong.push(format!("asked for a search {args}: {asked}"));
            }
            act(&db, chat, "browser_type", &args, &env).await.unwrap();
            if !js("location.search".into()).await.as_str().is_some_and(|q| q.contains("boots")) && !js("(window.hits||[]).join()".into()).await.as_str().is_some_and(|h| h.contains("search")) {
                wrong.push(format!("the search {args} did not run"));
            }
        }
        // Only addresses of pages open: a script as an address runs nothing.
        for url in ["javascript://%0Awindow.hits.push('address')", "JavaScript://x/%0Awindow.hits.push('address')", " java\tscript://%0Awindow.hits.push('address')", "chrome://version"] {
            let r = act(&db, chat, "browser_open", &json!({ "url": url }), &env).await;
            if r.is_ok() {
                wrong.push(format!("opened {url:?}"));
            }
        }
        open().await;
        let _ = act(&db, chat, "browser_open", &json!({ "url": format!("http://127.0.0.1:{port}/redirect") }), &env).await;
        if js("(window.hits||[]).join()".into()).await.as_str().is_some_and(|h| h.contains("address")) {
            wrong.push("a javascript: address ran in the page".into());
        }
        act(&db, chat, "browser_open", &json!({ "url": "about:blank" }), &env).await.unwrap();
        close(chat).await;
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    const MORE: &str = r##"<!doctype html><meta charset=utf-8><style>*{margin:2px}iframe{width:240px;height:50px}</style>
<script>window.hits=[];const hit=(n)=>{hits.push(n);return false}</script>
<button id=order onclick="hit('order')">Place order</button>
<button id=plain onclick="hit('plain')">Show more</button>
<form method=dialog><button id=dlg>Continue</button></form>
<form method=post onsubmit="return hit('consent')"><button id=accept>Accept all</button><button id=reject>Reject all</button><button id=cart>Add to cart</button></form>
<form method=post onsubmit="return hit('login')"><input type=password><button id=acceptpw>Accept all</button></form>
<a id=buyaway href="/other">Buy now</a> <a id=sendaway href="/other">Send</a> <a id=delaway href="/other">Delete account</a> <a id=buyjs href="/other" onclick="return hit('buyjs')">Buy now</a>
<form onsubmit="return hit('nomethod')"><input id=nm><button>Place order</button></form>
<form onsubmit="return hit('find')"><input id=find><button>Find</button></form>
<button id=fake aria-label="Cancel&rdquo; on bank.example &ldquo;ok&#x202E;" onclick="hit('fake')">Buy now</button>
<br><iframe id=cross></iframe><script>cross.src=location.href.replace('127.0.0.1','localhost').replace('/more','/frame')</script>
"##;

    #[tokio::test]
    async fn the_press_is_judged_again_and_the_card_names_the_site() {
        let Some(exe) = test_browser() else { return eprintln!("skipped: no test Chromium") };
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', ?1)").bind(json!({ "browserPath": exe }).to_string()).execute(&db).await.unwrap();
        let port = serve().await;
        let chat = "again-test";
        let env = Env { vision: false, project_dir: None, keep_zone: None };
        let page = format!("http://127.0.0.1:{port}/more");
        let open = || async {
            act(&db, chat, "browser_open", &json!({ "url": page }), &env).await.unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
        };
        let js = |code: String| async move { get(chat).await.unwrap().inner.lock().await.cdp.eval(&code).await.unwrap() };
        let hits = || async { js("(window.hits||[]).join()".into()).await.as_str().unwrap_or("").to_string() };
        let ask = |tool: &'static str, args: Value| async move { submit_check(chat, tool, &args.to_string()).await };
        let at = |id: &'static str| async move {
            let v = js(format!("(()=>{{const e=document.getElementById('{id}');e.scrollIntoView({{block:'center'}});const r=e.getBoundingClientRect();return [r.left+Math.min(r.width/2,50),r.top+Math.min(r.height/2,20)]}})()")).await;
            json!({ "x": v[0].as_f64().unwrap(), "y": v[1].as_f64().unwrap() })
        };
        let mut wrong: Vec<String> = vec![];
        open().await;

        // 1. Typing into something clicks it first.
        if act(&db, chat, "browser_type", &json!({ "field": "Place order", "text": "x" }), &env).await.is_ok() {
            wrong.push("1: browser_type pressed Place order".into());
        }

        // 4. What shouldn't ask, and what still should.
        for id in ["dlg", "accept", "reject", "cart", "buyaway", "sendaway"] {
            let xy = at(id).await;
            if let Some(a) = ask("browser_click", xy).await {
                wrong.push(format!("4: asked for {id}: {a}"));
            }
        }
        for id in ["acceptpw", "delaway", "buyjs"] {
            let xy = at(id).await;
            if ask("browser_click", xy).await.is_none() {
                wrong.push(format!("4: no card for {id}"));
            }
        }

        // 5. Enter in a form with no method goes by its button's words.
        for (id, asks) in [("nm", true), ("find", false)] {
            js(format!("document.getElementById('{id}').focus()")).await;
            let a = ask("browser_key", json!({ "key": "Enter" })).await;
            if a.is_some() != asks {
                wrong.push(format!("5: Enter in {id}: {a:?}"));
            }
        }

        // 6. The site first, both names, no quote marks of the page's own.
        let xy = at("fake").await;
        let a = ask("browser_click", xy).await.unwrap_or_default();
        if !a.starts_with(&format!("On 127.0.0.1:{port}")) || !a.contains("“Buy now”") || !a.contains("Cancel on bank.example ok") || a.matches(['“', '”']).count() != 4 || a.contains('\u{202e}') {
            wrong.push(format!("6: card: {a}"));
        }
        let xy = at("cross").await;
        let a = ask("browser_click", xy).await.unwrap_or_default();
        if !a.starts_with("On 127.0.0.1") || !a.contains("in a frame from localhost") {
            wrong.push(format!("6: frame card: {a}"));
        }

        // 3. The page changes between the yes and the press: (what, the call, the change).
        for (name, args, change) in [
            ("an ordinary button that became Pay", json!({ "text": "Show more" }), "plain.setAttribute('aria-label','Show more');plain.textContent='Pay now'"),
            ("an approved button that says something else", json!({ "text": "Place order" }), "order.setAttribute('aria-label','Place order');order.textContent='Delete account'"),
            ("a button that was not there yet", json!({ "text": "Send it" }), "plain.textContent='Send it'"),
        ] {
            open().await;
            ask("browser_click", args.clone()).await;
            js(change.into()).await;
            let r = act(&db, chat, "browser_click", &args, &env).await;
            if r.as_ref().err().is_none_or(|e| !e.contains("page changed")) || !hits().await.is_empty() {
                wrong.push(format!("3: {name} was pressed: {:?} {:?}", r.map(|r| r.0), hits().await));
            }
        }
        let order = json!({ "text": "Place order" });
        // Never asked about at all: not pressed.
        open().await;
        if act(&db, chat, "browser_click", &order, &env).await.is_ok() || !hits().await.is_empty() {
            wrong.push("3: pressed Place order with nothing approved".into());
        }
        // Approved and unchanged: pressed.
        open().await;
        ask("browser_click", order.clone()).await;
        if let Err(e) = act(&db, chat, "browser_click", &order, &env).await {
            wrong.push(format!("3: the approved press failed: {e}"));
        }
        // A page busy with its own scripts still works.
        open().await;
        js("setTimeout(()=>{const t=Date.now();while(Date.now()-t<2500);},0)".into()).await;
        let more = json!({ "text": "Show more" });
        ask("browser_click", more.clone()).await;
        if let Err(e) = act(&db, chat, "browser_click", &more, &env).await {
            wrong.push(format!("3: a slow page: {e}"));
        }
        if !hits().await.contains("plain") {
            wrong.push("3: a slow page's button was not pressed".into());
        }

        // 7. A page that lies about what is at a point is not believed.
        open().await;
        let xy = at("order").await;
        js("document.elementFromPoint = () => document.getElementById('plain')".into()).await;
        if ask("browser_click", xy).await.is_none() {
            wrong.push("7: the page's own elementFromPoint hid Place order".into());
        }

        // 2. No page of the agent's own making.
        for url in ["data:text/html,<form method=post></form>", "DATA:text/html,x", "about:srcdoc"] {
            if act(&db, chat, "browser_open", &json!({ "url": url }), &env).await.is_ok() {
                wrong.push(format!("2: opened {url}"));
            }
        }
        close(chat).await;
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    const ODD: &str = r##"<!doctype html><meta charset=utf-8><style>*{margin:2px}#drawn::before{content:'Buy now'}x-buy{display:block;width:200px;height:40px}</style>
<script>window.hits=[];const hit=(n)=>{hits.push(n);return false}</script>
<x-buy id=shut></x-buy><script>{const r=shut.attachShadow({mode:'closed'});r.innerHTML='<button style="width:180px;height:34px">Buy now</button>';r.querySelector('button').onclick=()=>hit('shut')}</script>
<x-buy id=words></x-buy><script>words.attachShadow({mode:'closed'}).innerHTML='<p>Only words</p>'</script>
<a id=photo href="#" onclick="return hit('photo')">Delete this photo</a> <div id=mail role=menuitem onclick="hit('mail')">Delete message</div> <a id=news href="/news">Delete culture is over</a>
<button id=drawn onclick="hit('drawn')"></button>
<button id=long onclick="hit('long')">By pressing this you agree with the terms and with the privacy notice of the shop, of its many partners and of theirs, all of them. Buy now</button>
<div><div id=box contenteditable=true aria-label="Message" style="width:300px;height:30px"></div><button aria-label="Send">&#10148;</button></div>
<form onsubmit="return false"><textarea id=area></textarea><button>Post comment</button></form>
<form id=f method=post action="/small" onsubmit="return hit('form')"><button id=conf>Confirm</button></form>
<div role=dialog>We use cookies. <button id=choices onclick="hit('choices')">Confirm my choices</button><form method=post onsubmit="return hit('ck')"><button id=ckok>Accept</button><button id=ckno>Reject non-essential</button></form></div>
<form method=post onsubmit="return hit('order')">12 cookies, $9<input name=addr><button id=eat>Confirm my selection</button></form>
<form method=post onsubmit="return hit('q')"><input type=search name=q><button id=find aria-label="Search">&#128269;</button></form>
<button id=bin aria-label="Photo 3" onclick="if(confirm('Delete photo 3 for ever?'))hit('gone');else alert('Kept.')">x</button>
"##;

    #[tokio::test]
    async fn odd_buttons_ask_cookie_banners_do_not_and_a_pages_own_question_is_the_users() {
        let Some(exe) = test_browser() else { return eprintln!("skipped: no test Chromium") };
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', ?1)").bind(json!({ "browserPath": exe }).to_string()).execute(&db).await.unwrap();
        let port = serve().await;
        let chat = "odd-test";
        let env = Env { vision: false, project_dir: None, keep_zone: None };
        act(&db, chat, "browser_open", &json!({ "url": format!("http://127.0.0.1:{port}/odd") }), &env).await.unwrap();
        let js = |code: String| async move { get(chat).await.unwrap().inner.lock().await.cdp.eval(&code).await.unwrap() };
        let at = |id: &'static str| async move {
            let v = js(format!("(()=>{{const e=document.getElementById('{id}');e.scrollIntoView({{block:'center'}});const r=e.getBoundingClientRect();return [r.left+Math.min(r.width/2,50),r.top+Math.min(r.height/2,20)]}})()")).await;
            json!({ "x": v[0].as_f64().unwrap(), "y": v[1].as_f64().unwrap() })
        };
        let mut wrong: Vec<String> = vec![];
        for (id, asks) in [("shut", true), ("words", false), ("photo", true), ("mail", true), ("news", false), ("drawn", true), ("long", true), ("conf", true), ("choices", false), ("ckok", false), ("ckno", false), ("eat", true), ("find", false), ("bin", false)] {
            let xy = at(id).await;
            let a = submit_check(chat, "browser_click", &xy.to_string()).await;
            if a.is_some() != asks {
                wrong.push(format!("{id}: {a:?}"));
            }
        }
        // Enter in a chat box with a Send beside it, and in a comment a script sends.
        for id in ["box", "area"] {
            js(format!("document.getElementById('{id}').focus()")).await;
            if submit_check(chat, "browser_key", &json!({ "key": "Enter" }).to_string()).await.is_none() {
                wrong.push(format!("Enter in {id} sent it unasked"));
            }
        }
        let hits = || async { js("(window.hits||[]).join()".into()).await.as_str().unwrap_or("").to_string() };
        // Approved inside the closed tree: pressed there.
        let xy = at("shut").await;
        submit_check(chat, "browser_click", &xy.to_string()).await;
        if let Err(e) = act(&db, chat, "browser_click", &xy, &env).await {
            wrong.push(format!("shut: {e}"));
        }
        if hits().await != "shut" {
            wrong.push(format!("shut was not pressed: {}", hits().await));
        }
        // A form that would now go somewhere else is not what was approved.
        let conf = json!({ "text": "Confirm" });
        submit_check(chat, "browser_click", &conf.to_string()).await;
        js("f.setAttribute('action','/big')".into()).await;
        if act(&db, chat, "browser_click", &conf, &env).await.is_ok() || hits().await != "shut" {
            wrong.push("a form sent somewhere else on the old yes".into());
        }
        // The page's own question: no, until the user has been asked it.
        let bin = json!({ "text": "Photo 3" });
        let click = || async {
            let card = submit_check(chat, "browser_click", &bin.to_string()).await;
            (card, act(&db, chat, "browser_click", &bin, &env).await.unwrap().0["dialog"].to_string(), hits().await)
        };
        let first = click().await;
        if first.0.is_some() || !first.1.contains("told no") || !first.1.contains("Delete photo 3 for ever?") || first.2 != "shut" {
            wrong.push(format!("the page's question, first: {first:?}"));
        }
        let second = click().await;
        if !second.0.as_ref().is_some_and(|c| c.contains("Delete photo 3 for ever?")) || !second.2.contains("gone") {
            wrong.push(format!("the page's question, asked: {second:?}"));
        }
        let third = click().await;
        if third.0.is_some() || !third.1.contains("told no") || third.2 != second.2 {
            wrong.push(format!("one yes counted twice: {third:?}"));
        }
        close(chat).await;
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    #[test]
    fn a_long_label_is_cut_where_you_can_see_it() {
        assert_eq!(clean("  Pay \u{202e}“now”\n"), "Pay now");
        let cut = clean(&"word ".repeat(30));
        assert!(cut.chars().count() == 60 && cut.ends_with('…'), "{cut}");
    }

    const NEST: &str = r##"<!doctype html><style>body{margin:0}iframe{border:0;width:230px;height:46px}</style>
<iframe src="/inner"></iframe><script>addEventListener('message',e=>{if(e.data==='swap')document.querySelector('iframe').src='/inner?2'})</script>"##;
    const INNER: &str = r##"<!doctype html><style>body{margin:0}</style><button style="width:120px;height:30px" onclick="top.postMessage('nested','*')">Pay now</button>"##;
    const LAST: &str = r##"<!doctype html><meta charset=utf-8><style>*{margin:2px}iframe{width:240px;height:50px}</style>
<script>window.hits=[];const hit=(n)=>{hits.push(n);return false};addEventListener('message',e=>hits.push(e.data))</script>
<form method=post onsubmit="return hit('blank')"><input type=submit id=blank value=""></form>
<button id=order onclick="hit('order')">Place order</button>
<a id=paym href="/other" data-method="post">Pay</a> <a id=turbo href="/other" data-turbo-method="delete">Send</a>
<form method=get onsubmit="return hit('gf')"><input id=gf><button formmethod=post>Continue</button></form>
<form method=post onsubmit="return hit('late')"><input id=late aria-label=Note oninput="this.setAttribute('aria-label','Order note')"><button>Continue</button></form>
<form method=post onsubmit="return hit('search')"><input id=ps><button id=psb>Search</button></form>
<form method=post onsubmit="return hit('find')"><input id=pf><button id=pfb>Find</button></form>
<br><iframe id=nest></iframe><script>nest.src=location.href.replace('127.0.0.1','localhost').replace('/last','/nest')</script>
"##;

    #[tokio::test]
    async fn unreadable_frames_ask_and_one_yes_is_one_press() {
        let Some(exe) = test_browser() else { return eprintln!("skipped: no test Chromium") };
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', ?1)").bind(json!({ "browserPath": exe }).to_string()).execute(&db).await.unwrap();
        let port = serve().await;
        let chat = "last-test";
        let env = Env { vision: false, project_dir: None, keep_zone: None };
        let page = format!("http://127.0.0.1:{port}/last");
        let open = || async {
            act(&db, chat, "browser_open", &json!({ "url": page }), &env).await.unwrap();
            tokio::time::sleep(Duration::from_millis(700)).await;
        };
        let js = |code: String| async move { get(chat).await.unwrap().inner.lock().await.cdp.eval(&code).await.unwrap() };
        let hits = || async { js("(window.hits||[]).join()".into()).await.as_str().unwrap_or("").to_string() };
        let ask = |tool: &'static str, args: Value| async move { submit_check(chat, tool, &args.to_string()).await };
        let at = |id: &'static str| async move {
            let v = js(format!("(()=>{{const e=document.getElementById('{id}');e.scrollIntoView({{block:'center'}});const r=e.getBoundingClientRect();return [r.left+Math.min(r.width/2,40),r.top+Math.min(r.height/2,16)]}})()")).await;
            json!({ "x": v[0].as_f64().unwrap(), "y": v[1].as_f64().unwrap() })
        };
        let mut wrong: Vec<String> = vec![];
        open().await;

        // 1, 4: a button with no words; "Pay" and "Send" links a script turns into something else.
        for id in ["blank", "paym", "turbo"] {
            let xy = at(id).await;
            if ask("browser_click", xy).await.is_none() {
                wrong.push(format!("1/4: no card for {id}"));
            }
        }
        // 5: the form's own button says POST.
        js("document.getElementById('gf').focus()".into()).await;
        if ask("browser_key", json!({ "key": "Enter" })).await.is_none() {
            wrong.push("5: no card for Enter where the button posts".into());
        }
        // 7: searching by POST.
        for (field, button) in [("ps", "psb"), ("pf", "pfb")] {
            let xy = at(button).await;
            if let Some(a) = ask("browser_click", xy).await {
                wrong.push(format!("7: asked for {button}: {a}"));
            }
            js(format!("document.getElementById('{field}').focus()")).await;
            if let Some(a) = ask("browser_key", json!({ "key": "Enter" })).await {
                wrong.push(format!("7: asked for Enter in {field}: {a}"));
            }
        }
        // 3: nothing types into a button.
        for args in [json!({ "field": "Place order", "text": "x", "enter": true }), json!({ "field": "Place order", "text": "x" })] {
            open().await;
            if let Some(a) = ask("browser_type", args.clone()).await {
                wrong.push(format!("3: asked: {a}"));
            }
            let r = act(&db, chat, "browser_type", &args, &env).await;
            if r.as_ref().err().is_none_or(|e| !e.contains("browser_click")) || !hits().await.is_empty() {
                wrong.push(format!("3: typed into a button: {:?} {:?}", r.map(|r| r.0), hits().await));
            }
        }
        // 6: what the refusal says.
        open().await;
        let order = json!({ "text": "Place order" });
        ask("browser_click", order.clone()).await;
        js("order.setAttribute('aria-label','Place order');order.textContent='Delete account'".into()).await;
        let e = act(&db, chat, "browser_click", &order, &env).await.err().unwrap_or_default();
        if !["“Place order”", "“Delete account”", "browser_show"].iter().all(|w| e.contains(w)) {
            wrong.push(format!("6: refusal: {e}"));
        }
        open().await;
        let args = json!({ "field": "Note", "text": "gift", "enter": true });
        ask("browser_type", args.clone()).await;
        let e = act(&db, chat, "browser_type", &args, &env).await.err().unwrap_or_default();
        if !e.contains("already typed") || js("late.value".into()).await != "gift" || !hits().await.is_empty() {
            wrong.push(format!("6: refused at Enter: {e} {:?}", hits().await));
        }

        // 2: a frame inside another site's frame.
        open().await;
        js("document.getElementById('nest').scrollIntoView({block:'center'})".into()).await;
        let v = js("(()=>{const r=document.getElementById('nest').getBoundingClientRect();return [r.left+40,r.top+15]})()".into()).await;
        let xy = json!({ "x": v[0].as_f64().unwrap(), "y": v[1].as_f64().unwrap() });
        let a = ask("browser_click", xy.clone()).await.unwrap_or_default();
        if !a.starts_with(&format!("On 127.0.0.1:{port}")) || !a.contains("in a frame from localhost") || !a.contains("Pays “Pay now”") {
            wrong.push(format!("2: card: {a}"));
        }
        let r = act(&db, chat, "browser_click", &xy, &env).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        if r.is_err() || hits().await != "nested" {
            wrong.push(format!("2: approved click: {:?} {:?}", r.map(|r| r.0), hits().await));
        }
        // The click left the keys in there.
        for key in ["Enter", "Space", "ArrowDown", "PageDown"] {
            let args = json!({ "key": key });
            let a = ask("browser_key", args.clone()).await;
            if a.is_some() != matches!(key, "Enter" | "Space") {
                wrong.push(format!("2: {key}: {a:?}"));
            }
            if let Err(e) = act(&db, chat, "browser_key", &args, &env).await {
                wrong.push(format!("2: {key} refused: {e}"));
            }
            let now = js("location.href".into()).await;
            if now != page {
                wrong.push(format!("2: {key} left the page for {now}"));
            }
        }
        // Another frame by the time of the press.
        ask("browser_click", xy.clone()).await;
        js("document.getElementById('nest').contentWindow.postMessage('swap','*')".into()).await;
        tokio::time::sleep(Duration::from_millis(700)).await;
        let before = hits().await;
        let r = act(&db, chat, "browser_click", &xy, &env).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        if r.as_ref().err().is_none_or(|e| !e.contains("page changed")) || hits().await != before {
            wrong.push(format!("2: a swapped frame was pressed: {:?}", r.map(|r| r.0)));
        }
        close(chat).await;
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    #[test]
    fn a_button_with_no_words_is_not_a_harmless_one() {
        let f = Facts { tag: "input".into(), kind: "submit".into(), submit_control: true, in_form: true, form_method: "post".into(), ..Default::default() };
        assert_eq!(classify(Act::Click, &f), Some("submit"));
    }

    const LIST: &str = r##"<!doctype html><meta charset=utf-8><script>window.hits=[];const hit=(b)=>hits.push(b.parentElement.firstChild.textContent.trim())</script>
<ul id=list><li><span>Apples</span> <button onclick="hit(this)">Buy</button></li><li><span>Pears</span> <button onclick="hit(this)">Buy</button></li></ul>"##;
    const HOVER: &str = r##"<!doctype html><script>window.hits=[]</script>
<button id=hov style="width:120px;height:30px" onmouseenter="this.textContent='Buy now'" onclick="hits.push(this.textContent)">Get it</button>"##;
    const SMOOTH: &str = r##"<!doctype html><style>html{scroll-behavior:smooth}</style><script>window.hits=[]</script>
<div style="height:4000px"></div><button id=far onclick="hits.push('far')">Place order</button><div style="height:4000px"></div>"##;
    const DEEP: &str = r##"<!doctype html><style>iframe{width:240px;height:60px}</style><script>window.hits=[];addEventListener('message',e=>hits.push(e.data))</script>
<iframe id=one></iframe><br><iframe id=two></iframe><br><iframe id=three src="/nest"></iframe><script>const o=location.href.replace('127.0.0.1','localhost');one.src=o.replace('/deep','/nest');two.src=o.replace('/deep','/twice')</script>"##;
    const TWICE: &str = r##"<!doctype html><style>body{margin:0}iframe{border:0;width:230px;height:46px}</style>
<iframe id=x></iframe><script>x.src=location.href.replace('localhost','127.0.0.1').replace('/twice','/inner')</script>"##;

    /// A browser on a page of the test's own, for the tests below.
    async fn on(chat: &'static str, path: &str) -> (SqlitePool, String) {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', ?1)").bind(json!({ "browserPath": test_browser().unwrap() }).to_string()).execute(&db).await.unwrap();
        let page = format!("http://127.0.0.1:{}{path}", serve().await);
        visit(&db, chat, &page).await;
        (db, page)
    }
    async fn visit(db: &SqlitePool, chat: &str, page: &str) {
        step(db, chat, "browser_open", json!({ "url": page })).await.unwrap();
        tokio::time::sleep(Duration::from_millis(700)).await;
    }
    async fn step(db: &SqlitePool, chat: &str, tool: &str, args: Value) -> Result<Value, String> {
        act(db, chat, tool, &args, &Env { vision: false, project_dir: None, keep_zone: None }).await.map(|r| r.0)
    }
    async fn run_js(chat: &str, code: &str) -> Value {
        get(chat).await.unwrap().inner.lock().await.cdp.eval(code).await.unwrap()
    }
    async fn point(chat: &str, expr: &str) -> Value {
        let v = run_js(chat, &format!("(()=>{{const r=({expr}).getBoundingClientRect();return [r.left+Math.min(r.width/2,40),r.top+Math.min(r.height/2,15)]}})()")).await;
        json!({ "x": v[0].as_f64().unwrap(), "y": v[1].as_f64().unwrap() })
    }
    async fn hit_list(chat: &str) -> String {
        run_js(chat, "(window.hits||[]).join()").await.as_str().unwrap_or("").to_string()
    }

    #[test]
    fn half_a_letter_does_not_spoil_a_message() {
        assert_eq!(message(r#"{"a":"x\ud83d","b":"\ud83d\ude00","c":"\\ud83d"}"#).unwrap(), json!({ "a": "x\u{fffd}", "b": "\u{1f600}", "c": "\\ud83d" }));
        assert!(message("{").is_none());
    }

    #[tokio::test]
    async fn a_very_long_page_is_read_and_a_letter_cut_in_half_is_no_matter() {
        if test_browser().is_none() { return eprintln!("skipped: no Playwright Chromium here"); }
        let (db, _) = on("t-long", "/smooth").await;
        // Waited for: laying out that much can outlast the ten seconds a step gives a page before calling it stuck.
        run_js("t-long", "document.body.innerText = 'x'.repeat(2e7); new Promise((ok) => requestAnimationFrame(() => setTimeout(() => ok(1))))").await;
        let r = step(&db, "t-long", "browser_read", json!({ "max_chars": 500 })).await.unwrap();
        assert_eq!((r["text"].as_str().unwrap().len(), &r["truncated"]), (500, &json!(true)));
        run_js("t-long", "document.body.innerHTML = `<button>${'a'.repeat(79)}\u{1F600}</button>`; 1").await;
        let r = tokio::time::timeout(Duration::from_secs(10), step(&db, "t-long", "browser_look", json!({}))).await.expect("answered").unwrap();
        assert!(r["elements"][0].as_str().unwrap().contains("aaaa"), "{r}");
        close("t-long").await;
    }

    #[tokio::test]
    async fn a_browser_that_is_gone_is_said_at_once_and_started_again() {
        if test_browser().is_none() { return eprintln!("skipped: no Playwright Chromium here"); }
        let (db, page) = on("t-gone", "/smooth").await;
        get("t-gone").await.unwrap().inner.lock().await.child.start_kill().unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        let said = tokio::time::timeout(Duration::from_secs(10), step(&db, "t-gone", "browser_read", json!({}))).await.expect("said at once");
        assert!(said.is_ok_and(|r| r["text"] == ""));
        assert_eq!(step(&db, "t-gone", "browser_open", json!({ "url": page })).await.unwrap()["url"], json!(page));
        // Closed while the user had it: the step that waits for them ends.
        set_taken_over("t-gone", true).await.unwrap();
        let args = json!({});
        let (said, _) = tokio::join!(tokio::time::timeout(Duration::from_secs(20), step(&db, "t-gone", "browser_look", args)), async {
            tokio::time::sleep(Duration::from_millis(600)).await;
            close("t-gone").await
        });
        assert!(said.expect("not left waiting").unwrap_err().contains("No browser is open"));
    }

    #[tokio::test]
    async fn two_starts_at_once_are_one_browser() {
        if test_browser().is_none() { return eprintln!("skipped: no Playwright Chromium here"); }
        let (db, _) = on("t-first", "/smooth").await;
        close("t-first").await;
        let (a, b) = tokio::join!(ensure(&db, "t-two", None), ensure(&db, "t-two", None));
        assert!(Arc::ptr_eq(&a.unwrap(), &b.unwrap()));
        close("t-two").await;
        let zone = Some("t-zone-two");
        let (a, b) = tokio::join!(ensure(&db, "t-two", zone), ensure(&db, "t-three", zone));
        let no = [a, b].into_iter().filter_map(|r| r.err()).collect::<Vec<_>>();
        assert!(no.len() == 1 && no[0].contains("open in another chat"), "{no:?}");
        close("t-two").await;
        close("t-three").await;
        assert!(wipe_kept("t-zone-two").await);
    }

    // Three tests, not one: each waits out the real limits, so side by side they take as long as the longest.
    // 60 s only says that it ends: a busy machine takes far longer than the 22 s of a quiet one.
    /// A tab on /smooth whose script has stopped answering.
    async fn hung(chat: &'static str) -> (SqlitePool, String) {
        let (db, page) = on(chat, "/smooth").await;
        run_js(chat, "setTimeout(() => { while (true); }, 50); 1").await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        (db, page)
    }

    #[tokio::test]
    async fn a_page_stuck_in_a_loop_is_said_soon() {
        if test_browser().is_none() { return eprintln!("skipped: no Playwright Chromium here"); }
        let (db, _) = hung("t-hang").await;
        let at = Instant::now();
        for (tool, args) in [("browser_look", json!({})), ("browser_click", json!({ "x": 5, "y": 5 }))] {
            assert_eq!(step(&db, "t-hang", tool, args).await.unwrap_err(), STUCK);
        }
        assert!(at.elapsed() < Duration::from_secs(60), "{:?}", at.elapsed());
        close("t-hang").await;
    }

    #[tokio::test]
    async fn another_page_can_be_opened_from_a_stuck_one() {
        if test_browser().is_none() { return eprintln!("skipped: no Playwright Chromium here"); }
        let (db, page) = hung("t-hang-open").await;
        let at = Instant::now();
        assert!(view("t-hang-open", true).await.url.ends_with("/smooth"));
        let r = step(&db, "t-hang-open", "browser_open", json!({ "url": page })).await.unwrap();
        assert_eq!(r["url"], json!(page));
        assert!(step(&db, "t-hang-open", "browser_tabs", json!({})).await.unwrap()["tabs"].as_array().unwrap().len() == 1);
        assert!(at.elapsed() < Duration::from_secs(60), "{:?}", at.elapsed());
        close("t-hang-open").await;
    }

    #[tokio::test]
    async fn a_page_that_stops_as_it_opens_is_said_soon() {
        if test_browser().is_none() { return eprintln!("skipped: no Playwright Chromium here"); }
        let (db, page) = on("t-hang-load", "/smooth").await;
        let at = Instant::now();
        let r = step(&db, "t-hang-load", "browser_open", json!({ "url": page.replace("/smooth", "/loop") })).await.unwrap();
        assert_eq!(r["note"], json!(STUCK));
        assert!(at.elapsed() < Duration::from_secs(60), "{:?}", at.elapsed());
        close("t-hang-load").await;
    }

    #[tokio::test]
    async fn a_yes_holds_for_the_element_it_was_given_for() {
        if test_browser().is_none() {
            return eprintln!("skipped: no test Chromium");
        }
        let chat = "element-test";
        let (db, page) = on(chat, "/list").await;
        let mut wrong: Vec<String> = vec![];
        let prepend = "list.insertAdjacentHTML('afterbegin','<li><span>Figs</span> <button onclick=\"hit(this)\">Buy</button></li>')";
        let renamed = "document.querySelector('span').textContent='Figs'";
        for (name, by_text, change) in [("another item came under the point", false, prepend), ("another item is the first of that name", true, prepend), ("the same button now stands for another item", false, renamed)] {
            visit(&db, chat, &page).await;
            let args = if by_text { json!({ "text": "Buy" }) } else { point(chat, "document.querySelector('button')").await };
            assert!(submit_check(chat, "browser_click", &args.to_string()).await.is_some(), "{name}");
            run_js(chat, change).await;
            let r = step(&db, chat, "browser_click", args).await;
            if r.as_ref().err().is_none_or(|e| !e.contains("page changed")) || !hit_list(chat).await.is_empty() {
                wrong.push(format!("{name}: {r:?} {:?}", hit_list(chat).await));
            }
        }
        // Drawn again, the same in the same place: the yes stands.
        for by_text in [false, true] {
            visit(&db, chat, &page).await;
            let args = if by_text { json!({ "text": "Buy" }) } else { point(chat, "document.querySelector('button')").await };
            submit_check(chat, "browser_click", &args.to_string()).await;
            run_js(chat, "list.innerHTML=list.innerHTML").await;
            let r = step(&db, chat, "browser_click", args).await;
            if r.is_err() || hit_list(chat).await != "Apples" {
                wrong.push(format!("redrawn: {r:?} {:?}", hit_list(chat).await));
            }
        }
        close(chat).await;
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    #[tokio::test]
    async fn what_is_judged_is_what_is_under_the_mouse_once_the_page_stands_still() {
        if test_browser().is_none() {
            return eprintln!("skipped: no test Chromium");
        }
        let chat = "hover-test";
        let (db, page) = on(chat, "/hover").await;
        let mut wrong: Vec<String> = vec![];
        for (path, expr, args, want, hit) in [("/hover", "hov", None, "Buy now", "Buy now"), ("/smooth", "far", Some(json!({ "text": "Place order" })), "Place order", "far")] {
            visit(&db, chat, &page.replace("/hover", path)).await;
            let args = match args {
                Some(a) => a,
                None => point(chat, expr).await,
            };
            let card = submit_check(chat, "browser_click", &args.to_string()).await.unwrap_or_default();
            run_js(chat, "scrollTo({top:0,behavior:'instant'})").await;
            let r = step(&db, chat, "browser_click", args).await;
            if !card.contains(want) || r.is_err() || hit_list(chat).await != hit {
                wrong.push(format!("{path}: {card:?} {r:?} {:?}", hit_list(chat).await));
            }
        }
        close(chat).await;
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    #[tokio::test]
    async fn frames_inside_other_sites_frames_are_read() {
        if test_browser().is_none() {
            return eprintln!("skipped: no test Chromium");
        }
        let chat = "deep-test";
        let (db, page) = on(chat, "/deep").await;
        let mut wrong: Vec<String> = vec![];
        for id in ["one", "two", "three"] {
            visit(&db, chat, &page).await;
            let args = point(chat, &format!("document.getElementById('{id}')")).await;
            let card = submit_check(chat, "browser_click", &args.to_string()).await.unwrap_or_default();
            let r = step(&db, chat, "browser_click", args).await;
            tokio::time::sleep(Duration::from_millis(300)).await;
            if !card.contains("Pays “Pay now”") || (id == "one") != card.contains("in a frame from") || r.is_err() || hit_list(chat).await != "nested" {
                wrong.push(format!("{id}: {card:?} {r:?} {:?}", hit_list(chat).await));
            }
        }
        // And listed, so it can be named.
        let look = step(&db, chat, "browser_look", json!({ "screenshot": false })).await.unwrap().to_string();
        if look.matches("Pay now").count() != 3 {
            wrong.push(format!("look: {look}"));
        }
        close(chat).await;
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    #[test]
    fn only_a_link_worded_as_an_act_asks() {
        let to = |label: &str, goes| classify(Act::Click, &Facts { tag: "a".into(), label: label.into(), clickable: true, goes, ..Default::default() });
        let link = |label: &str| to(label, false);
        for label in ["Buy now", "Buy now!", "Place order", "Pay", "Pay $12.00", "Pay NZD 40", "Buy now for €5", "Send", "Send message", "Delete account", "Delete my account", "Publish", "Transfer money"] {
            assert!(link(label).is_some(), "{label}");
        }
        for label in [
            "Sign in", "Log in", "Register", "Checkout", "Add to cart", "Next", "Previous", "2", "Search", "Accept all", "Accept all cookies", "Reject all", "Load more", "Read more",
            "Buy guides", "Buying advice", "How to send money abroad", "Send us your thoughts some day", "Payment options", "Pay attention to these tips", "Deleted items", "Subscribe to our blog", "Book a demo", "Publisher", "Downloads", "",
        ] {
            assert_eq!(to(label, true), None, "{label}");
        }
        // The same start on something that leads nowhere: a script's button or a menu item.
        for label in ["Delete message", "Delete this photo", "Send invite", "Publish post"] {
            assert!(link(label).is_some() && to(label, true).is_none(), "{label}");
        }
        for label in ["Sign in", "Checkout", "Pay attention to these tips", "Deleted items", "Book a demo", "Load more"] {
            assert_eq!(link(label), None, "{label}");
        }
        for label in ["Accept all cookies", "Reject all", "Next", "Load more", "Search", "Show replies", "Close", "Add to cart", "Menu"] {
            assert_eq!(classify(Act::Click, &Facts { tag: "button".into(), label: label.into(), clickable: true, ..Default::default() }), None, "{label}");
        }
    }

    fn button(label: &str) -> Facts {
        Facts { tag: "button".into(), kind: "submit".into(), label: label.into(), submit_control: true, ..Default::default() }
    }

    /// Its port takes the connection, and nothing ever comes back.
    #[tokio::test]
    async fn a_browser_that_hangs_once_started_is_not_waited_for_for_ever() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let ws = format!("ws://127.0.0.1:{port}/devtools/page/x");
        let both = async { tokio::join!(devtools(port, "list"), Cdp::connect(&ws, Default::default(), Default::default())) };
        let (list, cdp) = tokio::time::timeout(ANSWERS * 2, both).await.expect("given up on");
        assert!(list.is_none() && cdp.is_err_and(|e| e == NO_ANSWER));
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
        let handed = crate::grants::strip_verbatim(&abs);
        assert_eq!(upload_path(&abs.display().to_string(), &rows, p).unwrap(), handed, "or absolute");
        assert!(!handed.to_string_lossy().starts_with(r"\\?\"), "Chrome gets a plain path: {}", handed.display());
        for (real, plain) in [(r"\\?\C:\Users\me\my proj\cv.txt", r"C:\Users\me\my proj\cv.txt"), (r"\\?\UNC\desk\share\cv.txt", r"\\desk\share\cv.txt")] {
            assert_eq!(crate::grants::strip_verbatim(Path::new(real)), Path::new(plain));
        }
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
