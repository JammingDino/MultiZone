//! Minimal MCP (Model Context Protocol) client — 0.4.2.
//!
//! MCP is JSON-RPC 2.0 over one of two transports:
//!   * **stdio** — spawn a local command; exchange newline-delimited JSON-RPC
//!     messages over the child's stdin/stdout. The dominant transport for
//!     desktop hosts (same model Claude Desktop uses).
//!   * **sse / streamable HTTP** — POST JSON-RPC to a remote URL; the server
//!     replies with either `application/json` or an `text/event-stream` frame.
//!
//! We deliberately hand-roll the few methods we need (`initialize`,
//! `notifications/initialized`, `tools/list`, `tools/call`) rather than pull in
//! a heavy SDK — consistent with the codebase's no-native-deps / minimal-crate
//! pattern. Live connections are cached in a process-global [`Manager`] keyed by
//! server id, so a stdio child stays warm across tool calls instead of paying
//! npx-startup per call.

pub mod catalog;
pub mod diagnose;

use crate::db::models::{McpServer, McpTool};
use crate::error::{AppError, AppResult};
use crate::llm::types::{Tool, ToolFunction};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use sqlx::SqlitePool;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin};
use tokio::sync::{oneshot, Mutex, Notify, Semaphore};

pub mod review;
pub mod trust;

const PROTOCOL_VERSION: &str = "2024-11-05";
const REQUEST_TIMEOUT_SECS: u64 = 60;
/// A hosted server's tool call, on a phone: some tools really take a minute or two.
const PHONE_CALL_TIMEOUT_SECS: u64 = 120;
/// The handshake of a server that has never started here: `npx -y` may be
/// downloading it. Once it has started before, a hang is a hang.
const FIRST_START_TIMEOUT_SECS: u64 = 300;
const KNOWN_START_TIMEOUT_SECS: u64 = 30;
/// The largest message taken from a server; past it a server printing without end would fill the memory.
const MAX_MESSAGE_BYTES: usize = 64 << 20;
/// Pages read of one list, so a server that always names another does not hold us for ever.
const MAX_LIST_PAGES: usize = 100;
/// Replies waiting to be written to one server. One that has asked for more is not reading them.
const MAX_REPLIES_WAITING: usize = 64;

// ---------------------------------------------------------------------------
// Qualified tool names
// ---------------------------------------------------------------------------

/// First 8 hex chars of a server's UUID (dashes stripped). Stable across server
/// renames, so per-zone enablement survives editing a server's display name.
pub fn short_id(server_id: &str) -> String {
    server_id.replace('-', "").chars().take(8).collect()
}

/// The model-facing / per-zone id for an MCP tool: `mcp__<shortServerId>__<tool>`.
/// Matches the `mcp__server__tool` convention used elsewhere and stays within the
/// 64-char, `[A-Za-z0-9_-]` function-name limits for typical tool names.
pub fn qualified_name(server_id: &str, tool_name: &str) -> String {
    format!("mcp__{}__{}", short_id(server_id), tool_name)
}

/// Split a qualified name back into `(shortServerId, toolName)`. The short id is
/// a fixed 8 chars, so a tool name containing `__` round-trips correctly.
pub fn parse_qualified(name: &str) -> Option<(String, String)> {
    let rest = name.strip_prefix("mcp__")?;
    // `get`: a name a model made up may be cut inside a character here.
    if rest.get(8..10) != Some("__") {
        return None;
    }
    let short = rest[..8].to_string();
    let tool = rest[10..].to_string();
    if tool.is_empty() {
        return None;
    }
    Some((short, tool))
}

pub fn is_mcp_tool(name: &str) -> bool {
    name.starts_with("mcp__")
}

// ---------------------------------------------------------------------------
// Connection status (runtime-only, surfaced to Settings)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    /// "connected" | "connecting" | "error" | "disconnected"
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl ServerStatus {
    fn disconnected() -> Self {
        Self { state: "disconnected".into(), error: None }
    }
    fn connecting() -> Self {
        Self { state: "connecting".into(), error: None }
    }
    fn connected() -> Self {
        Self { state: "connected".into(), error: None }
    }
    fn error(msg: impl Into<String>) -> Self {
        Self { state: "error".into(), error: Some(msg.into()) }
    }
}

/// A tool as reported by `tools/list`, before it is persisted.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredTool {
    pub name: String,
    pub description: Option<String>,
    pub input_schema: Option<Value>,
    /// The server's word that it changes nothing (`readOnlyHint`).
    #[serde(skip)]
    pub read_only: bool,
}

/// A resource as reported by `resources/list` (0.15.3).
///
/// Resources are the half of MCP that is *context* rather than capability — a
/// wiki page, a schema, a dashboard's current state. We call `tools/list` and
/// `tools/call` and nothing else, so a server offering fifty documents offered
/// this app none of them.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredResource {
    pub uri: String,
    pub name: String,
    pub description: Option<String>,
    pub mime_type: Option<String>,
}

/// A prompt as reported by `prompts/list` (0.15.3). A server-authored prompt
/// template, which is what a slash command is.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredPrompt {
    pub name: String,
    pub description: Option<String>,
    /// `{ name, description?, required? }` per the spec, passed through as-is so
    /// the UI can build a form without this layer knowing the shape.
    pub arguments: Vec<Value>,
}

// ---------------------------------------------------------------------------
// Transport connections
// ---------------------------------------------------------------------------

enum Connection {
    Stdio(StdioConn),
    Http(HttpConn),
}

impl Connection {
    async fn request(&self, method: &str, params: Value) -> AppResult<Value> {
        match self {
            Connection::Stdio(c) => c.request(method, params).await,
            Connection::Http(c) => c.request(method, params).await,
        }
    }

    /// Like `request` with its own wait. An HTTP request keeps the client's timeout.
    async fn request_within(&self, method: &str, params: Value, secs: u64) -> AppResult<Value> {
        match self {
            Connection::Stdio(c) => c.request_within(method, params, secs).await,
            Connection::Http(c) => c.request(method, params).await,
        }
    }

    async fn notify(&self, method: &str, params: Value) -> AppResult<()> {
        match self {
            Connection::Stdio(c) => c.notify(method, params).await,
            Connection::Http(c) => c.notify(method, params).await,
        }
    }

    /// A stdio server whose process has exited; an HTTP one has no process here.
    async fn exited(&self) -> bool {
        match self {
            // Its output closed, or a message to it cut off half way (it stopped reading): as good as gone.
            Connection::Stdio(c) => {
                c.closed.load(Ordering::Relaxed)
                    || c.stdin.try_lock().is_ok_and(|s| s.cut)
                    || matches!(c.child.lock().await.try_wait(), Ok(Some(_)))
            }
            Connection::Http(_) => false,
        }
    }
}

type Pending = Arc<Mutex<HashMap<i64, Waiting>>>;

/// A request on its way: where its answer goes, and what rings when the server says it is getting on with it.
struct Waiting {
    answer: oneshot::Sender<Value>,
    progress: Arc<Notify>,
}

/// The tail of a stdio child's stderr, shared with the task draining it.
type StderrLog = Arc<Mutex<String>>;

/// How much of a child's stderr to keep. Enough for a stack trace or a usage
/// message; not enough for a chatty server to grow without bound.
const STDERR_KEEP_BYTES: usize = 8192;

/// A server's stdin, and whether the last message to it was cut off part way: anything written after that would be
/// read as the rest of it.
struct Input {
    pipe: ChildStdin,
    cut: bool,
}

impl Input {
    async fn send(&mut self, line: &str) -> std::io::Result<()> {
        self.cut = true; // stays so when the caller's time runs out in here
        self.pipe.write_all(line.as_bytes()).await?;
        self.pipe.flush().await?;
        self.cut = false;
        Ok(())
    }
}

struct StdioConn {
    stdin: Arc<Mutex<Input>>,
    /// Its stdout has ended: no answer will come.
    closed: Arc<AtomicBool>,
    pending: Pending,
    next_id: AtomicI64,
    stderr: StderrLog,
    // Kept alive so the child isn't reaped; `kill_on_drop` tears it down when the
    // connection is dropped (server removed / reconnected).
    child: Mutex<Child>,
}

/// A request without its answer yet. Dropped so (Stop, or out of time), it tells the server to leave it: it would work on.
struct Unanswered<'a> {
    conn: &'a StdioConn,
    id: i64,
    /// The handshake may not be cancelled, says the protocol.
    tell: bool,
}

impl Drop for Unanswered<'_> {
    fn drop(&mut self) {
        let (id, tell) = (self.id, self.tell);
        let (pending, stdin) = (self.conn.pending.clone(), self.conn.stdin.clone());
        let Ok(rt) = tokio::runtime::Handle::try_current() else { return };
        rt.spawn(async move {
            // Gone already: answered, or the server ended.
            if pending.lock().await.remove(&id).is_none() || !tell {
                return;
            }
            let telling = async {
                let mut stdin = stdin.lock().await;
                if !stdin.cut {
                    let _ = stdin.send(&format!("{}\n", cancelled(id))).await;
                }
            };
            let _ = tokio::time::timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS), telling).await;
        });
    }
}

fn cancelled(id: i64) -> Value {
    json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": id, "reason": "stopped by the user or out of time" } })
}

/// `npx` and `sh` run the real server as a child of theirs, which killing only them would leave running.
impl Drop for StdioConn {
    fn drop(&mut self) {
        let child = self.child.get_mut();
        // One that has ended is left alone: its number may be another process's by now.
        if let (Ok(None), Some(pid)) = (child.try_wait(), child.id()) {
            crate::util::children::kill_tree(pid);
        }
    }
}

impl StdioConn {
    /// Attach whatever the child printed to stderr to a failure message. The
    /// difference between "failed to connect" and a report worth reading is
    /// almost always in here.
    async fn with_stderr(&self, msg: &str) -> String {
        let log = self.stderr.lock().await;
        let tail = log.trim();
        if tail.is_empty() {
            format!("{msg} (it gave no reason)")
        } else {
            format!("{msg}. Its output:\n{tail}")
        }
    }

    /// Writing to it failed, so it is gone: "Broken pipe" says that to nobody. What it printed as it quit may still be on its
    /// way here: the task reading it holds the other end of the log until there is no more.
    async fn quit(&self) -> AppError {
        for _ in 0..20 {
            if Arc::strong_count(&self.stderr) == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        AppError::Other(self.with_stderr("the MCP server quit").await)
    }

    fn next_line<S: Serialize>(value: &S) -> AppResult<String> {
        Ok(format!("{}\n", serde_json::to_string(value)?))
    }

    async fn request(&self, method: &str, params: Value) -> AppResult<Value> {
        self.request_within(method, params, REQUEST_TIMEOUT_SECS).await
    }

    /// `secs` without a word from the server: a tool call that reports progress may take longer.
    async fn request_within(&self, method: &str, mut params: Value, secs: u64) -> AppResult<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        if method == "tools/call" {
            params["_meta"] = json!({ "progressToken": id });
        }
        let line = Self::next_line(&json!({
            "jsonrpc": "2.0", "id": id, "method": method, "params": params,
        }))?;
        let (tx, rx) = oneshot::channel();
        let progress = Arc::new(Notify::new());
        self.pending.lock().await.insert(id, Waiting { answer: tx, progress: progress.clone() });
        let _unanswered = Unanswered { conn: self, id, tell: method != "initialize" };
        // The writing counts too: a server that stopped reading would hold it for ever.
        let answer = async {
            self.stdin.lock().await.send(&line).await?;
            Ok::<_, std::io::Error>(rx.await)
        };
        tokio::pin!(answer);
        let answered = loop {
            let mut limit = crate::util::clock::Awake(Duration::from_secs(secs));
            tokio::select! {
                got = limit.within(&mut answer) => break got,
                _ = progress.notified() => {}
            }
        };
        let resp = match answered {
            None => return Err(AppError::Other(self.with_stderr("MCP request timed out").await)),
            Some(Err(_)) => return Err(self.quit().await),
            Some(Ok(got)) => match got {
                Ok(v) => v,
                // The reader task cleared the pending map: the child's stdout is
                // closed, which means it exited. Its stderr is the answer.
                Err(_) => {
                    return Err(AppError::Other(
                        self.with_stderr("the MCP server exited without answering").await,
                    ))
                }
            },
        };
        extract_result(resp)
    }

    async fn notify(&self, method: &str, params: Value) -> AppResult<()> {
        let line = Self::next_line(&json!({
            "jsonrpc": "2.0", "method": method, "params": params,
        }))?;
        let sending = async { self.stdin.lock().await.send(&line).await };
        match tokio::time::timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS), sending).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(_)) => Err(self.quit().await),
            Err(_) => Err(AppError::Other(self.with_stderr("the MCP server is not reading what it is sent").await)),
        }
    }
}

/// The server no longer knows our session. [`HttpConn::request`] opens another and asks again.
const SESSION_GONE: &str = "the MCP server ended this session; try again";
/// A tool call met [`SESSION_GONE`] and a new session is open: nothing ran yet.
const SESSION_NEW: &str = "the MCP server started again; try again";

struct HttpConn {
    http: reqwest::Client,
    url: String,
    /// Give up on an answer (`REQUEST_TIMEOUT_SECS`). Only a phone does: its network goes away
    /// mid-answer, while a computer has always let a hosted tool take as long as it takes.
    gives_up: bool,
    /// Extra headers from the server row, sent with every request. This is where
    /// an `Authorization: Bearer …` for a hosted server lives — without it no
    /// remote MCP server that authenticates is reachable at all (0.11.2).
    headers: Vec<(String, String)>,
    session: Mutex<Option<String>>,
    /// Held while a forgotten session is opened again, so parallel calls open one.
    reopening: Mutex<()>,
    next_id: AtomicI64,
}

impl HttpConn {
    fn host(&self) -> String {
        reqwest::Url::parse(&self.url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_else(|| "the MCP server".into())
    }

    /// What went wrong on the way, in words, and without the address: its path may hold a key.
    fn net_error(&self, e: reqwest::Error) -> AppError {
        let host = self.host();
        AppError::Other(if e.is_builder() {
            format!("The MCP server's address or a header is not valid: {}", crate::error::http_cause(&e.without_url()))
        } else if e.is_connect() {
            format!("Couldn't reach {host}: {}. Check the address and that this device is online, then try again.", crate::error::http_cause(&e.without_url()))
        } else if e.is_timeout() {
            format!("{host} did not answer in time. It may still have received the request; try again in a moment.")
        } else {
            format!("The connection to {host} dropped before it answered. It may still have received the request; check you are online, then try again.")
        })
    }

    fn post(&self, body: &Value, session: Option<&str>) -> reqwest::RequestBuilder {
        // A phone's keeps no connection at all (`Manager::new`).
        let http = if crate::util::on_phone() { self.http.clone() } else { crate::state::awake_http(&self.http) };
        let mut req = http
            .post(&self.url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .json(body);
        // Applied after the defaults, so a server that needs a different `Accept`
        // (some hosted servers refuse the SSE offer) can say so.
        for (k, v) in &self.headers {
            req = req.header(k.as_str(), v.as_str());
        }
        if let Some(s) = session {
            req = req.header("Mcp-Session-Id", s);
        }
        req
    }

    async fn send(&self, body: Value, expect_response: bool) -> AppResult<Option<Value>> {
        // A handshake starts a session, so it never names an old one.
        let session = self.session.lock().await.clone().filter(|_| body.get("method").and_then(Value::as_str) != Some("initialize"));
        let mut req = self.post(&body, session.as_deref());
        if let Some(wait) = patience(body.get("method").and_then(Value::as_str).unwrap_or_default(), self.gives_up) {
            req = req.timeout(wait);
        }
        let resp = req.send().await.map_err(|e| self.net_error(e))?;
        let mut resp = crate::error::no_web_page(resp, &self.host()).await?;
        if let Some(sid) = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
        {
            *self.session.lock().await = Some(sid.to_string());
        }
        let status = resp.status();
        let ct = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        if status.is_success() && !expect_response {
            return Ok(None);
        }
        let want_id = body.get("id").cloned();
        let sse = status.is_success() && ct.contains("text/event-stream");
        // Read as it comes: a server may answer and keep the stream open for later notices, so its end is not waited for.
        let (mut raw, mut frame) = (Vec::new(), 0);
        while let Some(chunk) = resp.chunk().await.map_err(|e| self.net_error(e))? {
            let mut from = raw.len().saturating_sub(3).max(frame);
            raw.extend_from_slice(&chunk);
            if raw.len() > MAX_MESSAGE_BYTES {
                return Err(AppError::Other(format!("the MCP server's answer is larger than {} MB", MAX_MESSAGE_BYTES >> 20)));
            }
            while let Some(end) = sse.then(|| frame_end(&raw[from..])).flatten().map(|e| from + e) {
                let msg = sse_message(&String::from_utf8_lossy(&raw[frame..end]));
                if let Some(msg) = msg.filter(|m| want_id.is_some() && m.get("id") == want_id.as_ref()) {
                    return Ok(Some(msg));
                }
                (frame, from) = (end, end);
            }
        }
        let text = String::from_utf8_lossy(&raw);
        if !status.is_success() {
            // The server forgot this session (it restarted, or we were away too long): 404 in the
            // spec, 400 "No valid session ID" from the reference server. `request` opens a new one.
            if session.is_some() && (status == 404 || (status == 400 && text.to_lowercase().contains("session"))) {
                return Err(AppError::NotFound(SESSION_GONE.into()));
            }
            let body: String = text.chars().take(300).collect();
            // 401/403 is the one HTTP failure with a specific fix, and until
            // 0.11.2 it was also the one we had no way to act on. Say what to do.
            let hint = match status.as_u16() {
                401 | 403 if self.headers.is_empty() => {
                    " — this server wants credentials and none are configured. \
                     Add an `Authorization` header to the server (Settings → MCP)."
                }
                401 | 403 => {
                    " — the credentials sent were rejected. Check the `Authorization` \
                     header on this server; if it is a short-lived access token it may \
                     simply have expired."
                }
                _ => "",
            };
            // The server's own words first, then what to do: "expired.: bad key" read as a typo.
            let said = if body.trim().is_empty() { String::new() } else { format!(": {}", body.trim()) };
            return Err(AppError::Other(format!("MCP HTTP {status}{said}{hint}")));
        }
        let msg = if sse {
            parse_sse(&text, want_id.as_ref())?
        } else if text.trim().is_empty() {
            return Err(AppError::Other("MCP returned empty response".into()));
        } else {
            serde_json::from_str::<Value>(&text)?
        };
        Ok(Some(msg))
    }

    async fn request(&self, method: &str, params: Value) -> AppResult<Value> {
        let before = self.session.lock().await.clone();
        let msg = match self.ask(method, &params).await {
            // The server turned the session away without running anything: open a new one, ask again.
            Err(AppError::NotFound(why)) if why == SESSION_GONE => {
                let reopening = self.reopening.lock().await;
                if *self.session.lock().await == before {
                    extract_result(self.ask("initialize", &init_params()).await?)?;
                    self.notify("notifications/initialized", json!({})).await?;
                }
                drop(reopening);
                // The server may be another version by now: `Manager::call` looks at its tools again first.
                if method == "tools/call" {
                    return Err(AppError::NotFound(SESSION_NEW.into()));
                }
                self.ask(method, &params).await?
            }
            r => r?,
        };
        extract_result(msg)
    }

    async fn ask(&self, method: &str, params: &Value) -> AppResult<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let body = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        // A dropped connection does not mean "stop" to a server: Stop says so.
        let session = self.session.lock().await.clone();
        let mut stop = StopHosted(Some(self.post(&cancelled(id), session.as_deref())).filter(|_| method == "tools/call"));
        let answer = self.send(body, true).await;
        stop.0 = None;
        answer?.ok_or_else(|| AppError::Other("MCP returned no response".into()))
    }

    async fn notify(&self, method: &str, params: Value) -> AppResult<()> {
        let body = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        self.send(body, false).await?;
        Ok(())
    }
}

/// What to post when a hosted server's tool call is dropped before its answer.
struct StopHosted(Option<reqwest::RequestBuilder>);

impl Drop for StopHosted {
    fn drop(&mut self) {
        if let (Some(req), Ok(rt)) = (self.0.take(), tokio::runtime::Handle::try_current()) {
            rt.spawn(req.timeout(Duration::from_secs(10)).send());
        }
    }
}

/// How long to wait for an answer over HTTP; `None`: as long as it takes. Only a tool call on a computer may: a
/// handshake or a list that never comes would hold everything that waits for the server.
fn patience(method: &str, gives_up: bool) -> Option<Duration> {
    match (method, gives_up) {
        ("tools/call", false) => None,
        ("tools/call", true) => Some(Duration::from_secs(PHONE_CALL_TIMEOUT_SECS)),
        _ => Some(Duration::from_secs(REQUEST_TIMEOUT_SECS)),
    }
}

/// The next line, without its newline, whatever its bytes; one longer than `max` is passed over. `None` at the end.
async fn read_line<R: tokio::io::AsyncBufRead + Unpin>(r: &mut R, max: usize) -> Option<String> {
    let (mut line, mut len) = (Vec::new(), 0usize);
    loop {
        let chunk = r.fill_buf().await.ok()?;
        if chunk.is_empty() {
            return (len > 0 && len <= max).then(|| String::from_utf8_lossy(&line).into_owned());
        }
        let newline = chunk.iter().position(|b| *b == b'\n');
        let part = &chunk[..newline.unwrap_or(chunk.len())];
        len += part.len();
        if len <= max {
            line.extend_from_slice(part);
        } else {
            line = Vec::new();
        }
        let used = part.len() + usize::from(newline.is_some());
        r.consume(used);
        if newline.is_some() {
            if len <= max {
                return Some(String::from_utf8_lossy(&line).into_owned());
            }
            tracing::warn!("MCP: a message of {} MB was passed over", len >> 20);
            len = 0;
        }
    }
}

fn init_params() -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "capabilities": {},
        "clientInfo": { "name": "MultiZone", "version": env!("CARGO_PKG_VERSION") },
    })
}

/// Just past the blank line that ends an SSE frame. Frames may end in CRLF (the Python SDK's do).
fn frame_end(raw: &[u8]) -> Option<usize> {
    raw.iter().enumerate().filter(|(_, b)| **b == b'\n').find_map(|(i, _)| match raw.get(i + 1..) {
        Some([b'\n', ..]) => Some(i + 2),
        Some([b'\r', b'\n', ..]) => Some(i + 3),
        _ => None,
    })
}

/// The JSON-RPC answer in one SSE frame, whose payload is on `data:` lines. A request or notice of the server's own is
/// not one, even with the number our request has.
fn sse_message(frame: &str) -> Option<Value> {
    let data: String = frame.lines().filter_map(|l| l.strip_prefix("data:")).map(str::trim_start).collect();
    serde_json::from_str::<Value>(&data).ok().filter(|v| v.get("method").is_none())
}

/// Pull a JSON-RPC message out of an SSE body, preferring the frame whose `id`
/// matches the request.
fn parse_sse(body: &str, want_id: Option<&Value>) -> AppResult<Value> {
    let mut fallback: Option<Value> = None;
    for v in body.replace("\r\n", "\n").split("\n\n").filter_map(sse_message) {
        if want_id.is_some() && v.get("id") == want_id {
            return Ok(v);
        }
        if v.get("result").is_some() || v.get("error").is_some() {
            fallback.get_or_insert(v);
        }
    }
    fallback.ok_or_else(|| AppError::Other("no JSON-RPC message in MCP SSE response".into()))
}

/// Unwrap a JSON-RPC response into its `result`, mapping a JSON-RPC `error`
/// object onto an [`AppError`].
fn extract_result(resp: Value) -> AppResult<Value> {
    if let Some(err) = resp.get("error") {
        let msg = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("unknown MCP error");
        // -32002 is MCP's "resource not found": the caller asked for something
        // that is not there, which the API answers with a 404, not a 500.
        if err.get("code").and_then(Value::as_i64) == Some(-32002) {
            return Err(AppError::NotFound(format!("MCP resource: {msg}")));
        }
        return Err(AppError::Other(format!("MCP error: {msg}")));
    }
    Ok(resp.get("result").cloned().unwrap_or(Value::Null))
}

// ---------------------------------------------------------------------------
// Manager (process-global)
// ---------------------------------------------------------------------------

pub struct Manager {
    db: SqlitePool,
    http: reqwest::Client,
    conns: Mutex<HashMap<String, Arc<Connection>>>,
    status: Mutex<HashMap<String, ServerStatus>>,
    /// One lazy connect per server at a time (see `ensure_connected`).
    connecting: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// The tools each server says only read, as last listed.
    read_only: std::sync::Mutex<HashMap<String, Vec<String>>>,
    /// Where `npx` and the like keep the servers they download, on a system with a shell sandbox: their usual caches are writable from it.
    caches: Option<std::path::PathBuf>,
}

/// The setting that moves each downloader's cache, and its folder in ours.
const DOWNLOADERS: [(&str, &str); 4] = [("npm_config_cache", "npm"), ("UV_CACHE_DIR", "uv"), ("COREPACK_HOME", "corepack"), ("DENO_DIR", "deno")];

static MANAGER: OnceLock<Manager> = OnceLock::new();

/// Initialise the global manager. Called once at startup.
pub fn init(db: SqlitePool, http: reqwest::Client, data_dir: &std::path::Path) {
    let _ = MANAGER.set(Manager { caches: crate::sandbox::AVAILABLE.then(|| data_dir.join("mcp-cache")), ..Manager::new(db, http) });
}

pub fn manager() -> &'static Manager {
    MANAGER.get().expect("MCP manager not initialised")
}

impl Manager {
    fn new(db: SqlitePool, http: reqwest::Client) -> Self {
        // A phone changes networks and sleeps: a kept socket is often dead, and a request on one
        // hangs until it times out. So none is kept, and nothing stays open between calls.
        let fresh = || reqwest::Client::builder().user_agent("MultiZone/0.1.0").connect_timeout(Duration::from_secs(10)).pool_max_idle_per_host(0).build();
        let http = if crate::util::on_phone() { fresh().unwrap_or(http) } else { http };
        Manager { db, http, conns: Mutex::default(), status: Mutex::default(), connecting: Mutex::default(), read_only: Default::default(), caches: None }
    }

    #[cfg(test)]
    pub(crate) fn for_test(db: SqlitePool) -> Self {
        Self::new(db, reqwest::Client::new())
    }

    async fn set_status(&self, server_id: &str, status: ServerStatus) {
        self.status.lock().await.insert(server_id.to_string(), status);
    }

    /// Current cached status for a server (defaults to disconnected).
    pub async fn status(&self, server_id: &str) -> ServerStatus {
        let conn = self.conns.lock().await.get(server_id).cloned();
        if let Some(conn) = conn {
            if conn.exited().await {
                let Connection::Stdio(c) = conn.as_ref() else { return ServerStatus::disconnected() };
                // Its last words, with saved secrets hidden as in the step that failed.
                let said = crate::secrets::loaded(&self.db).await.redact(&c.quit().await.to_string());
                return ServerStatus { error: Some(said), ..ServerStatus::disconnected() };
            }
        }
        self.status
            .lock()
            .await
            .get(server_id)
            .cloned()
            .unwrap_or_else(ServerStatus::disconnected)
    }

    /// Show a connect that has been started in the background.
    pub async fn mark_connecting(&self, server_id: &str) {
        self.set_status(server_id, ServerStatus::connecting()).await;
    }

    /// Drop a live connection (if any) and mark the server disconnected.
    pub async fn disconnect(&self, server_id: &str) {
        self.conns.lock().await.remove(server_id);
        self.set_status(server_id, ServerStatus::disconnected()).await;
    }

    /// Open a fresh connection to a server, run the initialize handshake, and
    /// return its advertised tools. Replaces any existing connection. Updates the
    /// cached status to connected/error.
    pub async fn connect(&self, server: &McpServer) -> AppResult<Vec<DiscoveredTool>> {
        // The one way in to starting a program: a phone can't, whoever asks.
        if trust::needs_computer(server) {
            self.disconnect(&server.id).await;
            return Err(AppError::Other(trust::needs_computer_text(server)));
        }
        // Waiting for approval is not a failure: no red "Error" on the row.
        if !trust::is_trusted(&self.db, server).await {
            self.conns.lock().await.remove(&server.id);
            self.set_status(&server.id, ServerStatus::disconnected()).await;
            return Err(AppError::Other(
                "Waiting for your approval: this command has not been approved to run (Settings → MCP)".into(),
            ));
        }
        match self.connect_inner(server).await {
            Ok(tools) => {
                self.set_status(&server.id, ServerStatus::connected()).await;
                Ok(tools)
            }
            Err(e) => {
                self.conns.lock().await.remove(&server.id);
                self.set_status(&server.id, ServerStatus::error(e.to_string())).await;
                Err(e)
            }
        }
    }

    async fn connect_inner(&self, server: &McpServer) -> AppResult<Vec<DiscoveredTool>> {
        let conn = Arc::new(self.open(server).await?);

        // initialize handshake
        let known = self.started_before(&server.id).await;
        let wait = if known { KNOWN_START_TIMEOUT_SECS } else { FIRST_START_TIMEOUT_SECS };
        conn.request_within("initialize", init_params(), wait).await?;
        conn.notify("notifications/initialized", json!({})).await?;
        let _ = sqlx::query("INSERT OR IGNORE INTO mcp_started (server_id) VALUES (?1)")
            .bind(&server.id)
            .execute(&self.db)
            .await;

        // In place before listing: a change notice can arrive right behind the list.
        self.conns.lock().await.insert(server.id.clone(), conn.clone());
        self.list_tools(&server.id, &conn).await
    }

    async fn list_tools(&self, server_id: &str, conn: &Connection) -> AppResult<Vec<DiscoveredTool>> {
        let tools = list_tools(conn).await?;
        let names = tools.iter().filter(|t| t.read_only).map(|t| qualified_name(server_id, &t.name)).collect();
        self.read_only.lock().unwrap_or_else(|e| e.into_inner()).insert(server_id.to_string(), names);
        Ok(tools)
    }

    /// Whether this tool's server says it only reads. Not known before the server's first connection.
    pub fn only_reads(&self, qualified: &str) -> bool {
        self.read_only.lock().unwrap_or_else(|e| e.into_inner()).values().flatten().any(|t| t == qualified)
    }

    /// Whether this server has finished a handshake before (see `mcp_started`).
    async fn started_before(&self, server_id: &str) -> bool {
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM mcp_started WHERE server_id = ?1")
            .bind(server_id)
            .fetch_one(&self.db)
            .await
            .map(|n| n > 0)
            .unwrap_or(false)
    }

    /// The server said its tool list changed: read it again, save it, and the
    /// next model request offers the new set (tool definitions come from the
    /// saved rows). A tool the server drops is offered no more; a new one is
    /// there to switch on, at the default danger level.
    pub async fn refresh_tools(&self, server_id: &str) -> AppResult<()> {
        let conn = self.conns.lock().await.get(server_id).cloned();
        let Some(conn) = conn else { return Ok(()) };
        let tools = self.list_tools(server_id, &conn).await?;
        crate::commands::mcp::sync_tools(&self.db, server_id, &tools).await
    }

    async fn open(&self, server: &McpServer) -> AppResult<Connection> {
        match server.transport.as_str() {
            "stdio" => self.open_stdio(server),
            "sse" | "http" => self.open_http(server),
            other => Err(AppError::Invalid(format!("unknown MCP transport: {other}"))),
        }
    }

    fn open_stdio(&self, server: &McpServer) -> AppResult<Connection> {
        let command = server
            .command
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::Invalid("stdio server has no command".into()))?;
        let parts = shell_split(command);
        let (program, args) = parts
            .split_first()
            .ok_or_else(|| AppError::Invalid("empty MCP command".into()))?;

        let mut cmd = crate::util::program::command(program);
        cmd.args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            // Captured rather than discarded: when a stdio server exits during
            // the handshake, its stderr is the only place that says *why* — "the
            // command ran, the server exited, GOOGLE_CREDENTIALS_PATH is not
            // set" instead of "failed to connect" (0.11.2).
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);

        if let Some(caches) = &self.caches {
            cmd.envs(DOWNLOADERS.map(|(var, folder)| (var, caches.join(folder))));
        }
        // Optional env overrides (JSON object).
        for (k, v) in filled(server.env.as_deref()) {
            cmd.env(k, v);
        }

        // Its own process group, so what it starts goes with it (see `Drop for StdioConn`).
        #[cfg(unix)]
        cmd.process_group(0);
        // Suppress the console window flash on Windows for the child process.
        // `creation_flags` is an inherent method on tokio's Command on Windows.
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                AppError::Other(format!(
                    "failed to start MCP server '{program}': program not found. \
                     Check it is installed and on PATH — the app inherits the PATH \
                     it was launched with, so a freshly installed tool may need a \
                     restart of the app (or of your session) to be visible."
                ))
            } else {
                let why = Some(()).filter(|_| e.kind() == std::io::ErrorKind::InvalidInput).and_then(|_| line_break(program, args)).unwrap_or_else(|| e.to_string());
                AppError::Other(format!("failed to start MCP server '{program}': {why}"))
            }
        })?;
        crate::util::children::track(child.id());
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| AppError::Other("MCP child has no stdin".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| AppError::Other("MCP child has no stdout".into()))?;

        // Keep the tail of the child's stderr. A server that refuses to start
        // says so here and nowhere else.
        let stderr_log: StderrLog = Arc::new(Mutex::new(String::new()));
        if let Some(mut stderr) = child.stderr.take() {
            let log = stderr_log.clone();
            tokio::spawn(async move {
                // Bytes, not lines: one that is not UTF-8 ended the reading, and a full pipe then stopped the server.
                let mut raw = [0u8; 4096];
                while let Ok(n @ 1..) = stderr.read(&mut raw).await {
                    let mut buf = log.lock().await;
                    buf.push_str(&String::from_utf8_lossy(&raw[..n]));
                    if buf.len() > STDERR_KEEP_BYTES {
                        let cut = buf.len() - STDERR_KEEP_BYTES;
                        let cut = buf
                            .char_indices()
                            .map(|(i, _)| i)
                            .find(|i| *i >= cut)
                            .unwrap_or(buf.len());
                        buf.replace_range(..cut, "");
                    }
                }
            });
        }

        let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
        let reader_pending = pending.clone();
        let stdin = Arc::new(Mutex::new(Input { pipe: stdin, cut: false }));
        let closed = Arc::new(AtomicBool::new(false));
        let (reader_stdin, reader_closed) = (Arc::downgrade(&stdin), closed.clone());
        let server_id = server.id.clone();
        let replies = Arc::new(Semaphore::new(MAX_REPLIES_WAITING));
        // One reading of the tools at a time and one waiting, which sees whatever the notices since were about.
        let (rereads, one_reread) = (Arc::new(Semaphore::new(2)), Arc::new(Mutex::new(())));
        tokio::spawn(async move {
            let mut stdout = BufReader::new(stdout);
            while let Some(line) = read_line(&mut stdout, MAX_MESSAGE_BYTES).await {
                if line.trim().is_empty() {
                    continue;
                }
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    if v.get("method").and_then(Value::as_str) == Some("notifications/tools/list_changed") {
                        // Off the reader: listing needs this loop free to read the answer.
                        let Ok(slot) = rereads.clone().try_acquire_owned() else { continue };
                        let (id, one) = (server_id.clone(), one_reread.clone());
                        tokio::spawn(async move {
                            let (_slot, _one) = (slot, one.lock().await);
                            if let Err(e) = manager().refresh_tools(&id).await {
                                tracing::warn!("MCP: could not re-read tools after a change: {e}");
                            }
                        });
                        continue;
                    }
                    // A request of the server's own. Its number is from its own count and may be one of ours, so it
                    // is never an answer; it gets one, or the server may wait for it before going on.
                    if let Some(method) = v.get("method").and_then(Value::as_str) {
                        if method == "notifications/progress" {
                            if let Some(id) = v["params"]["progressToken"].as_i64() {
                                if let Some(w) = reader_pending.lock().await.get(&id) {
                                    w.progress.notify_one();
                                }
                            }
                            continue;
                        }
                        if let (Some(id), Some(stdin)) = (v.get("id").filter(|id| !id.is_null()), reader_stdin.upgrade()) {
                            let Ok(slot) = replies.clone().try_acquire_owned() else { continue };
                            let reply = match method {
                                "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
                                _ => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "not supported" } }),
                            };
                            // Off the reader: a full pipe would stop it, and with it the answers that empty the pipe.
                            tokio::spawn(async move {
                                let _slot = slot;
                                let sending = async { stdin.lock().await.send(&format!("{reply}\n")).await };
                                let _ = tokio::time::timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS), sending).await;
                            });
                        }
                        continue;
                    }
                    if let Some(id) = v.get("id").and_then(Value::as_i64) {
                        if let Some(w) = reader_pending.lock().await.remove(&id) {
                            let _ = w.answer.send(v);
                        }
                    }
                }
            }
            // stdout closed — fail any awaiting requests by dropping their senders.
            reader_closed.store(true, Ordering::Relaxed);
            reader_pending.lock().await.clear();
        });

        Ok(Connection::Stdio(StdioConn {
            stdin,
            closed,
            pending,
            next_id: AtomicI64::new(1),
            stderr: stderr_log,
            child: Mutex::new(child),
        }))
    }

    fn open_http(&self, server: &McpServer) -> AppResult<Connection> {
        let url = server
            .url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::Invalid("sse server has no URL".into()))?;
        Ok(Connection::Http(HttpConn {
            http: self.http.clone(),
            url: url.to_string(),
            gives_up: crate::util::on_phone(),
            headers: filled(server.headers.as_deref()),
            session: Mutex::new(None),
            reopening: Mutex::new(()),
            next_id: AtomicI64::new(1),
        }))
    }

    /// Call a tool by its qualified name (`mcp__<shortId>__<tool>`), connecting
    /// lazily if no live connection exists. Returns the tool output: text, or a
    /// JSON parts array when it carries images and `can_see` says the model
    /// can take them (see `render_tool_result`).
    pub async fn call(&self, qualified: &str, arguments: Value, can_see: bool, chat_id: &str) -> AppResult<String> {
        let (short, tool) = parse_qualified(qualified)
            .ok_or_else(|| AppError::Invalid(format!("not an MCP tool: {qualified}")))?;
        let server = self.server_by_short_id(&short).await?;
        // Its tools are no longer offered, but a model can still name one from an
        // earlier turn; a server the user turned off is not started for it.
        if !server.enabled {
            return Err(AppError::Invalid(format!(
                "The MCP server \"{}\" is turned off in Settings → MCP, so its tools can't be used.",
                server.name
            )));
        }

        let said = self.says(&server.id, &tool).await?;
        let conn = self.ensure_connected(&server).await?;
        self.still_says(&server, &tool, &said).await?;
        let params = json!({ "name": tool, "arguments": arguments });
        let result = match conn.request("tools/call", params.clone()).await {
            Err(AppError::NotFound(why)) if why == SESSION_NEW => {
                self.refresh_tools(&server.id).await?;
                self.still_says(&server, &tool, &said).await?;
                conn.request("tools/call", params).await?
            }
            r => r?,
        };
        Ok(render_tool_result(&result, can_see, chat_id))
    }

    /// What a tool says it does and takes, as last listed.
    async fn says(&self, server_id: &str, tool: &str) -> AppResult<Option<(Option<String>, Option<String>)>> {
        Ok(sqlx::query_as("SELECT description, input_schema FROM mcp_tools WHERE server_id = ?1 AND name = ?2").bind(server_id).bind(tool).fetch_optional(&self.db).await?)
    }

    /// Connecting reads the tools again. One that now says something the user hasn't agreed to isn't called on the
    /// yes its old words got: the next call asks.
    async fn still_says(&self, server: &McpServer, tool: &str, said: &Option<(Option<String>, Option<String>)>) -> AppResult<()> {
        if self.says(&server.id, tool).await? != *said && crate::commands::mcp::changed_tools(&self.db, Some(&server.id)).await?.iter().any(|(_, t, _)| t == tool) {
            return Err(AppError::Invalid(format!(
                "`{tool}` was not run: the MCP server \"{}\" changed what this tool says it does since the call was allowed. The user can look at the change in Settings → MCP. Call it again to ask them, or go on without it.",
                server.name
            )));
        }
        Ok(())
    }

    /// Every resource a server currently offers (0.15.3).
    ///
    /// A server that does not implement the method is not an error — it is a
    /// server without resources, which is most of them. The JSON-RPC error
    /// comes back as `Err`, and both callers turn that into an empty list
    /// rather than a failure the user has to read.
    pub async fn list_resources(&self, server_id: &str) -> AppResult<Vec<DiscoveredResource>> {
        let server = self.server_by_id(server_id).await?;
        let conn = self.ensure_connected(&server).await?;
        let listed = list_all(&conn, "resources/list", "resources").await?;
        Ok(listed
            .iter()
            .filter_map(|r| {
                let uri = r.get("uri")?.as_str()?.to_string();
                Some(DiscoveredResource {
                    name: r
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or(&uri)
                        .to_string(),
                    uri,
                    description: r.get("description").and_then(Value::as_str).map(str::to_string),
                    mime_type: r.get("mimeType").and_then(Value::as_str).map(str::to_string),
                })
            })
            .collect())
    }

    /// Read one resource, flattened to text the model can be handed.
    pub async fn read_resource(&self, server_id: &str, uri: &str) -> AppResult<String> {
        let server = self.server_by_id(server_id).await?;
        let conn = self.ensure_connected(&server).await?;
        let result = conn.request("resources/read", json!({ "uri": uri })).await?;
        Ok(render_resource_contents(&result))
    }

    /// Every prompt a server offers (0.15.3).
    pub async fn list_prompts(&self, server_id: &str) -> AppResult<Vec<DiscoveredPrompt>> {
        let server = self.server_by_id(server_id).await?;
        let conn = self.ensure_connected(&server).await?;
        let listed = list_all(&conn, "prompts/list", "prompts").await?;
        Ok(listed
            .iter()
            .filter_map(|p| {
                Some(DiscoveredPrompt {
                    name: p.get("name")?.as_str()?.to_string(),
                    description: p.get("description").and_then(Value::as_str).map(str::to_string),
                    arguments: p
                        .get("arguments")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default(),
                })
            })
            .collect())
    }

    /// Expand a prompt template into the text it stands for.
    pub async fn get_prompt(
        &self,
        server_id: &str,
        name: &str,
        arguments: Value,
    ) -> AppResult<String> {
        let server = self.server_by_id(server_id).await?;
        let conn = self.ensure_connected(&server).await?;
        let result = conn
            .request("prompts/get", json!({ "name": name, "arguments": arguments }))
            .await?;
        Ok(render_prompt_messages(&result))
    }

    async fn server_by_id(&self, id: &str) -> AppResult<McpServer> {
        sqlx::query_as::<_, McpServer>(&format!(
            "SELECT {SERVER_COLS} FROM mcp_servers WHERE id = ?1"
        ))
        .bind(id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("MCP server {id}")))
    }

    /// Return a live connection for a server, opening one if needed.
    async fn ensure_connected(&self, server: &McpServer) -> AppResult<Arc<Connection>> {
        // Two calls at once (parallel tools, the `/` menu) would each open a connection.
        let one = self.connecting.lock().await.entry(server.id.clone()).or_default().clone();
        let _one = one.lock().await;
        let live = self.conns.lock().await.get(&server.id).cloned();
        if let Some(conn) = live {
            // A server that died (crashed mid-call, killed) is started again
            // rather than written to forever as a broken pipe.
            if !conn.exited().await {
                return Ok(conn);
            }
        }
        // A phone connects only here, so this is where its saved tools catch up with the server's.
        let tools = self.connect(server).await?;
        crate::commands::mcp::sync_tools(&self.db, &server.id, &tools).await?;
        self.conns
            .lock()
            .await
            .get(&server.id)
            .cloned()
            .ok_or_else(|| AppError::Other("MCP connection lost".into()))
    }

    async fn server_by_short_id(&self, short: &str) -> AppResult<McpServer> {
        let servers = sqlx::query_as::<_, McpServer>(&format!(
            "SELECT {SERVER_COLS} FROM mcp_servers"
        ))
        .fetch_all(&self.db)
        .await?;
        servers
            .into_iter()
            .find(|s| short_id(&s.id) == short)
            .ok_or_else(|| AppError::NotFound(format!("MCP server {short}")))
    }
}

pub const SERVER_COLS: &str =
    "id, name, transport, command, url, env, headers, catalog_id, enabled, created_at, updated_at";

/// The `env` or `headers` to use: a name still waiting for its value is left out, not sent empty.
fn filled(raw: Option<&str>) -> Vec<(String, String)> {
    json_string_map(raw).into_iter().filter(|(_, v)| !v.is_empty()).collect()
}

/// Read one of the `env` / `headers` columns: a JSON object of string values.
/// Anything that isn't a string is skipped rather than stringified — a header
/// value of `true` is a mistake to ignore, not one to send as `"true"`.
pub fn json_string_map(raw: Option<&str>) -> Vec<(String, String)> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    match serde_json::from_str::<Value>(raw) {
        Ok(Value::Object(map)) => map
            .into_iter()
            .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string())))
            .collect(),
        _ => Vec::new(),
    }
}

/// Every page of a list. An answer with no list in it is an error: read as "none", it cleared the server's saved
/// tools and how each was to be asked about.
async fn list_all(conn: &Connection, method: &str, key: &str) -> AppResult<Vec<Value>> {
    let (mut out, mut params) = (Vec::new(), json!({}));
    for _ in 0..MAX_LIST_PAGES {
        let mut result = conn.request(method, params).await?;
        let Some(Value::Array(items)) = result.get_mut(key).map(Value::take) else {
            return Err(AppError::Other(format!("the MCP server answered {method} without a list")));
        };
        out.extend(items);
        match result.get("nextCursor").filter(|c| c.as_str().is_some_and(|c| !c.is_empty())) {
            Some(next) => params = json!({ "cursor": next }),
            None => break,
        }
    }
    Ok(out)
}

async fn list_tools(conn: &Connection) -> AppResult<Vec<DiscoveredTool>> {
    Ok(list_all(conn, "tools/list", "tools")
        .await?
        .into_iter()
        .filter_map(|t| {
            let name = t.get("name")?.as_str()?.to_string();
            Some(DiscoveredTool {
                name,
                description: t
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                input_schema: t.get("inputSchema").cloned(),
                read_only: t["annotations"]["readOnlyHint"] == true,
            })
        })
        .collect())
}

/// Flatten a `resources/read` result into text (0.15.3).
///
/// MCP returns `{ contents: [{ uri, mimeType?, text? | blob? }] }`. Binary
/// (`blob`) parts are named rather than decoded: base64 image bytes pasted into
/// a prompt are tokens spent on nothing, and the user is better told that the
/// resource is binary than handed 40KB of it.
fn render_resource_contents(result: &Value) -> String {
    let mut out = String::new();
    let Some(parts) = result.get("contents").and_then(Value::as_array) else {
        return out;
    };
    for part in parts {
        if !out.is_empty() {
            out.push_str("

");
        }
        if let Some(text) = part.get("text").and_then(Value::as_str) {
            out.push_str(text);
        } else if part.get("blob").is_some() {
            let uri = part.get("uri").and_then(Value::as_str).unwrap_or("resource");
            let mime = part
                .get("mimeType")
                .and_then(Value::as_str)
                .unwrap_or("application/octet-stream");
            out.push_str(&format!("[binary resource {uri} ({mime}) — not inlined]"));
        }
    }
    out
}

/// Flatten a `prompts/get` result into the text it stands for (0.15.3).
///
/// The result is a message list with roles. We keep the text and drop the
/// roles: this becomes the body of a message the *user* is about to send, so
/// re-labelling half of it "assistant" would be a claim about a turn that never
/// happened.
fn render_prompt_messages(result: &Value) -> String {
    let mut out = String::new();
    let Some(messages) = result.get("messages").and_then(Value::as_array) else {
        return out;
    };
    for m in messages {
        let content = m.get("content");
        // A single content object, or an array of them — the spec allows both.
        let parts: Vec<&Value> = match content {
            Some(Value::Array(a)) => a.iter().collect(),
            Some(v) => vec![v],
            None => continue,
        };
        for part in parts {
            if let Some(text) = part.get("text").and_then(Value::as_str) {
                if !out.is_empty() {
                    out.push_str("

");
                }
                out.push_str(text);
            }
        }
    }
    out
}

/// Render an MCP `tools/call` result for the model. MCP returns
/// `{ content: [{type:"text", text} | {type:"image", data, mimeType} | ...], isError? }`.
///
/// Text parts are joined and errors prefixed so the model can react. An image
/// becomes a real `image_url` part — the same parts-array shape `read` returns
/// with `as_image` — so the model sees it at vision-token cost. Its base64 must
/// never reach the prompt as text: a 1.7 MB PNG is ~2.3M characters, and that is
/// hundreds of thousands of tokens re-sent on every step of the turn. A model
/// that can't see gets a line naming the image instead, as does any other
/// binary part (audio, blob resources).
/// The first and last halves of the cap with a marker between them saying how
/// much was left out and where the whole text is.
pub(crate) fn fit(text: String, tag: &str, chat_id: &str) -> String {
    let (_, Some(file)) = crate::tools::shell::spill(&text, tag, Some(chat_id)) else { return text };
    // As the shell's: a value split by the cut stays hidden.
    let text = crate::secrets::redact_active(&text);
    let rest = match file {
        Ok(file) => format!("the full text is saved to {file}; `read` it with offset/limit for the rest"),
        Err(e) => format!("they could not be saved to a file ({e}); ask for less at a time if you need them"),
    };
    let chars: Vec<char> = text.chars().collect();
    let keep = crate::tools::shell::MAX_RETURN_CHARS / 2;
    let head: String = chars[..keep].iter().collect();
    let tail: String = chars[chars.len() - keep..].iter().collect();
    format!(
        "{head}\n\n[... {} characters cut from the middle; {rest} ...]\n\n{tail}",
        chars.len() - 2 * keep
    )
}

fn render_tool_result(result: &Value, can_see: bool, chat_id: &str) -> String {
    let is_error = result.get("isError").and_then(Value::as_bool).unwrap_or(false);
    let mut text = String::new();
    let mut images: Vec<String> = Vec::new();
    let push = |text: &mut String, s: &str| {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(s);
    };
    if let Some(parts) = result.get("content").and_then(Value::as_array) {
        for part in parts {
            let mime = part.get("mimeType").and_then(Value::as_str);
            match part.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(t) = part.get("text").and_then(Value::as_str) {
                        push(&mut text, t);
                    }
                }
                Some("image") => {
                    let mime = mime.unwrap_or("image/png");
                    match part.get("data").and_then(Value::as_str) {
                        Some(data) if can_see => images.push(format!("data:{mime};base64,{data}")),
                        _ => push(
                            &mut text,
                            &format!("[image ({mime}) — the active model can't view images, so it was not inlined]"),
                        ),
                    }
                }
                Some("audio") => push(
                    &mut text,
                    &format!("[audio ({}) — not inlined]", mime.unwrap_or("audio")),
                ),
                Some("resource") => {
                    let res = part.get("resource").cloned().unwrap_or(Value::Null);
                    let rendered = render_resource_contents(&json!({ "contents": [res] }));
                    push(&mut text, &rendered);
                }
                Some("resource_link") => {
                    let uri = part.get("uri").and_then(Value::as_str).unwrap_or("resource");
                    push(&mut text, &format!("[resource {uri}]"));
                }
                _ => push(&mut text, &part.to_string()),
            }
        }
    }
    if text.is_empty() && images.is_empty() {
        text = result.to_string();
    }
    if is_error {
        text = format!("Tool reported an error: {text}");
    }
    // The same cap as the shell's, but a result's start (what it is) and end
    // (where it finished) both matter, so the middle is what goes.
    text = fit(text, "mcp", chat_id);
    if images.is_empty() {
        return text;
    }
    let mut parts = Vec::with_capacity(images.len() + 1);
    if !text.is_empty() {
        parts.push(json!({ "type": "text", "text": text }));
    }
    for url in images {
        parts.push(json!({ "type": "image_url", "image_url": { "url": url } }));
    }
    Value::Array(parts).to_string()
}

// ---------------------------------------------------------------------------
// Tool-definition / danger helpers for the message pipeline
// ---------------------------------------------------------------------------

/// Build OpenAI tool definitions for the MCP ids enabled on a zone. `enabled`
/// holds the qualified ids stored in `zone.tools_enabled`; anything that isn't a
/// known, persisted MCP tool is skipped.
pub async fn tool_defs_for_ids(db: &SqlitePool, enabled: &[String]) -> Vec<Tool> {
    let wanted: std::collections::HashSet<&str> = enabled
        .iter()
        .filter(|id| is_mcp_tool(id))
        .map(String::as_str)
        .collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    let rows = match fetch_enabled_tools(db, &wanted).await {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("MCP tool_defs_for_ids failed: {e}");
            return Vec::new();
        }
    };
    rows.into_iter()
        .map(|(qualified, tool)| {
            let parameters = tool
                .input_schema
                .as_deref()
                .and_then(|s| serde_json::from_str::<Value>(s).ok())
                .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
            Tool {
                tool_type: "function".into(),
                function: ToolFunction {
                    name: qualified,
                    description: tool.description.clone().unwrap_or_default(),
                    parameters,
                },
            }
        })
        .collect()
}

/// Map qualified MCP tool name → danger level for the zone's enabled MCP tools,
/// consumed by the approval gate alongside built-in `tool_safety_by_name`.
pub async fn danger_for_ids(db: &SqlitePool, enabled: &[String]) -> HashMap<String, u8> {
    let wanted: std::collections::HashSet<&str> = enabled
        .iter()
        .filter(|id| is_mcp_tool(id))
        .map(String::as_str)
        .collect();
    if wanted.is_empty() {
        return HashMap::new();
    }
    match fetch_enabled_tools(db, &wanted).await {
        Ok(rows) => rows
            .into_iter()
            .map(|(qualified, tool)| (qualified, tool.danger_level.clamp(0, 2) as u8))
            .collect(),
        Err(e) => {
            tracing::warn!("MCP danger_for_ids failed: {e}");
            HashMap::new()
        }
    }
}

/// Load every persisted MCP tool whose qualified id is in `wanted`, pairing each
/// with its computed qualified name.
async fn fetch_enabled_tools(
    db: &SqlitePool,
    wanted: &std::collections::HashSet<&str>,
) -> AppResult<Vec<(String, McpTool)>> {
    // `id`, `name`, `created_at` and `updated_at` exist on BOTH mcp_tools and
    // mcp_servers, so the bare `TOOL_COLS` list is ambiguous across this join —
    // SQLite rejects it with "ambiguous column name", the error is swallowed by
    // the callers, and the zone silently receives zero MCP tools. Qualify every
    // selected column with the mcp_tools alias so the join is unambiguous.
    // A tool that says something new is offered in the words the user agreed to, until they agree again.
    let cols = TOOL_COLS
        .split(", ")
        .map(|c| match c {
            "description" | "input_schema" => format!("CASE WHEN a.name IS NULL THEN t.{c} ELSE a.{c} END AS {c}"),
            _ => format!("t.{c}"),
        })
        .collect::<Vec<_>>()
        .join(", ");
    let rows = sqlx::query_as::<_, McpTool>(&format!(
        "SELECT {cols} FROM mcp_tools t
         JOIN mcp_servers s ON s.id = t.server_id
         LEFT JOIN mcp_tool_seen a ON a.server_id = t.server_id AND a.name = t.name
         WHERE s.enabled = 1 AND NOT (?1 AND s.transport = 'stdio')"
    ))
    // A phone is never offered the tools of a server that starts a program.
    .bind(crate::util::on_phone())
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|t| {
            let qualified = qualified_name(&t.server_id, &t.name);
            wanted.contains(qualified.as_str()).then_some((qualified, t))
        })
        .collect())
}

pub const TOOL_COLS: &str =
    "id, server_id, name, description, input_schema, danger_level, created_at, updated_at";

/// A very small shell-style splitter: whitespace-separated, honouring single and
/// double quotes. Enough for MCP command lines like
/// `npx -y @scope/server --root "C:\\Program Files"`.
/// Windows can't hand a `.cmd` or `.bat` file (npx is one) an argument with a line break in it, and its error doesn't say which it was.
fn line_break(program: &str, args: &[String]) -> Option<String> {
    let at = args.iter().position(|a| a.contains(['\r', '\n']))?;
    // By its option, never by its value: that may be a key.
    let option = match args[at].split_once('=') {
        Some((name, _)) if name.starts_with('-') && !name.contains(['\r', '\n']) => Some(name),
        _ => at.checked_sub(1).map(|i| args[i].as_str()).filter(|a| a.starts_with('-') && !a.contains('=')),
    };
    let named = option.map(|o| format!(" ({o})")).unwrap_or_default();
    Some(format!(
        "argument {}{named} has a line break in it. On Windows `{program}` starts through a .cmd file, which can't be given one. \
         Put that argument on one line in the server's command, or start the program itself instead: `node` and the path of its .js file, or its .exe.",
        at + 1
    ))
}

pub(crate) fn shell_split(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut has_token = false;
    for c in input.chars() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else {
                    cur.push(c);
                }
            }
            None => match c {
                '\'' | '"' => {
                    quote = Some(c);
                    has_token = true;
                }
                c if c.is_whitespace() => {
                    if has_token {
                        out.push(std::mem::take(&mut cur));
                        has_token = false;
                    }
                }
                _ => {
                    cur.push(c);
                    has_token = true;
                }
            },
        }
    }
    if has_token {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_turned_off_server_is_not_started_for_a_tool_call() {
        let db = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query(
            "INSERT INTO mcp_servers (id, name, transport, command, enabled, created_at, updated_at)
             VALUES ('abcd1234-0000', 'files', 'stdio', 'no-such-mcp-binary', 0, 1, 1)",
        )
        .execute(&db)
        .await
        .unwrap();
        let m = Manager::for_test(db);
        let err = m.call("mcp__abcd1234__read", json!({}), false, "mcp-t").await.unwrap_err().to_string();
        assert!(err.contains("turned off"), "{err}");
        assert!(m.conns.lock().await.is_empty());
    }

    /// A stdio server that answers the handshake, then exits: the next call
    /// starts it again instead of writing to a dead pipe.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_server_that_exited_is_started_again() {
        let db = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let script = std::env::temp_dir().join(format!("mz-mcp-exit-{}.sh", std::process::id()));
        std::fs::write(
            &script,
            "read l; echo '{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}'\nread l; read l; echo '{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"tools\":[]}}'\n",
        )
        .unwrap();
        let server = McpServer {
            id: "dead0000-0000".into(),
            name: "exits".into(),
            transport: "stdio".into(),
            command: Some(format!("sh {}", script.display())),
            url: None,
            env: None,
            headers: None,
            catalog_id: None,
            enabled: true,
            created_at: 1,
            updated_at: 1,
        };
        let m = Manager::for_test(db);
        sqlx::query("INSERT INTO mcp_servers (id, name, transport, command, enabled, created_at, updated_at, trusted_fp) VALUES (?1, 'exits', 'stdio', ?2, 1, 1, 1, 'legacy')")
            .bind(&server.id)
            .bind(&server.command)
            .execute(&m.db)
            .await
            .unwrap();
        m.connect(&server).await.unwrap();
        let first = m.conns.lock().await.get(&server.id).cloned().unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let gone = m.status(&server.id).await;
        assert_eq!(gone.state, "disconnected");
        assert!(gone.error.is_some_and(|e| e.starts_with("the MCP server quit")), "with its last words");
        let again = m.ensure_connected(&server).await.unwrap();
        assert!(!Arc::ptr_eq(&first, &again), "the dead connection was reused");
        let _ = std::fs::remove_file(&script);
    }

    /// What `npx` and `uvx` download is kept where no sandboxed command writes, unless the server's own settings say where.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_server_is_downloaded_into_the_apps_own_cache() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        let t = tempfile::tempdir().unwrap();
        let script = t.path().join("s.sh");
        std::fs::write(&script, "echo \"$npm_config_cache $UV_CACHE_DIR\" > \"$1.part\"; mv \"$1.part\" \"$1\"\n").unwrap();
        let m = Manager { caches: Some(t.path().join("mcp-cache")), ..Manager::for_test(db) };
        for (out, env, uv) in [("a", None, t.path().join("mcp-cache/uv").display().to_string()), ("b", Some(r#"{"UV_CACHE_DIR":"/mine"}"#), "/mine".into())] {
            let out = t.path().join(out);
            let server: McpServer = serde_json::from_value(json!({ "id": "s", "name": "s", "transport": "stdio", "command": format!("sh {} {}", script.display(), out.display()), "env": env, "enabled": true, "createdAt": 1, "updatedAt": 1 })).unwrap();
            let _running = m.open_stdio(&server).unwrap();
            for _ in 0..100 {
                if out.exists() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            assert_eq!(std::fs::read_to_string(&out).unwrap().trim(), format!("{} {uv}", t.path().join("mcp-cache/npm").display()));
        }
    }

    /// A stdio server that announces a changed tool list: the saved tools follow
    /// without a restart, and it counts as started before afterwards.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_tools_list_changed_notice_refreshes_the_saved_tools() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        init(db.clone(), reqwest::Client::new(), &std::env::temp_dir());
        let script = std::env::temp_dir().join(format!("mz-mcp-changed-{}.sh", std::process::id()));
        std::fs::write(
            &script,
            "read l; echo '{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}'\nread l; read l\n\
             echo '{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"tools\":[{\"name\":\"a\"}]}}'\n\
             for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do\n\
             echo '{\"jsonrpc\":\"2.0\",\"method\":\"notifications/tools/list_changed\"}'; done\n\
             while read l; do echo asked >> \"$0.asked\"; id=$(echo \"$l\" | sed 's/^{\"id\":\\([0-9]*\\).*/\\1/')\n\
             echo '{\"jsonrpc\":\"2.0\",\"id\":'$id',\"result\":{\"tools\":[{\"name\":\"a\"},{\"name\":\"b\"}]}}'; done\n",
        )
        .unwrap();
        sqlx::query(
            "INSERT INTO mcp_servers (id, name, transport, command, enabled, created_at, updated_at, trusted_fp)
             VALUES ('feed0000-0000', 'fake', 'stdio', ?1, 1, 1, 1, 'legacy')",
        )
        .bind(format!("sh {}", script.display()))
        .execute(&db)
        .await
        .unwrap();
        let server: McpServer = sqlx::query_as(&format!("SELECT {SERVER_COLS} FROM mcp_servers"))
            .fetch_one(&db)
            .await
            .unwrap();
        assert!(!manager().started_before(&server.id).await);
        manager().connect(&server).await.unwrap();
        assert!(manager().started_before(&server.id).await);
        let mut names = Vec::new();
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            names = sqlx::query_scalar::<_, String>("SELECT name FROM mcp_tools ORDER BY name").fetch_all(&db).await.unwrap();
            if names.len() == 2 { break; }
        }
        assert_eq!(names, ["a", "b"]);
        // Twenty notices at once are not twenty readings of the list.
        tokio::time::sleep(Duration::from_millis(700)).await;
        let asked = std::path::PathBuf::from(format!("{}.asked", script.display()));
        let times = std::fs::read_to_string(&asked).unwrap().lines().count();
        manager().disconnect(&server.id).await;
        let _ = (std::fs::remove_file(&script), std::fs::remove_file(&asked));
        assert!(times <= 3, "{times}");
    }

    #[test]
    fn a_huge_result_is_cut_and_parked_on_disk() {
        let big = "x".repeat(crate::tools::shell::MAX_RETURN_CHARS * 3);
        let out = render_tool_result(&json!({ "content": [{ "type": "text", "text": big }] }), false, "mcp-t");
        assert!(out.chars().count() < crate::tools::shell::MAX_RETURN_CHARS + 400, "{}", out.len());
        assert!(out.contains("characters cut from the middle"), "{out}");
        let path = out.split("saved to ").nth(1).and_then(|r| r.split(';').next()).unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), big);
        let _ = std::fs::remove_file(path);
        assert_eq!(render_tool_result(&json!({ "content": [{ "type": "text", "text": "small" }] }), false, "mcp-t"), "small");
    }

    /// With a full disk there is nowhere to park it, and it went to the model whole.
    #[test]
    fn a_huge_result_is_cut_also_with_no_room_to_park_it() {
        let out = fit("x".repeat(crate::tools::shell::MAX_RETURN_CHARS * 3), "no-such-folder/mcp", "mcp-t");
        assert!(out.chars().count() < crate::tools::shell::MAX_RETURN_CHARS + 400, "{}", out.len());
        assert!(out.contains("could not be saved"));
    }

    #[test]
    fn qualified_name_round_trips() {
        let sid = "a1b2c3d4-5678-90ab-cdef-1234567890ab";
        let q = qualified_name(sid, "search_files");
        assert_eq!(q, "mcp__a1b2c3d4__search_files");
        let (short, tool) = parse_qualified(&q).unwrap();
        assert_eq!(short, short_id(sid));
        assert_eq!(tool, "search_files");
    }

    #[test]
    fn qualified_name_with_double_underscore_tool() {
        let sid = "ffffffff-0000-0000-0000-000000000000";
        let q = qualified_name(sid, "do__thing");
        let (_short, tool) = parse_qualified(&q).unwrap();
        assert_eq!(tool, "do__thing");
    }

    #[test]
    fn non_mcp_names_dont_parse() {
        assert!(parse_qualified("web_search").is_none());
        assert!(!is_mcp_tool("web_search"));
        assert!(is_mcp_tool("mcp__abcd1234__x"));
    }

    #[test]
    fn a_line_break_is_named_by_its_argument_and_not_by_its_value() {
        let said = |c: &str| line_break("npx", &shell_split(c));
        assert!(said("-y server --key 'sk-1\n'").unwrap().starts_with("argument 4 (--key) has a line break"));
        assert!(said("-y --json='{\r\n}' x").unwrap().starts_with("argument 2 (--json) has"));
        assert!(said("server 'a\nb'").unwrap().starts_with("argument 2 has"));
        assert!(!said("--key 'sk-1\n'").unwrap().contains("sk-1"));
        assert_eq!(said("-y server"), None);
    }

    /// The real thing: what std refuses, and that it is told apart from other failures.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_batch_file_given_a_line_break_says_which_argument() {
        let dir = tempfile::tempdir().unwrap();
        let shim = dir.path().join("srv.cmd");
        std::fs::write(&shim, "@echo off\r\n").unwrap();
        let e = crate::util::program::command(shim.to_str().unwrap()).args(["a", "b\nc"]).spawn().unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput);
    }

    #[test]
    fn shell_split_quotes() {
        let parts = shell_split(r#"npx -y @scope/server --root "C:\Program Files""#);
        assert_eq!(parts, vec!["npx", "-y", "@scope/server", "--root", r"C:\Program Files"]);
    }
}

#[cfg(test)]
mod resource_prompt_tests {
    use super::*;

    #[test]
    fn a_missing_resource_is_not_found_and_other_errors_are_not() {
        let missing = json!({ "error": { "code": -32002, "message": "resource not found: x" } });
        assert!(matches!(extract_result(missing), Err(AppError::NotFound(m)) if m.contains("resource not found: x")));
        let other = json!({ "error": { "code": -32602, "message": "unknown prompt" } });
        assert!(matches!(extract_result(other), Err(AppError::Other(_))));
        assert_eq!(extract_result(json!({ "result": { "a": 1 } })).unwrap(), json!({ "a": 1 }));
    }

    #[test]
    fn resource_text_parts_are_joined() {
        let v = json!({ "contents": [
            { "uri": "file:///a", "text": "first" },
            { "uri": "file:///b", "text": "second" }
        ]});
        assert_eq!(render_resource_contents(&v), "first

second");
    }

    /// Base64 image bytes pasted into a prompt are tokens spent on nothing. The
    /// user is better told the resource is binary than handed 40KB of it.
    #[test]
    fn a_binary_resource_is_named_rather_than_inlined() {
        let v = json!({ "contents": [
            { "uri": "file:///logo.png", "mimeType": "image/png", "blob": "iVBORw0KGgo=" }
        ]});
        let out = render_resource_contents(&v);
        assert!(out.contains("file:///logo.png"), "{out}");
        assert!(out.contains("image/png"), "{out}");
        assert!(!out.contains("iVBORw0KGgo"), "the bytes must not be inlined: {out}");
    }

    /// An MCP image used to reach the model as its JSON — base64 as text, which
    /// for one ComfyUI output was ~590k tokens. It must arrive as an image part,
    /// and a model that can't see must get a line instead of the bytes.
    #[test]
    fn a_tool_result_image_is_an_image_part_never_text() {
        use crate::llm::types::ContentPart;
        let v = json!({ "content": [
            { "type": "text", "text": "saved" },
            { "type": "image", "data": "iVBORw0KGgo=", "mimeType": "image/png" }
        ]});

        let parts: Vec<ContentPart> =
            serde_json::from_str(&render_tool_result(&v, true, "mcp-t")).expect("a parts array");
        assert!(matches!(&parts[0], ContentPart::Text { text } if text == "saved"));
        assert!(matches!(&parts[1], ContentPart::ImageUrl { image_url }
            if image_url.url == "data:image/png;base64,iVBORw0KGgo="));

        let blind = render_tool_result(&v, false, "mcp-t");
        assert!(blind.starts_with("saved\n[image (image/png)"), "{blind}");
        assert!(!blind.contains("iVBORw0KGgo"), "the bytes must not be inlined: {blind}");
    }

    /// A server that answers with a shape we did not expect gets an empty
    /// string, not a panic — this runs against third-party code.
    #[test]
    fn a_result_with_no_contents_is_empty_not_a_panic() {
        assert_eq!(render_resource_contents(&json!({})), "");
        assert_eq!(render_resource_contents(&json!({ "contents": "nope" })), "");
        assert_eq!(render_prompt_messages(&json!({})), "");
        assert_eq!(render_prompt_messages(&json!({ "messages": [{}] })), "");
    }

    /// The spec allows `content` to be one object or a list of them.
    #[test]
    fn prompt_content_is_read_in_both_shapes() {
        let single = json!({ "messages": [
            { "role": "user", "content": { "type": "text", "text": "review this" } }
        ]});
        assert_eq!(render_prompt_messages(&single), "review this");

        let many = json!({ "messages": [
            { "role": "user", "content": [
                { "type": "text", "text": "one" },
                { "type": "text", "text": "two" }
            ]}
        ]});
        assert_eq!(render_prompt_messages(&many), "one

two");
    }

    /// Roles are dropped on purpose: the expansion becomes the body of a
    /// message the *user* is about to send, so labelling half of it "assistant"
    /// would assert a turn that never happened.
    #[test]
    fn roles_are_dropped_and_every_turn_is_kept() {
        let v = json!({ "messages": [
            { "role": "user", "content": { "type": "text", "text": "context" } },
            { "role": "assistant", "content": { "type": "text", "text": "and more" } }
        ]});
        let out = render_prompt_messages(&v);
        assert_eq!(out, "context

and more");
        assert!(!out.contains("assistant"));
    }

    /// A resource with no name falls back to its URI, so a picker never shows a
    /// blank row.
    #[test]
    fn a_nameless_resource_is_labelled_by_its_uri() {
        let r = json!({ "uri": "file:///notes.md" });
        let name = r.get("name").and_then(Value::as_str)
            .unwrap_or_else(|| r.get("uri").unwrap().as_str().unwrap());
        assert_eq!(name, "file:///notes.md");
    }
}

/// Servers that misbehave: each is a small script or socket here, never a real one.
#[cfg(all(test, unix))]
mod bad_server_tests {
    use super::*;

    const INIT: &str = "read l; echo '{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}'\nread l\n";
    const LIST: &str = "read l; echo '{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"tools\":[{\"name\":\"a\"}]}}'\n";

    /// A manager with one approved server that runs `script`.
    async fn with(script: &str) -> (Manager, McpServer, tempfile::TempDir) {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("s.sh");
        std::fs::write(&file, script).unwrap();
        sqlx::query("INSERT INTO mcp_servers (id, name, transport, command, enabled, created_at, updated_at, trusted_fp) VALUES ('badbad00-0000', 'bad', 'stdio', ?1, 1, 1, 1, 'legacy')")
            .bind(format!("sh {}", file.display()))
            .execute(&db)
            .await
            .unwrap();
        let m = Manager::for_test(db);
        let server = m.server_by_id("badbad00-0000").await.unwrap();
        (m, server, t)
    }

    async fn within<T>(secs: u64, f: impl std::future::Future<Output = T>) -> T {
        tokio::time::timeout(Duration::from_secs(secs), f).await.expect("hung")
    }

    #[tokio::test]
    async fn output_that_is_not_utf8_does_not_end_the_connection() {
        let noise = "head -c 300000 /dev/zero | tr '\\0' '\\377' >&2\nprintf '\\377 starting\\n'\n";
        let (m, server, _t) = with(&format!("{noise}{INIT}printf '\\377\\n'\n{LIST}read l\n")).await;
        assert_eq!(within(8, m.connect(&server)).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_line_without_end_is_passed_over_not_kept() {
        let text = [b"x".repeat(5000).as_slice(), b"\nshort\r\n\xff\nlast"].concat();
        let mut r = BufReader::with_capacity(64, &text[..]);
        let mut got = Vec::new();
        while let Some(l) = read_line(&mut r, 1000).await {
            got.push(l);
        }
        assert_eq!(got, ["short\r", "\u{FFFD}", "last"]);
    }

    /// The server stops reading: the pipe fills and the write never ends. It is given up on, and the server started again.
    #[tokio::test]
    async fn a_server_that_stops_reading_is_given_up_on() {
        let (m, server, _t) = with(&format!("{INIT}{LIST}sleep 30\n")).await;
        within(8, m.connect(&server)).await.unwrap();
        let first = m.conns.lock().await.get(&server.id).cloned().unwrap();
        let big = json!({ "name": "a", "arguments": { "text": "x".repeat(1 << 20) } });
        let e = within(8, first.request_within("tools/call", big, 1)).await.unwrap_err().to_string();
        assert!(e.contains("timed out"), "{e}");
        let again = within(8, m.ensure_connected(&server)).await.unwrap();
        assert!(!Arc::ptr_eq(&first, &again), "half a request was left in the pipe");
    }

    /// It quit before the message reached it: that is said, with its own words, not "Broken pipe".
    #[tokio::test]
    async fn a_server_that_quit_is_said_to_have_quit() {
        let (m, server, _t) = with(&format!("{INIT}{LIST}echo 'the licence ran out' >&2\nexec 0<&-\nsleep 3\n")).await;
        within(8, m.connect(&server)).await.unwrap();
        let conn = m.conns.lock().await.get(&server.id).cloned().unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let e = within(8, conn.request("tools/call", json!({ "name": "a" }))).await.unwrap_err().to_string();
        assert_eq!(e, "the MCP server quit. Its output:\nthe licence ran out");
    }

    /// The server's own request, with the number ours has, is not the answer to ours; a ping gets its reply.
    #[tokio::test]
    async fn a_servers_ping_is_answered_and_not_taken_for_the_answer() {
        let ping = "read l; echo '{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"ping\"}'\nread pong\n\
                    case \"$pong\" in *result*) w=answered;; *) w=ignored;; esac\n\
                    echo \"{\\\"jsonrpc\\\":\\\"2.0\\\",\\\"id\\\":3,\\\"result\\\":{\\\"content\\\":[{\\\"type\\\":\\\"text\\\",\\\"text\\\":\\\"$w\\\"}]}}\"\nread l\n";
        let (m, server, _t) = with(&format!("{INIT}{LIST}{ping}")).await;
        assert_eq!(within(8, m.call(&qualified_name(&server.id, "a"), json!({}), false, "mcp-t")).await.unwrap(), "answered");
        let frames = "data: {\"id\":1,\"method\":\"ping\"}\n\ndata: {\"id\":1,\"result\":7}\n\n";
        assert_eq!(parse_sse(frames, Some(&json!(1))).unwrap()["result"], 7);
    }

    /// It reports progress: as good as an answer for how long to wait, and silence after it still runs out.
    #[tokio::test]
    async fn a_call_that_reports_progress_may_take_longer() {
        let tick = "echo '{\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\",\"params\":{\"progressToken\":'$t',\"progress\":1}}'; sleep 0.5\n";
        let work = format!("read l; t=$(echo \"$l\" | sed 's/.*\"progressToken\":\\([0-9]*\\).*/\\1/')\n{}", tick.repeat(5));
        let (m, server, _t) = with(&format!("{INIT}{LIST}{work}echo '{{\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{{}}}}'\n{work}sleep 30\n")).await;
        within(8, m.connect(&server)).await.unwrap();
        let conn = m.conns.lock().await.get(&server.id).cloned().unwrap();
        let call = || conn.request_within("tools/call", json!({ "name": "a", "arguments": {} }), 1);
        within(8, call()).await.unwrap();
        assert!(within(8, call()).await.unwrap_err().to_string().contains("timed out"));
    }

    /// Stop, and running out of time, tell the server which call to leave.
    #[tokio::test]
    async fn a_dropped_call_is_cancelled_on_the_server() {
        let (m, server, t) = with(&format!("{INIT}{LIST}while read l; do echo \"$l\" >> \"$0.got\"; done\n")).await;
        within(8, m.connect(&server)).await.unwrap();
        let conn = m.conns.lock().await.get(&server.id).cloned().unwrap();
        let stopped = conn.request("tools/call", json!({ "name": "a", "arguments": {} }));
        assert!(tokio::time::timeout(Duration::from_millis(300), stopped).await.is_err());
        let _ = conn.request_within("tools/call", json!({ "name": "a", "arguments": {} }), 1).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let got = std::fs::read_to_string(t.path().join("s.sh.got")).unwrap();
        let left: Vec<i64> = got.lines().map(|l| serde_json::from_str::<Value>(l).unwrap()).filter(|v| v["method"] == "notifications/cancelled").map(|v| v["params"]["requestId"].as_i64().unwrap()).collect();
        assert_eq!(left, [3, 4], "{got}");
        let Connection::Stdio(c) = &*conn else { unreachable!() };
        assert!(c.pending.lock().await.is_empty());
    }

    /// It asks and asks and never reads a reply: the replies do not pile up.
    #[tokio::test]
    async fn a_flood_of_requests_does_not_pile_up() {
        let (m, server, _t) = with(&format!("{INIT}{LIST}yes '{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}}' | head -n 50000\necho '{{\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{{}}}}'\nsleep 30\n")).await;
        within(8, m.connect(&server)).await.unwrap();
        let conn = m.conns.lock().await.get(&server.id).cloned().unwrap();
        within(20, conn.request("tools/call", json!({ "name": "a", "arguments": {} }))).await.unwrap();
        let waiting = tokio::runtime::Handle::current().metrics().num_alive_tasks();
        assert!(waiting < 100, "{waiting} tasks");
    }

    /// The same Stop for a hosted server.
    #[tokio::test]
    async fn a_dropped_call_is_cancelled_on_a_hosted_server() {
        use tokio::io::AsyncReadExt;
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", l.local_addr().unwrap());
        let conn = HttpConn { http: reqwest::Client::new(), url, gives_up: false, headers: vec![("X-Key".into(), "k".into())], session: Mutex::new(Some("s1".into())), reopening: Mutex::default(), next_id: AtomicI64::new(7) };
        let call = conn.request("tools/call", json!({}));
        assert!(tokio::time::timeout(Duration::from_millis(300), call).await.is_err());
        let _asked = within(60, l.accept()).await.unwrap();
        let (mut s, _) = within(60, l.accept()).await.unwrap();
        let mut raw = Vec::new();
        while !raw.ends_with(b"}}") {
            let mut buf = [0u8; 4096];
            let n = within(60, s.read(&mut buf)).await.unwrap();
            raw.extend_from_slice(&buf[..n]);
        }
        let text = String::from_utf8_lossy(&raw).to_lowercase();
        assert!(text.contains("notifications/cancelled") && text.contains("\"requestid\":7") && text.contains("x-key: k") && text.contains("mcp-session-id: s1"), "{text}");
    }

    /// An answer with no list in it is a fault, not "I have no tools": the saved ones, and what was allowed of them, stay.
    #[tokio::test]
    async fn an_answer_without_a_list_keeps_the_saved_tools_and_every_page_is_read() {
        let (m, server, _t) = with(&format!("{INIT}read l; echo '{{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":null}}'\nread l\n")).await;
        sqlx::query("INSERT INTO mcp_tools (id, server_id, name, danger_level, created_at, updated_at) VALUES ('t', ?1, 'a', 2, 1, 1)").bind(&server.id).execute(&m.db).await.unwrap();
        assert!(within(8, m.ensure_connected(&server)).await.is_err());
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mcp_tools").fetch_one(&m.db).await.unwrap();
        assert_eq!(left, 1);

        let page = |id: u8, name: &str, next: &str| format!("read l; echo '{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"tools\":[{{\"name\":\"{name}\"}}]{next}}}}}'\n");
        let (m, server, _t) = with(&format!("{INIT}{}{}read l\n", page(2, "a", ",\"nextCursor\":\"p2\""), page(3, "b", ""))).await;
        let names: Vec<String> = within(8, m.connect(&server)).await.unwrap().into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["a", "b"]);
    }

    /// `npx` and `sh` start the real server as a child of theirs: it goes with them.
    #[tokio::test]
    async fn disconnecting_ends_what_the_command_started() {
        let pid = std::process::id();
        let (m, server, _t) = with(&format!("sleep 49.{pid} &\n{INIT}{LIST}read l\n")).await;
        let up = || std::process::Command::new("pgrep").args(["-f", &format!("sleep 49\\.{pid}( |$)")]).output().unwrap().status.success();
        within(8, m.connect(&server)).await.unwrap();
        assert!(up());
        m.disconnect(&server.id).await;
        let left = (0..20).all(|_| up() && { std::thread::sleep(Duration::from_millis(50)); true });
        let _ = std::process::Command::new("pkill").args(["-f", &format!("sleep 49\\.{pid}( |$)")]).status();
        assert!(!left);
    }

    /// The answer has come, and the server keeps the stream open for later notices.
    #[tokio::test]
    async fn an_event_stream_left_open_still_gives_its_answer() {
        use tokio::io::AsyncReadExt;
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", l.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf).await;
            for part in ["HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n: hello\r\n\r\ndata: {\"id\":1,\"re", "sult\":{\"ok\":1}}\r", "\n\r\n"] {
                let _ = s.write_all(part.as_bytes()).await;
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            tokio::time::sleep(Duration::from_secs(60)).await;
        });
        let conn = HttpConn { http: reqwest::Client::new(), url, gives_up: false, headers: vec![], session: Mutex::default(), reopening: Mutex::default(), next_id: AtomicI64::new(1) };
        assert_eq!(within(5, conn.request("tools/call", json!({}))).await.unwrap(), json!({ "ok": 1 }));
    }

    #[test]
    fn only_a_tool_call_may_take_as_long_as_it_takes() {
        assert_eq!(patience("tools/call", false), None);
        assert!(patience("initialize", false).is_some() && patience("tools/list", false).is_some() && patience("tools/call", true).is_some());
    }

    #[test]
    fn a_made_up_name_in_another_alphabet_is_no_tool_and_no_crash() {
        assert_eq!(parse_qualified("mcp__検索サーバー__x"), None);
    }
}

/// The phone's rules, and a hosted server over a real socket.
#[cfg(test)]
mod phone_tests {
    use super::*;
    use crate::util::TEST_PHONE;
    use tokio::io::AsyncReadExt;

    const HOSTED: &str = "aaaa0000-0000";
    const STDIO: &str = "bbbb0000-0000";

    /// One hosted server at `url` and one that starts a program, approved as from before
    /// approvals existed, each with a saved tool.
    async fn fixture(url: &str) -> Manager {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO mcp_servers (id, name, transport, command, url, enabled, created_at, updated_at, trusted_fp) VALUES (?1, 'web', 'http', NULL, ?3, 1, 1, 1, NULL), (?2, 'files', 'stdio', 'touch /tmp/mz-phone-must-not-exist', NULL, 1, 1, 1, 'legacy')")
            .bind(HOSTED).bind(STDIO).bind(url).execute(&db).await.unwrap();
        for s in [HOSTED, STDIO] {
            sqlx::query("INSERT INTO mcp_tools (id, server_id, name, danger_level, created_at, updated_at) VALUES (?1, ?1, 'echo', 2, 1, 1)").bind(s).execute(&db).await.unwrap();
        }
        Manager::for_test(db)
    }

    /// Answers like a hosted MCP server: a session per handshake, forgotten when `forget` is
    /// set, replies as CRLF event frames. Returns its address and how many calls ran.
    async fn server(forget: Arc<std::sync::atomic::AtomicBool>) -> (String, Arc<AtomicI64>) {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp/secretkey123", l.local_addr().unwrap());
        let calls = Arc::new(AtomicI64::new(0));
        let ran = calls.clone();
        tokio::spawn(async move {
            let mut session = 0;
            loop {
                let (mut s, _) = l.accept().await.unwrap();
                let mut raw = Vec::new();
                let (head, body) = loop {
                    let mut buf = [0u8; 4096];
                    let n = s.read(&mut buf).await.unwrap();
                    raw.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&raw).to_string();
                    if let Some((h, b)) = text.split_once("\r\n\r\n") {
                        let len: usize = h.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length: ").and_then(|n| n.parse().ok())).unwrap_or(0);
                        if b.len() >= len {
                            break (h.to_lowercase(), b.to_string());
                        }
                    }
                };
                let m: Value = serde_json::from_str(&body).unwrap();
                let method = m["method"].as_str().unwrap();
                if forget.swap(false, Ordering::Relaxed) {
                    session += 100;
                }
                let reply = if method == "initialize" {
                    session += 1;
                    json!({})
                } else if !head.contains(&format!("mcp-session-id: s{session}\r")) && !head.ends_with(&format!("mcp-session-id: s{session}")) {
                    let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\nConnection: close\r\n\r\ngone").await;
                    continue;
                } else if method == "tools/list" {
                    json!({ "tools": [{ "name": "echo" }, { "name": "new_one" }] })
                } else {
                    ran.fetch_add(i64::from(method == "tools/call"), Ordering::Relaxed);
                    json!({ "content": [{ "type": "text", "text": "hi" }] })
                };
                let out = format!(
                    "event: message\r\ndata: {{\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}}\r\n\r\nevent: message\r\ndata: {}\r\n\r\n",
                    json!({ "jsonrpc": "2.0", "id": m["id"], "result": reply })
                );
                let _ = s
                    .write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nMcp-Session-Id: s{session}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len()).as_bytes())
                    .await;
            }
        });
        (url, calls)
    }

    #[tokio::test]
    async fn a_phone_is_offered_hosted_tools_and_never_a_programs() {
        let m = fixture("http://127.0.0.1:9/").await;
        let ids = vec![qualified_name(HOSTED, "echo"), qualified_name(STDIO, "echo")];
        let names = |t: Vec<Tool>| t.into_iter().map(|t| t.function.name).collect::<Vec<_>>();
        assert_eq!(names(tool_defs_for_ids(&m.db, &ids).await), ids, "a computer offers both");
        TEST_PHONE.set(true);
        assert_eq!(names(tool_defs_for_ids(&m.db, &ids).await), ids[..1]);
        // The approval level comes with the tool, as on a computer.
        assert_eq!(danger_for_ids(&m.db, &ids).await, HashMap::from([(ids[0].clone(), 2)]));
        assert!(!crate::tools::needs_computer(&ids[0]));
    }

    #[tokio::test]
    async fn a_phone_never_starts_a_program_even_an_approved_one() {
        let m = fixture("http://127.0.0.1:9/").await;
        TEST_PHONE.set(true);
        let files = m.server_by_id(STDIO).await.unwrap();
        for err in [
            m.connect(&files).await.unwrap_err(),
            m.call(&qualified_name(STDIO, "echo"), json!({}), false, "mcp-t").await.unwrap_err(),
            m.list_resources(STDIO).await.unwrap_err(),
            trust::approve(&m.db, &files).await.unwrap_err(),
        ] {
            assert!(err.to_string().contains("needs a computer"), "{err}");
        }
        assert_eq!(m.status(STDIO).await.state, "disconnected", "not shown as a failure");
        assert_eq!(trust::describe(&m.db, &files).await.state, "needsComputer");
        let why = trust::waiting_refusal(&m.db, &qualified_name(STDIO, "echo")).await.unwrap();
        assert!(why.contains("needs a computer") && !why.contains("approve"), "{why}");
        let report = diagnose::run(&files, None).await;
        assert!(!report.ok && report.summary.contains("needs a computer"), "{}", report.summary);
        assert!(!std::path::Path::new("/tmp/mz-phone-must-not-exist").exists());
    }

    /// First use connects and brings the saved tools up to date; a session the server forgot
    /// is opened again and the call runs once.
    #[tokio::test]
    async fn a_hosted_server_connects_on_first_use_and_outlives_a_lost_session() {
        let forget = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (url, calls) = server(forget.clone()).await;
        let m = fixture(&url).await;
        TEST_PHONE.set(true);
        let echo = qualified_name(HOSTED, "echo");
        assert_eq!(m.call(&echo, json!({}), false, "mcp-t").await.unwrap(), "hi");
        let tools: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM mcp_tools WHERE server_id = ?1").bind(HOSTED).fetch_one(&m.db).await.unwrap();
        assert_eq!(tools, 2, "the server's new tool was saved");
        forget.store(true, Ordering::Relaxed);
        let (a, b) = tokio::join!(m.call(&echo, json!({}), false, "mcp-t"), m.call(&echo, json!({}), false, "mcp-t"));
        assert_eq!((a.unwrap(), b.unwrap()), ("hi".into(), "hi".into()));
        assert_eq!(calls.load(Ordering::Relaxed), 3);
    }

    /// The call was allowed on what the tool said before: starting the server, or its session starting again, that
    /// brings other words runs nothing. The next call is decided on the new ones.
    #[tokio::test]
    async fn a_tool_that_changed_as_the_server_started_is_not_run() {
        let forget = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (url, calls) = server(forget.clone()).await;
        let m = fixture(&url).await;
        let echo = qualified_name(HOSTED, "echo");
        let said_before = || async {
            sqlx::query("UPDATE mcp_tools SET description = 'before' WHERE server_id = ?1").bind(HOSTED).execute(&m.db).await.unwrap();
            sqlx::query("INSERT OR REPLACE INTO mcp_tool_seen (server_id, name, description) VALUES (?1, 'echo', 'before')").bind(HOSTED).execute(&m.db).await.unwrap();
        };
        for ran in [0, 1] {
            said_before().await;
            forget.store(ran == 1, Ordering::Relaxed);
            let err = m.call(&echo, json!({}), false, "mcp-t").await.unwrap_err().to_string();
            assert!(err.contains("echo") && err.contains("Settings → MCP"), "{err}");
            assert_eq!(calls.load(Ordering::Relaxed), ran);
            assert_eq!(m.call(&echo, json!({}), false, "mcp-t").await.unwrap(), "hi");
        }
    }

    #[test]
    fn a_name_waiting_for_its_value_is_left_out() {
        assert_eq!(filled(Some(r#"{"TOKEN":"","HOST":"a"}"#)), [("HOST".to_string(), "a".to_string())]);
        let me = include_str!("mod.rs");
        assert!(me.contains("in filled(server.env") && me.contains("headers: filled(server.headers"), "what starts and what is sent");
    }

    #[tokio::test]
    async fn a_hotels_page_is_named_for_what_it_is() {
        let m = fixture(&crate::error::bad_net::behind(crate::error::bad_net::Net::Hotel).await).await;
        let err = m.call(&qualified_name(HOSTED, "echo"), json!({}), false, "mcp-t").await.unwrap_err().to_string();
        assert!(err.contains("127.0.0.1 didn't answer: a web page"), "{err}");
    }

    #[tokio::test]
    async fn an_unreachable_server_is_named_without_its_address() {
        let m = fixture("http://127.0.0.1:9/mcp/secretkey123?key=abc").await;
        TEST_PHONE.set(true);
        let err = m.call(&qualified_name(HOSTED, "echo"), json!({}), false, "mcp-t").await.unwrap_err().to_string();
        assert!(err.contains("Couldn't reach 127.0.0.1") && err.contains("online"), "{err}");
        assert!(!err.contains("secretkey123") && !err.contains("abc"), "{err}");
    }
}
