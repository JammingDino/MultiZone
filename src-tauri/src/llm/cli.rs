//! A locally installed agent CLI as a provider (0.19.1): Claude Code or Codex,
//! running on whatever subscription the user signed it into.
//!
//! A provider whose base URL is `cli://claude` or `cli://codex` is not reached
//! over HTTP. The app runs the CLI in print mode, feeds it the conversation on
//! stdin, and translates its JSON event lines into the OpenAI-compatible SSE
//! chunks the stream consumer already reads — so chat, panels, compaction and
//! titles work unchanged.
//!
//! The CLI is used as a model, not as an agent: Claude Code runs with none of
//! its own tools, no user settings and the app's own system prompt; Codex
//! runs read-only.
//!
//! The app's tools reach it over a loopback MCP server, but the app runs them.
//! When the model calls one, the call goes back to the app as an ordinary tool
//! call while the CLI waits on the bridge; the app's own loop runs the tool
//! (approvals, visuals, checkpoints, runaway guards) and its next request
//! delivers the result to the same process. See "Runs that outlive a request".

use crate::error::{AppError, AppResult};
use crate::llm::types::*;
use crate::util::temp_file::TempFile;
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cli {
    Claude,
    Codex,
}

impl Cli {
    pub fn from_base_url(url: &str) -> Option<Cli> {
        match url.trim().trim_end_matches('/').to_ascii_lowercase().as_str() {
            "cli://claude" => Some(Cli::Claude),
            "cli://codex" => Some(Cli::Codex),
            _ => None,
        }
    }

    fn program(self) -> &'static str {
        match self {
            Cli::Claude => "claude",
            Cli::Codex => "codex",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Cli::Claude => "Claude Code",
            Cli::Codex => "Codex",
        }
    }

    /// What the model picker offers. Both CLIs take other names too; these are
    /// the ones that do not go stale. `default` leaves the choice to the CLI.
    pub fn models(self) -> Vec<String> {
        let m: &[&str] = match self {
            Cli::Claude => &["default", "fable", "haiku", "opus", "sonnet"],
            Cli::Codex => &["default"],
        };
        m.iter().map(|s| s.to_string()).collect()
    }
}

/// The model for a small side request (a title, the Smart router's pick) on
/// this provider: Claude Code's smallest, rather than the zone's own.
pub fn side_model(base_url: &str, model: &str) -> String {
    match Cli::from_base_url(base_url) {
        Some(Cli::Claude) => "haiku".into(),
        _ => model.into(),
    }
}

/// With no system prompt Claude Code uses its own, which is long and written
/// for an agent with tools this app never gives it.
fn claude_system(system: String) -> String {
    if system.trim().is_empty() { "You are a helpful assistant.".into() } else { system }
}

/// Splits the system prompt before its per-project tail: the `<env>` block and
/// the repository map after it, which `build_system_snippets` puts last. Claude
/// Code caches its system prompt only whole, so with a working directory in it
/// every new chat wrote the ~20k-token prompt and tool list to cache afresh;
/// with the tail sent at the head of the prompt instead, the rest is read from
/// cache (0.23.3).
fn split_volatile(system: String) -> (String, Option<String>) {
    let at = if system.starts_with("<env>\n") { Some(0) } else { system.rfind("\n\n<env>\n") };
    match at {
        Some(i) => (system[..i].to_string(), Some(system[i..].trim_start().to_string())),
        None => (system, None),
    }
}

/// The conversation as one prompt. A CLI in print mode takes a single message,
/// so earlier turns are written out as a transcript ahead of the last one.
/// Returns (system prompt, prompt).
fn flatten(messages: &[ChatMessage]) -> (String, String) {
    let text = |m: &ChatMessage| crate::llm::responses::text_of(&m.content);
    // Tool results carry only the call id; the transcript names the tool.
    let names: std::collections::HashMap<&str, &str> = messages
        .iter()
        .flat_map(|m| m.tool_calls.iter().flatten())
        .map(|c| (c.id.as_str(), c.function.name.as_str()))
        .collect();
    let system: Vec<String> =
        messages.iter().filter(|m| m.role == "system").map(text).collect();
    let rest: Vec<&ChatMessage> = messages.iter().filter(|m| m.role != "system").collect();

    let mut out = String::new();
    let last_user = rest.iter().rposition(|m| m.role == "user");
    let (history, last) = match last_user {
        Some(i) if i == rest.len() - 1 => (&rest[..i], Some(rest[i])),
        _ => (&rest[..], None),
    };
    if !history.is_empty() {
        out.push_str("<conversation_so_far>\n");
        for m in history {
            let who = match m.role.as_str() {
                "assistant" => "Assistant".to_string(),
                "tool" => {
                    let id = m.tool_call_id.as_deref().unwrap_or("");
                    format!("Result of {}", names.get(id).copied().unwrap_or("a tool"))
                }
                _ => "User".to_string(),
            };
            let mut body = text(m);
            let n = image_blocks(m).len();
            if n > 0 {
                body.push_str(&format!("\n[{n} image{} from this message, attached at the end]", if n == 1 { "" } else { "s" }));
            }
            if !body.trim().is_empty() || m.tool_calls.is_none() {
                out.push_str(&format!("\n[{who}]\n{body}\n"));
            }
            for c in m.tool_calls.iter().flatten() {
                out.push_str(&format!("\n[Assistant called {}]\n{}\n", c.function.name, c.function.arguments));
            }
        }
        out.push_str("</conversation_so_far>\n\n");
    }
    match last {
        Some(m) => out.push_str(&text(m)),
        None => out.push_str("Continue."),
    }
    (system.join("\n\n"), out)
}

/// Model names reach a command line, and `.cmd` shims go through cmd.exe.
fn safe_model(model: &str) -> AppResult<Option<&str>> {
    let m = model.trim();
    if m.is_empty() || m.eq_ignore_ascii_case("default") {
        return Ok(None);
    }
    if m.chars().all(|c| c.is_ascii_alphanumeric() || "._:-[]/".contains(c)) {
        Ok(Some(m))
    } else {
        Err(AppError::Provider(format!("not a model name: {m:?}")))
    }
}

/// The zone's effort as the CLI takes it, if it takes that level.
fn effort(cli: Cli, e: Option<&str>) -> Option<&str> {
    let accepted: &[&str] = match cli {
        // `none` only arrives when claude --help lists it; the level is snapped to the detected ones.
        Cli::Claude => &["none", "low", "medium", "high", "xhigh", "max"],
        // Codex's model_reasoning_effort levels (https://developers.openai.com/codex/config-reference).
        Cli::Codex => &["minimal", "low", "medium", "high", "xhigh"],
    };
    e.filter(|e| accepted.contains(e))
}

pub(crate) fn command(cli: Cli) -> tokio::process::Command {
    #[cfg(windows)]
    {
        // `codex` from npm is `codex.cmd`, which a bare name does not find;
        // std escapes a `.cmd` path's arguments safely when spawning it.
        let path = crate::util::program::resolve(cli.program());
        let mut cmd = tokio::process::Command::new(
            path.map(|p| p.into_os_string()).unwrap_or_else(|| cli.program().into()),
        );
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        cmd
    }
    #[cfg(not(windows))]
    tokio::process::Command::new(cli.program())
}

/// Translates one CLI's event lines into OpenAI stream chunks.
#[derive(Default)]
struct Translator {
    /// The CLI reached the end of its answer.
    done: bool,
    /// The model called app tools: this request's answer ends here, and the
    /// CLI waits on the bridge for the results.
    cut: bool,
    /// Claude content-block index → OpenAI tool-call index.
    blocks: std::collections::HashMap<u64, usize>,
    /// The calls made, as (id, name, arguments so far).
    calls: Vec<(String, String, String)>,
    /// Claude's running usage, for a turn cut before its `result` line.
    usage: Option<Value>,
    /// Codex's thread id, which names its rollout file (plan limits). It is said once, at the start of the run.
    thread: Option<String>,
    /// Goes on with a run whose earlier steps are booked.
    resumed: bool,
    /// The message hit the output-token limit while writing a tool call: the
    /// call is cut off, and the CLI will never make it (it retries on its own).
    cut_short: bool,
    /// Words were written, and a new message has begun since: its words start a paragraph of their own.
    said: bool,
    gap: bool,
    /// Codex's last `error` line. It also reports a connection it is mending that way, so only the end of the turn is a failure.
    trouble: Option<String>,
}

/// The latest `rate_limit_info` each CLI reported, with `seenAt` (ms) added.
/// Seeded at startup from the usage history (`usage_history::restore`).
fn plan_usage_map() -> &'static std::sync::Mutex<std::collections::HashMap<&'static str, Value>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<&'static str, Value>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(Default::default)
}

fn note_plan_usage(cli: Cli, info: &Value) {
    if !info.is_object() {
        return;
    }
    let mut info = info.clone();
    info["seenAt"] = json!(chrono::Utc::now().timestamp_millis());
    if let Ok(mut m) = plan_usage_map().lock() {
        m.insert(cli.program(), info);
    }
}

/// At startup: a CLI's report rebuilt from the usage history, unless a turn
/// has already reported.
pub fn restore_plan_usage(program: &str, info: Value) {
    let Some(cli) = [Cli::Claude, Cli::Codex].into_iter().find(|c| c.program() == program) else { return };
    if let Ok(mut m) = plan_usage_map().lock() {
        m.entry(cli.program()).or_insert(info);
    }
}

/// One CLI's latest plan usage report (`GET /api/plan-usage` has them all).
pub fn plan_usage_of(cli: Cli) -> Option<Value> {
    plan_usage_map().lock().ok()?.get(cli.program()).cloned()
}

/// Every CLI's latest plan usage report, keyed by program (`claude`).
pub fn plan_usage() -> Value {
    plan_usage_map().lock().map(|m| json!(*m)).unwrap_or_else(|_| json!({}))
}

/// Codex's plan limits (0.23.3, BL3 phase C), best-effort: `codex exec --json`
/// doesn't carry them, but the rollout file it writes for the thread
/// (`$CODEX_HOME/sessions/YYYY/MM/DD/rollout-…-<thread>.jsonl`) does, in its
/// `token_count` events. Read after each turn and noted in Claude's shape, so
/// the meter, the limit wait and the history pick it up. A missing file or a
/// changed format is skipped quietly. Unverified against a real Codex here.
fn note_codex_limits(thread: &str) {
    let home = std::env::var_os("CODEX_HOME").map(std::path::PathBuf::from).or_else(|| {
        std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(|h| std::path::PathBuf::from(h).join(".codex"))
    });
    let Some(sessions) = home.map(|h| h.join("sessions")) else { return };
    let now = chrono::Local::now();
    // A turn past midnight writes on into the file its thread started in yesterday.
    let file = [now, now - chrono::Duration::days(1)].into_iter().find_map(|d| {
        let dir = sessions.join(d.format("%Y/%m/%d").to_string());
        std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| {
            p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("rollout-") && n.contains(thread))
        })
    });
    // shortcut: reads the whole rollout on the stream task; tail it if files grow large.
    if let Some(info) = file.and_then(|f| std::fs::read_to_string(f).ok()).and_then(|t| codex_limits_in(&t, now.timestamp())) {
        note_plan_usage(Cli::Codex, &info);
    }
}

/// The last `token_count` event's `rate_limits` in a rollout, as a
/// `rate_limit_info`: `primary`/`secondary` go to `five_hour`/`seven_day` by
/// `window_minutes`. Older Codex wrote `resets_in_seconds` instead of `resets_at`.
fn codex_limits_in(rollout: &str, now_s: i64) -> Option<Value> {
    rollout.lines().rev().find_map(|line| {
        let v: Value = serde_json::from_str(line).ok()?;
        let p = &v["payload"];
        let limits = p["rate_limits"].as_object().filter(|_| p["type"] == "token_count")?;
        let mut windows = serde_json::Map::new();
        for (key, w) in limits {
            let Some(used) = w["used_percent"].as_f64() else { continue };
            let name = match (w["window_minutes"].as_i64(), key.as_str()) {
                (Some(m), _) if m < 24 * 60 => "five_hour",
                (Some(_), _) | (None, "secondary") => "seven_day",
                (None, _) => "five_hour",
            };
            let Some(resets_at) = w["resets_at"].as_i64().or_else(|| w["resets_in_seconds"].as_i64().map(|s| now_s + s)) else { continue };
            let status = if used >= 100.0 { "rejected" } else { "allowed" };
            windows.insert(name.into(), json!({"utilization": used / 100.0, "resetsAt": resets_at, "status": status}));
        }
        let rejected = windows.values().any(|w| w["status"] == "rejected");
        (!windows.is_empty()).then(|| json!({"status": if rejected { "rejected" } else { "allowed" }, "unifiedWindows": windows}))
    })
}

/// What Claude Code calls a tool served by the bridge.
const CLAUDE_PREFIX: &str = "mcp__multizone__";

impl Translator {
    fn words(&mut self, text: &str) -> Vec<Value> {
        if text.is_empty() {
            return vec![];
        }
        self.said = true;
        let gap = if std::mem::take(&mut self.gap) { "\n\n" } else { "" };
        vec![json!({ "choices": [{ "index": 0, "delta": { "content": format!("{gap}{text}") } }] })]
    }

    /// Chunks for one line, or the error the CLI reported.
    fn line(&mut self, cli: Cli, v: &Value) -> Result<Vec<Value>, String> {
        let delta = |field: &str, s: &str| json!({ "choices": [{ "index": 0, "delta": { field: s } }] });
        let finish = || json!({ "choices": [{ "index": 0, "delta": {}, "finish_reason": "stop" }] });
        let n = |u: &Value, k: &str| u.get(k).and_then(Value::as_i64).unwrap_or(0);
        // Claude's usage for one message, in the OpenAI shape the app reads, with
        // its cache writes kept apart: they are priced above plain input.
        let claude_usage = |u: &Value| {
            let cached = n(u, "cache_read_input_tokens");
            let written = n(u, "cache_creation_input_tokens");
            json!({ "choices": [], "usage": {
                "prompt_tokens": n(u, "input_tokens") + written + cached,
                "completion_tokens": n(u, "output_tokens"),
                "prompt_tokens_details": {
                    "cached_tokens": cached,
                    "cache_write_tokens": written,
                    "cache_write_1h_tokens": n(&u["cache_creation"], "ephemeral_1h_input_tokens"),
                },
            }})
        };
        let usage = |prompt: i64, cached: i64, completion: i64| {
            json!({ "choices": [], "usage": {
                "prompt_tokens": prompt,
                "completion_tokens": completion,
                "prompt_tokens_details": { "cached_tokens": cached },
            }})
        };
        let call = |index: usize, id: Option<&str>, name: Option<&str>, args: &str| {
            let mut f = json!({ "arguments": args });
            if let Some(name) = name {
                f["name"] = json!(name);
            }
            let mut c = json!({ "index": index, "function": f });
            if let Some(id) = id {
                c["id"] = json!(id);
                c["type"] = json!("function");
            }
            json!({ "choices": [{ "index": 0, "delta": { "tool_calls": [c] } }] })
        };
        let tool_finish = || json!({ "choices": [{ "index": 0, "delta": {}, "finish_reason": "tool_calls" }] });
        let kind = v.get("type").and_then(Value::as_str).unwrap_or("");
        match cli {
            Cli::Claude => match kind {
                "stream_event" => {
                    let ev = &v["event"];
                    let block = ev["index"].as_u64().unwrap_or(0);
                    match ev["type"].as_str() {
                        Some("content_block_start") if ev["content_block"]["type"] == "tool_use" => {
                            let b = &ev["content_block"];
                            // A bare name (`bash`) is not a tool the CLI has: it answers
                            // "No such tool available" itself and never asks the bridge.
                            // Run by the app, its result went to the next call of that
                            // name, and every later one was a step behind (2 Dec bench).
                            let Some(name) = b["name"].as_str().unwrap_or("").strip_prefix(CLAUDE_PREFIX) else {
                                return Ok(vec![]);
                            };
                            let index = self.blocks.len();
                            self.blocks.insert(block, index);
                            let id = b["id"].as_str().filter(|i| !i.is_empty() && !self.calls.iter().any(|c| c.0 == *i)).map_or_else(own_id, String::from);
                            let out = call(index, Some(&id), Some(name), "");
                            self.calls.push((id, name.to_string(), String::new()));
                            Ok(vec![out])
                        }
                        Some("content_block_delta") => {
                            let d = &ev["delta"];
                            Ok(match d["type"].as_str() {
                                Some("text_delta") => self.words(d["text"].as_str().unwrap_or("")),
                                Some("thinking_delta") => {
                                    vec![delta("reasoning_content", d["thinking"].as_str().unwrap_or(""))]
                                }
                                Some("input_json_delta") => match self.blocks.get(&block) {
                                    Some(&i) => {
                                        let part = d["partial_json"].as_str().unwrap_or("");
                                        self.calls[i].2.push_str(part);
                                        vec![call(i, None, None, part)]
                                    }
                                    None => vec![],
                                },
                                _ => vec![],
                            })
                        }
                        // This message's own usage: `message_start` has the
                        // input side, `message_delta` fills in the output.
                        Some("message_start") => {
                            self.usage = Some(ev["message"]["usage"].clone());
                            self.gap = self.said;
                            Ok(vec![])
                        }
                        Some("message_delta") => {
                            let u = self.usage.get_or_insert_with(|| json!({}));
                            if !u.is_object() {
                                *u = json!({});
                            }
                            for (k, x) in ev["usage"].as_object().into_iter().flatten() {
                                if !x.is_null() {
                                    u[k] = x.clone();
                                }
                            }
                            self.cut_short = ev["delta"]["stop_reason"] == "max_tokens";
                            Ok(vec![])
                        }
                        // The end of a message that called tools: the app runs
                        // them, and the CLI waits for the results.
                        // Cut off at the output limit mid-call, it ends as
                        // `length`, so the app tells the model why it did not run.
                        Some("message_stop") if !self.blocks.is_empty() => {
                            self.done = true;
                            self.cut = true;
                            let mut out = vec![if self.cut_short {
                                json!({ "choices": [{ "index": 0, "delta": {}, "finish_reason": "length" }] })
                            } else {
                                tool_finish()
                            }];
                            if let Some(u) = &self.usage {
                                out.push(claude_usage(u));
                            }
                            Ok(out)
                        }
                        _ => Ok(vec![]),
                    }
                }
                // The plan's state, on every turn (0.23.0): kept for the
                // usage meter and to tell a usage limit from other failures.
                "rate_limit_event" => {
                    note_plan_usage(cli, &v["rate_limit_info"]);
                    Ok(vec![])
                }
                "result" => {
                    self.done = true;
                    if v["is_error"].as_bool().unwrap_or(false) {
                        let msg = v["result"].as_str().unwrap_or("Claude Code reported an error");
                        return Err(msg.to_string());
                    }
                    // `result`'s usage totals every API call since the last
                    // user message, and the steps before this one were already
                    // booked from their own messages: book only this one.
                    Ok(vec![finish(), claude_usage(self.usage.as_ref().unwrap_or(&v["usage"]))])
                }
                _ => Ok(vec![]),
            },
            Cli::Codex => match kind {
                // Codex emits one `item.started` per tool call in a step (including parallel
                // calls), then waits on the bridge for the app's results.
                "item.started"
                    if v["item"]["type"] == "mcp_tool_call" && v["item"]["server"] == "multizone" =>
                {
                    let item = &v["item"];
                    let args = match &item["arguments"] {
                        Value::String(s) => s.clone(),
                        Value::Null => "{}".to_string(),
                        a => a.to_string(),
                    };
                    // Codex counts its items anew in every run ("item_1"), so its own id is not one in the chat.
                    let (id, name) = (own_id(), item["tool"].as_str().unwrap_or(""));
                    let index = self.calls.len();
                    let out = call(index, Some(&id), Some(name), &args);
                    self.calls.push((id, name.to_string(), args));
                    self.cut = true;
                    Ok(vec![out])
                }
                "item.completed" => {
                    let item = &v["item"];
                    let text = item["text"].as_str().unwrap_or("");
                    Ok(match item["type"].as_str() {
                        Some("agent_message") => {
                            self.gap = self.said;
                            self.words(text)
                        }
                        Some("reasoning") => vec![delta("reasoning_content", text)],
                        _ => vec![],
                    })
                }
                "thread.started" => {
                    self.thread = v["thread_id"].as_str().map(str::to_string);
                    Ok(vec![])
                }
                "turn.completed" => {
                    self.done = true;
                    if let Some(t) = &self.thread {
                        note_codex_limits(t);
                    }
                    // The total of every request since the user's message. The steps before this one are booked already, and
                    // together they are many times what the conversation holds: this one is estimated as they were.
                    if self.resumed {
                        return Ok(vec![finish()]);
                    }
                    let u = &v["usage"];
                    let cached = n(u, "cached_input_tokens");
                    Ok(vec![finish(), usage(n(u, "input_tokens"), cached, n(u, "output_tokens"))])
                }
                "turn.failed" => {
                    if let Some(t) = &self.thread {
                        note_codex_limits(t);
                    }
                    Err(v["error"]["message"].as_str().unwrap_or("Codex couldn't finish the answer").to_string())
                }
                "error" => {
                    self.trouble = v["message"].as_str().map(str::to_string);
                    Ok(vec![])
                }
                _ => Ok(vec![]),
            },
        }
    }
}

/// Ends the run's MCP server.
struct Server(tokio::task::JoinHandle<()>);
impl Drop for Server {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The app's tools in MCP's shape.
fn mcp_tools(tools: &[Tool]) -> Value {
    Value::Array(
        tools
            .iter()
            .map(|t| {
                json!({
                    "name": t.function.name,
                    "description": t.function.description,
                    "inputSchema": t.function.parameters,
                })
            })
            .collect(),
    )
}

/// An id for a call that came without one to go by. The CLI never sees either: its call is matched by name (`claim`).
fn own_id() -> String {
    format!("call_{}", uuid::Uuid::new_v4())
}

/// A tool call the model made and the app has yet to answer. The app's half
/// (`tx`) is taken when the next request carries the result; the bridge's half
/// (`rx`) when the CLI's `tools/call` arrives. Either can come first.
struct Call {
    id: String,
    name: String,
    args: Value,
    tx: Option<tokio::sync::oneshot::Sender<Answered>>,
    rx: Option<tokio::sync::oneshot::Receiver<Answered>>,
}

/// A tool's result: its text and its pictures (`image_blocks`).
type Answered = (String, Vec<Value>);

type Calls = std::sync::Arc<std::sync::Mutex<Vec<Call>>>;

/// The waiting half for a `tools/call`. MCP does not carry the model's
/// tool-use id, so the call is matched by name and arguments; by name alone if
/// the CLI re-serialised the arguments differently. The CLI can call before the
/// app has read the end of the message that made the call, so this waits.
async fn claim(calls: &Calls, name: &str, args: &Value) -> Option<tokio::sync::oneshot::Receiver<Answered>> {
    for _ in 0..600 {
        if let Ok(mut list) = calls.lock() {
            let open = |c: &&mut Call| c.rx.is_some() && c.name == name;
            let i = list.iter_mut().position(|c| open(&c) && &c.args == args)
                .or_else(|| list.iter_mut().position(|c| open(&c)));
            if let Some(i) = i {
                return list[i].rx.take();
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    None
}

/// One JSON-RPC message to the bridge, answered; `None` for a notification.
/// A `tools/call` waits for the app to run the tool and send the result.
async fn rpc(tools: &Value, calls: &Calls, msg: &Value) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let result = match msg["method"].as_str() {
        Some("initialize") => json!({
            "protocolVersion": msg["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "multizone", "version": env!("CARGO_PKG_VERSION") },
        }),
        Some("tools/list") => json!({ "tools": tools }),
        Some("ping") => json!({}),
        Some("tools/call") => {
            let p = &msg["params"];
            let name = p["name"].as_str().unwrap_or("");
            let args = p.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let ((text, images), err) = match claim(calls, name, &args).await {
                Some(rx) => match rx.await {
                    Ok(answered) => (answered, false),
                    Err(_) => (("The app did not run this tool.".to_string(), vec![]), true),
                },
                None => ((format!("No call to {name} is waiting for a result."), vec![]), true),
            };
            let mut content = vec![json!({ "type": "text", "text": text })];
            content.extend(images.iter().map(|i| match &i["source"] {
                s if s["type"] == "base64" => json!({ "type": "image", "data": s["data"], "mimeType": s["media_type"] }),
                s => json!({ "type": "text", "text": format!("[a picture you were not sent: {}]", s["url"].as_str().unwrap_or("")) }),
            }));
            json!({ "content": content, "isError": err })
        }
        _ => {
            return Some(json!({ "jsonrpc": "2.0", "id": id,
                "error": { "code": -32601, "message": "method not found" } }))
        }
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// A streamable-HTTP MCP server on loopback for one run, at an unguessable
/// path. Returns its URL.
async fn serve_tools(tools: &[Tool], calls: Calls) -> AppResult<(String, Server)> {
    use axum::{http::StatusCode, response::IntoResponse, routing::post, Json, Router};
    let tools = std::sync::Arc::new(mcp_tools(tools));
    let path = format!("/mcp/{}", uuid::Uuid::new_v4().simple());
    let app = Router::new().route(
        &path,
        post(move |Json(msg): Json<Value>| {
            let (tools, calls) = (tools.clone(), calls.clone());
            async move {
                match rpc(&tools, &calls, &msg).await {
                    Some(reply) => Json(reply).into_response(),
                    None => StatusCode::ACCEPTED.into_response(),
                }
            }
        })
        // No server-initiated stream; the spec allows saying so.
        .get(|| async { StatusCode::METHOD_NOT_ALLOWED })
        .delete(|| async { StatusCode::METHOD_NOT_ALLOWED }),
    );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let url = format!("http://{}{path}", listener.local_addr()?);
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok((url, Server(task)))
}

// ---------------------------------------------------------------------------
// Runs that outlive a request (0.19.2)
// ---------------------------------------------------------------------------
//
// 0.19.1 started a fresh CLI for every request and wrote the whole
// conversation into one new user message each time. The prompt cache matches
// whole blocks, so every tool step paid for the transcript again: one study
// chat made 44 requests, 3.35M input tokens, 16% of them cached, and spent a
// five-hour subscription window. A CLI used directly keeps one process and
// one conversation, and caches nearly everything.
//
// So the process now belongs to the chat. A tool call waits inside the CLI on
// the bridge while the app runs the tool; the app's next request delivers the
// result and the same process carries on. Claude Code also stays alive between
// turns (stream-json on stdin), so the next user message goes to it rather than
// to a new process. Anything the run cannot account for — an edited or
// regenerated message, compaction, a different tool set — starts a fresh run,
// which is always correct, only dearer.

/// One CLI process and what it has been told.
struct Run {
    cli: Cli,
    model: String,
    tools_sig: u64,
    /// A CLI from npm is a small program that runs the real one: ending `child` alone leaves that writing its answer. Before
    /// `child`, so that it goes first.
    _tree: crate::util::children::Tree,
    child: tokio::process::Child,
    /// Claude's stdin, held open for the next turn. Codex reads one prompt.
    stdin: Option<tokio::process::ChildStdin>,
    lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    stderr: tokio::task::JoinHandle<String>,
    calls: Calls,
    /// The user messages of the request it last answered, hashed in order and
    /// grouped by turn (the run of user messages between two replies).
    users: Vec<Vec<u64>>,
    /// That request's length and a hash of its messages (`sent_hash`).
    sent: (usize, u64),
    /// Bumped on every park, so a stale idle timer leaves a newer run alone.
    gen: u64,
    _server: Option<(String, Server)>,
    /// Codex's thread, for the steps after the first.
    thread: Option<String>,
    _files: Vec<TempFile>,
}

impl Run {
    /// Tool calls the app has yet to answer.
    fn pending(&self) -> Vec<String> {
        self.calls.lock().map(|l| l.iter().filter(|c| c.tx.is_some()).map(|c| c.id.clone()).collect()).unwrap_or_default()
    }
}

/// Parked runs, by chat and model. An idle Claude process holds a few hundred
/// MB, so only a handful are kept.
fn runs() -> &'static std::sync::Mutex<std::collections::HashMap<String, Run>> {
    static RUNS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Run>>> =
        std::sync::OnceLock::new();
    RUNS.get_or_init(Default::default)
}
const MAX_PARKED: usize = 8;
const IDLE: std::time::Duration = std::time::Duration::from_secs(if cfg!(test) { 1 } else { 30 * 60 });

fn hash<T: std::hash::Hash>(v: T) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

fn tools_sig(req: &ChatRequest) -> u64 {
    hash(req.tools.as_ref().map(|t| t.iter().map(|t| t.function.name.clone()).collect::<Vec<_>>()))
}

fn user_hash(m: &ChatMessage) -> u64 {
    hash((crate::llm::responses::text_of(&m.content), image_blocks(m).iter().map(Value::to_string).collect::<Vec<_>>()))
}

fn notes() -> &'static std::sync::Mutex<std::collections::HashSet<u64>> {
    static NOTES: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<u64>>> = std::sync::OnceLock::new();
    NOTES.get_or_init(Default::default)
}

/// Records a per-turn note the app adds as a user message (recalled memories,
/// plan nudges). Notes are never stored, so a later request lacks them; they
/// are left out of the comparison instead of passing for history.
pub fn mark_note(m: &ChatMessage) {
    let mut set = notes().lock().unwrap_or_else(|e| e.into_inner());
    // shortcut: forgetting every note at the cap only costs a fresh run for a parked one.
    if set.len() >= 4096 {
        set.clear();
    }
    set.insert(user_hash(m));
}

pub(crate) fn is_note(m: &ChatMessage) -> bool {
    m.role == "user" && notes().lock().unwrap_or_else(|e| e.into_inner()).contains(&user_hash(m))
}

/// The user messages, hashed, in groups: each group is the run of user
/// messages that opened a turn, without the app's per-turn notes. A run of
/// notes alone (a nudge after a failed step) opens no turn.
fn user_hashes(messages: &[ChatMessage]) -> Vec<Vec<u64>> {
    let notes = notes().lock().unwrap_or_else(|e| e.into_inner());
    let mut groups: Vec<Vec<u64>> = Vec::new();
    let mut open = false;
    for m in messages.iter().filter(|m| m.role != "system") {
        if m.role != "user" {
            open = false;
            continue;
        }
        if !open {
            groups.push(Vec::new());
            open = true;
        }
        let h = user_hash(m);
        if !notes.contains(&h) {
            groups.last_mut().unwrap().push(h);
        }
    }
    groups.retain(|g| !g.is_empty());
    groups
}

/// What a parked run was started with and cannot change afterwards: its model,
/// effort, tools, working folder and system prompt (the leading system messages; later
/// ones are step notes, which ride on tool results). A request that differs in
/// any of them starts a fresh run, so a changed memory or skill list reaches it.
fn run_key(session: &str, cli: Cli, req: &ChatRequest, workdir: Option<&str>) -> String {
    let system: Vec<String> = req
        .messages
        .iter()
        .take_while(|m| m.role == "system")
        .map(|m| crate::llm::responses::text_of(&m.content))
        .collect();
    format!(
        "{session}\u{0}{cli:?}\u{0}{}\u{0}{}\u{0}{}\u{0}{}\u{0}{:x}",
        req.model,
        req.reasoning_effort.as_deref().unwrap_or(""),
        tools_sig(req),
        workdir.unwrap_or(""),
        hash(system)
    )
}

/// How a request continues a parked run, if it does.
#[derive(Debug, PartialEq)]
enum Resume {
    /// Results for the pending calls, by id, with their pictures. Any system notes the app added
    /// since (step-budget nudges) ride on the last one.
    Results(Vec<(String, String, Vec<Value>)>),
    /// The next user message and its images, for a Claude run idle between turns.
    User(String, Vec<Value>),
}

fn resume_plan(users: &[Vec<u64>], pending: &[String], has_stdin: bool, req: &ChatRequest) -> Option<Resume> {
    let now = user_hashes(&req.messages);
    let text = |m: &ChatMessage| crate::llm::responses::text_of(&m.content);
    if !pending.is_empty() {
        // Same user messages; after the message that made the calls, only
        // their results, system notes and — when the turn ended on the call
        // (`ask_user`, a filed plan) — the user's reply, one new turn's worth.
        if now != users && !(now.len() == users.len() + 1 && now[..users.len()] == *users) {
            return None;
        }
        let last_call = req.messages.iter().rposition(|m| m.tool_calls.is_some())?;
        let ids: Vec<&str> = req.messages[last_call].tool_calls.iter().flatten().map(|c| c.id.as_str()).collect();
        let mut want: Vec<&str> = pending.iter().map(String::as_str).collect();
        let mut got: Vec<&str> = ids.clone();
        want.sort();
        got.sort();
        if want != got {
            return None;
        }
        let mut results = Vec::new();
        let mut notes = Vec::new();
        let mut reply = Vec::new();
        for m in &req.messages[last_call + 1..] {
            match m.role.as_str() {
                "tool" if reply.is_empty() => results.push((m.tool_call_id.clone()?, text(m), image_blocks(m))),
                // The app's mid-turn notes (a failed step, a stall, the last
                // steps) are user messages it marked as notes.
                "system" => notes.push(text(m)),
                "user" if is_note(m) => notes.push(text(m)),
                // A reply with images takes a fresh run.
                "user" if !results.is_empty() && image_blocks(m).is_empty() => reply.push(text(m)),
                _ => return None,
            }
        }
        if results.len() != pending.len() || reply.is_empty() != (now == users) {
            return None;
        }
        let last = results.last_mut()?;
        if !notes.is_empty() {
            last.1.push_str(&format!("\n\n<system_note>\n{}\n</system_note>", notes.join("\n\n")));
        }
        if !reply.is_empty() {
            last.1.push_str(&format!("\n\n<user_reply>\n{}\n</user_reply>", reply.join("\n\n")));
        }
        return Some(Resume::Results(results));
    }
    // Idle between turns: one new group of user messages at the end, and the
    // turns before it unchanged — except that the last turn's notes, which the
    // app sends once and does not store, may have dropped out of its group.
    let last = req.messages.iter().rposition(|m| m.role != "system")?;
    let n = users.len();
    if !has_stdin || req.messages[last].role != "user" || n == 0 || now.len() != n + 1 || now[..n - 1] != users[..n - 1] {
        return None;
    }
    if now[n - 1].is_empty() || now[n - 1] != users[n - 1] {
        return None;
    }
    let start = req.messages.iter().rposition(|m| m.role != "system" && m.role != "user").map_or(0, |i| i + 1);
    let new: Vec<&ChatMessage> = req.messages[start..].iter().filter(|m| m.role == "user").collect();
    let body = new.iter().map(|m| text(m)).collect::<Vec<_>>().join("\n\n");
    Some(Resume::User(body, new.into_iter().flat_map(image_blocks).collect()))
}

fn sent_hash(messages: &[ChatMessage]) -> u64 {
    hash(messages.iter().map(|m| (m.role.as_str(), user_hash(m), m.tool_call_id.as_deref())).collect::<Vec<_>>())
}

/// The app's notes after a reply the run finished (a stall nudge, the project
/// checks' result): the request it answered, the reply it wrote, then only
/// notes. They go to the idle run as its next user message.
fn notes_plan(sent: (usize, u64), req: &ChatRequest) -> Option<Resume> {
    let m = &req.messages;
    if m.len() <= sent.0 || sent_hash(&m[..sent.0]) != sent.1 {
        return None;
    }
    let mut rest = &m[sent.0..];
    if rest[0].role == "assistant" && rest[0].tool_calls.is_none() {
        rest = &rest[1..];
    }
    if rest.is_empty() || !rest.iter().all(|m| m.role == "system" || is_note(m)) {
        return None;
    }
    let body = rest.iter().map(|m| crate::llm::responses::text_of(&m.content)).collect::<Vec<_>>().join("\n\n");
    Some(Resume::User(body, Vec::new()))
}

/// A message's images as Claude content blocks: a data URL as base64, any
/// other URL by reference.
fn image_blocks(m: &ChatMessage) -> Vec<Value> {
    let Some(MessageContent::Parts(parts)) = &m.content else { return Vec::new() };
    parts
        .iter()
        .filter_map(|p| match p {
            ContentPart::ImageUrl { image_url } | ContentPart::HiddenImage { image_url } => Some(&image_url.url),
            _ => None,
        })
        .map(|url| match url.strip_prefix("data:").and_then(|r| r.split_once(";base64,")) {
            Some((media_type, data)) => json!({ "type": "image", "source": { "type": "base64", "media_type": media_type, "data": data } }),
            None => json!({ "type": "image", "source": { "type": "url", "url": url } }),
        })
        .collect()
}

/// Every image the user messages and tool results of a request carry, in order.
fn all_images(messages: &[ChatMessage]) -> Vec<Value> {
    messages.iter().filter(|m| m.role == "user" || m.role == "tool").flat_map(image_blocks).collect()
}

/// The images as files for `codex exec --image`, and the addresses of those it can't be given that way.
fn image_files(images: &[Value], dir: &std::path::Path) -> AppResult<(Vec<TempFile>, Vec<String>)> {
    use base64::Engine;
    let (mut files, mut links) = (Vec::new(), Vec::new());
    for s in images.iter().map(|i| &i["source"]) {
        if let Some(url) = s["url"].as_str() {
            links.push(url.to_string());
            continue;
        }
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(s["data"].as_str().unwrap_or("")) else { continue };
        let ext = match s["media_type"].as_str() {
            Some("image/jpeg") => "jpg",
            Some("image/gif") => "gif",
            Some("image/webp") => "webp",
            _ => "png",
        };
        files.push(TempFile::new(dir, ext, &bytes)?);
    }
    Ok((files, links))
}

/// One user message in Claude's stream-json input: the text, then its images.
fn user_line(text: &str, images: &[Value]) -> String {
    let mut content = vec![json!({ "type": "text", "text": text })];
    content.extend(images.iter().cloned());
    format!("{}\n", json!({ "type": "user", "message": { "role": "user", "content": content } }))
}

/// Take a parked run this request continues, and hand it its input.
async fn resume(key: &str, cli: Cli, req: &ChatRequest) -> Option<Run> {
    let Some(mut run) = runs().lock().ok()?.remove(key) else {
        tracing::debug!(key = %key.replace('\0', "|"), "cli: nothing parked under this key, starting a fresh run");
        return None;
    };
    if run.cli != cli || run.model != req.model || run.tools_sig != tools_sig(req) {
        return None;
    }
    if !matches!(run.child.try_wait(), Ok(None)) {
        tracing::debug!("cli: the parked run had exited, starting a fresh run");
        return None;
    }
    if !run.pending().is_empty() && moved_on(&mut run).await {
        tracing::warn!("cli: the run stopped waiting on the app's tool results, starting a fresh run");
        return None;
    }
    let idle = run.pending().is_empty() && run.stdin.is_some();
    let plan = resume_plan(&run.users, &run.pending(), run.stdin.is_some(), req)
        .or_else(|| idle.then(|| notes_plan(run.sent, req)).flatten());
    let Some(plan) = plan else {
        tracing::debug!(parked = ?run.users, now = ?user_hashes(&req.messages), pending = run.pending().len(), "cli: the request does not follow on from the parked run, starting a fresh run");
        return None;
    };
    match plan {
        Resume::Results(results) => {
            let mut list = run.calls.lock().ok()?;
            for (id, text, images) in results {
                if let Some(tx) = list.iter_mut().find(|c| c.id == id).and_then(|c| c.tx.take()) {
                    let _ = tx.send((text, images));
                }
            }
            list.retain(|c| c.tx.is_some() || c.rx.is_some());
        }
        Resume::User(text, images) => {
            run.stdin.as_mut()?.write_all(user_line(&text, &images).as_bytes()).await.ok()?;
            run.stdin.as_mut()?.flush().await.ok()?;
        }
    }
    Some(run)
}

/// Whether a run parked on the app's tool results went on without them: a
/// tool result or a final answer of the CLI's own (it gave up on a call), or an
/// exit. Its later tool calls are then stale, and replaying them would run tools
/// whose answers nobody reads (0.23.2). Heartbeats are read and dropped.
async fn moved_on(run: &mut Run) -> bool {
    loop {
        // Lines::next_line is cancel-safe, so a part-written line waits for the stream.
        match tokio::time::timeout(std::time::Duration::ZERO, run.lines.next_line()).await {
            Err(_) => return false,
            Ok(Ok(Some(line))) => {
                let kind = serde_json::from_str::<Value>(&line).ok().and_then(|v| v["type"].as_str().map(str::to_owned));
                if matches!(kind.as_deref(), Some("user" | "result")) {
                    return true;
                }
            }
            Ok(_) => return true,
        }
    }
}

/// Ends a chat's parked runs, and with them their CLI processes: Stop leaves
/// none waiting on the bridge for a result that will not come.
pub fn drop_runs(session: &str) {
    let prefix = format!("{session}\u{0}");
    if let Ok(mut map) = runs().lock() {
        map.retain(|k, _| !k.starts_with(&prefix));
    }
}

/// Ends the chat's parked runs still waiting on calls this request has answered.
/// The request goes to a fresh run instead, so their results never come, and a
/// waiting run is never idle. A compete run changes the lead's tools and prompt
/// as it moves on (armed, ranked, applied), and each change used to leave the
/// last process waiting until the app quit (bench, 5 Dec).
fn end_answered(session: &str, req: &ChatRequest) {
    let prefix = format!("{session}\u{0}");
    let answered = |id: &String| req.messages.iter().any(|m| m.role == "tool" && m.tool_call_id.as_ref() == Some(id));
    if let Ok(mut map) = runs().lock() {
        map.retain(|k, r| {
            let pending = r.pending();
            !(k.starts_with(&prefix) && !pending.is_empty() && pending.iter().all(answered))
        });
    }
}

/// Which parked run makes room: the oldest idle one, since evicting a run
/// mid-turn (a call waiting on the bridge) restarts that turn from scratch;
/// the oldest of all only when every one is mid-turn.
fn evictee<'a>(runs: impl Iterator<Item = (&'a String, bool, u64)>) -> Option<String> {
    runs.min_by_key(|&(_, waiting, gen)| (waiting, gen)).map(|(k, ..)| k.clone())
}

/// Keep a run for the request that continues it. One goes when too many are
/// parked (see `evictee`); an idle one goes after half an hour. A run waiting
/// on the app's tool is not idle: a 30-minute test run used to cost the CLI
/// process, and the result started the turn afresh at full price (3 Dec bench).
fn park(key: String, mut run: Run, req: &ChatRequest) {
    static GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    run.users = user_hashes(&req.messages);
    run.sent = (req.messages.len(), sent_hash(&req.messages));
    run.gen = GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let gen = run.gen;
    let Ok(mut map) = runs().lock() else { return };
    map.insert(key.clone(), run);
    while map.len() > MAX_PARKED {
        let Some(k) = evictee(map.iter().map(|(k, r)| (k, !r.pending().is_empty(), r.gen))) else { break };
        map.remove(&k);
    }
    drop(map);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(IDLE).await;
            let Ok(mut map) = runs().lock() else { return };
            match map.get(&key) {
                Some(r) if r.gen == gen && !r.pending().is_empty() => continue,
                Some(r) if r.gen == gen => drop(map.remove(&key)),
                _ => {}
            }
            return;
        }
    });
}

/// How long the CLI waits on the bridge for one tool: no limit in practice
/// (0.23.3; it was 24 h). The app's own tool decides how long it runs, and
/// Stop ends it. The largest delay a Node timer takes: past it Claude Code's
/// timer would fire at once.
const BRIDGE_TIMEOUT_MS: u64 = 2_147_483_647;

/// What a CLI logs, read as it comes: nobody reading it, a full pipe would stop the CLI in the middle of an answer. Only
/// the end is kept, which says why it went.
fn drained(pipe: Option<tokio::process::ChildStderr>) -> tokio::task::JoinHandle<String> {
    const KEEP: usize = 8_000;
    tokio::spawn(async move {
        let (mut kept, mut buf) = (Vec::new(), [0u8; 4096]);
        if let Some(mut pipe) = pipe {
            while let Ok(n @ 1..) = tokio::io::AsyncReadExt::read(&mut pipe, &mut buf).await {
                kept.extend_from_slice(&buf[..n]);
                kept.drain(..kept.len().saturating_sub(KEEP));
            }
        }
        String::from_utf8_lossy(&kept).into_owned()
    })
}

/// Start a CLI on this request's whole conversation.
async fn spawn(cli: Cli, req: &ChatRequest, workdir: Option<&str>) -> AppResult<Run> {
    let model = safe_model(&req.model)?;
    let (mut system, mut prompt) = flatten(&req.messages);
    if matches!(cli, Cli::Claude) {
        if let (head, Some(tail)) = split_volatile(system.clone()) {
            system = head;
            prompt = format!("{tail}\n\n{prompt}");
        }
    }
    let dir = std::env::temp_dir();
    let mut files = Vec::new();
    let calls: Calls = Default::default();

    // The tools this request offers, served to the CLI for the life of the run.
    let server = match req.tools.as_deref().filter(|t| !t.is_empty()) {
        Some(t) => Some(serve_tools(t, calls.clone()).await?),
        None => None,
    };
    // Neither CLI can be made to call a particular tool; ask instead.
    if let Some(name) = req.tool_choice.as_ref().and_then(|c| c["function"]["name"].as_str()) {
        prompt.push_str(&format!("\n\nAnswer by calling the {name} tool."));
    }

    let mut cmd = command(cli);
    match cli {
        Cli::Claude => {
            cmd.args([
                "-p",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--verbose",
                "--include-partial-messages",
                "--no-session-persistence",
                "--strict-mcp-config",
                "--setting-sources",
                "",
                "--tools",
                "",
            ]);
            if let Some(m) = model {
                cmd.args(["--model", m]);
            }
            if let Some(e) = effort(cli, req.reasoning_effort.as_deref()) {
                cmd.args(["--effort", e]);
            }
            if let Some((url, _)) = &server {
                // `timeout`: without it Claude Code gives up on a call after 300 s
                // with no progress (MCP_TOOL_TIMEOUT does not lift that), while
                // the app's own tool still runs (0.23.2: a 600 s `bash`).
                let config = json!({ "mcpServers": { "multizone": { "type": "http", "url": url, "timeout": BRIDGE_TIMEOUT_MS } } });
                let file = TempFile::new(&dir, "json", config.to_string().as_bytes())?;
                cmd.arg("--mcp-config").arg(&file.path);
                // The app asks for approval itself; Claude Code's own check
                // would refuse every call in print mode.
                cmd.arg("--allowedTools=mcp__multizone");
                files.push(file);
            }
            // A file, not an argument: system prompts outgrow Windows' 32K
            // command line.
            let file = TempFile::new(&dir, "txt", claude_system(system.clone()).as_bytes())?;
            cmd.arg("--system-prompt-file").arg(&file.path);
            files.push(file);
            // A tool call waits on the bridge for as long as an approval takes.
            cmd.env("MCP_TOOL_TIMEOUT", BRIDGE_TIMEOUT_MS.to_string());
        }
        Cli::Codex => {
            cmd.args(["exec", "--json", "--skip-git-repo-check", "--sandbox", "read-only"]);
            if let Some(m) = model {
                cmd.args(["-m", m]);
            }
            if let Some(e) = effort(cli, req.reasoning_effort.as_deref()) {
                cmd.args(["-c", &format!("model_reasoning_effort={e}")]);
            }
            if let Some((url, _)) = &server {
                cmd.args(["-c", &format!("mcp_servers.multizone.url={}", json!(url))]);
                cmd.args(["-c", &format!("mcp_servers.multizone.tool_timeout_sec={}", BRIDGE_TIMEOUT_MS / 1000)]);
            }
            let (images, links) = image_files(&all_images(&req.messages), &dir)?;
            for i in &images {
                // One word: the bare option takes every word after it as a picture.
                let mut arg = std::ffi::OsString::from("--image=");
                arg.push(&i.path);
                cmd.arg(arg);
            }
            files.extend(images);
            if !links.is_empty() {
                prompt.push_str(&format!("\n\n[Pictures you were not sent, by address: {}]", links.join(", ")));
            }
            cmd.arg("-");
        }
    }

    // The chat's project folder when it has one, so the environment note the
    // CLI adds to every prompt (working directory, "Is a git repository")
    // describes the project the model is working on rather than a scratch
    // folder. Nothing else comes in from it: no tools, no settings
    // (`--setting-sources ""`, which also keeps CLAUDE.md out), no MCP config
    // but ours (`--strict-mcp-config`). Without one, a scratch directory, so
    // neither CLI picks up anything from wherever the app happened to start.
    let cwd = workdir.map(std::path::Path::new).filter(|d| d.is_dir()).map(|d| d.to_path_buf()).unwrap_or_else(|| dir.clone());
    cmd.current_dir(&cwd)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);

    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            AppError::Provider(format!(
                "{} is not installed, or not on PATH. Install the `{}` CLI and sign in to it, then restart the app.",
                cli.label(),
                cli.program()
            ))
        } else {
            AppError::Provider(format!("could not start {}: {e}", cli.label()))
        }
    })?;
    let tree = crate::util::children::Tree::of(child.id());

    let mut stdin = child.stdin.take().expect("piped");
    let stdin = match cli {
        // Kept open: the next turn is written to the same process.
        Cli::Claude => {
            // Refused when it exited at once (an option it doesn't know): reading its answer tells why.
            if stdin.write_all(user_line(&prompt, &all_images(&req.messages)).as_bytes()).await.is_ok() {
                let _ = stdin.flush().await;
            }
            Some(stdin)
        }
        // Codex has no system-prompt flag, and starts once stdin closes.
        Cli::Codex => {
            let text = if system.trim().is_empty() {
                prompt
            } else {
                format!("<instructions>\n{system}\n</instructions>\n\n{prompt}")
            };
            tokio::spawn(async move {
                let _ = stdin.write_all(text.as_bytes()).await;
            });
            None
        }
    };
    let lines = BufReader::new(child.stdout.take().expect("piped")).lines();
    let stderr = drained(child.stderr.take());
    Ok(Run {
        cli,
        model: req.model.clone(),
        tools_sig: tools_sig(req),
        _tree: tree,
        child,
        stdin,
        lines,
        stderr,
        calls,
        users: Vec::new(),
        sent: (0, 0),
        gen: 0,
        _server: server,
        thread: None,
        _files: files,
    })
}

/// The CLI's reply to this request as an SSE response: from the chat's parked
/// run when the request continues it, otherwise from a new one.
pub async fn stream(cli: Cli, req: &ChatRequest, session: &str, workdir: Option<&str>) -> AppResult<reqwest::Response> {
    let key = run_key(session, cli, req, workdir);
    let run = match resume(&key, cli, req).await {
        Some(run) => run,
        None => {
            end_answered(session, req);
            spawn(cli, req, workdir).await?
        }
    };
    // Only a chat's own turn streams (a zone with no tools too); a title, a
    // summary or the router's pick asked of the same chat is answered and let go.
    let keep = req.stream;
    let messages = req.clone();

    struct St {
        run: Option<Run>,
        t: Translator,
        key: String,
        keep: bool,
        req: ChatRequest,
    }
    let t = Translator { thread: run.thread.clone(), resumed: run.sent.0 > 0, ..Default::default() };
    let st = St { run: Some(run), t, key, keep, req: messages };
    let error = |msg: &str| format!("data: {}\n\n", json!({ "error": { "message": msg } }));

    // Dropping the stream (stop button) without parking drops the run, and
    // kill_on_drop ends the process.
    let body = futures_util::stream::unfold(st, move |mut st| async move {
        let run = st.run.as_mut()?;
        loop {
            match run.lines.next_line().await {
                Ok(Some(line)) => {
                    let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { continue };
                    match st.t.line(run.cli, &v) {
                        Ok(chunks) if chunks.is_empty() => continue,
                        Ok(chunks) => {
                            let mut sse: String = chunks.iter().map(|c| format!("data: {c}\n\n")).collect();
                            // Codex emits parallel `item.started` calls back-to-back with no step-end event;
                            // collect any siblings that arrive together before finishing the step.
                            if run.cli == Cli::Codex && st.t.cut && !st.t.done {
                                if let Err(msg) = drain_codex_parallel(&mut run.lines, &mut st.t, &mut sse).await {
                                    st.run = None;
                                    return Some((Ok(error(&msg)), st));
                                }
                            }
                            if st.t.cut || st.t.done {
                                sse.push_str("data: [DONE]\n\n");
                                let mut run = st.run.take()?;
                                run.thread = st.t.thread.clone();
                                // A call cut off at the output limit is never made: the
                                // CLI goes on without the app (0.23.3), so the run goes.
                                if st.t.cut_short {
                                    return Some((Ok(sse), st));
                                }
                                // The calls wait on the bridge for the app's results.
                                if let Ok(mut list) = run.calls.lock() {
                                    for (id, name, args) in st.t.calls.drain(..) {
                                        let (tx, rx) = tokio::sync::oneshot::channel();
                                        let args = serde_json::from_str(&args).unwrap_or_else(|_| json!({}));
                                        list.push(Call { id, name, args, tx: Some(tx), rx: Some(rx) });
                                    }
                                }
                                // Parked before the [DONE] goes out: the reader
                                // drops the stream as soon as it sees it.
                                let alive = st.t.cut || run.stdin.is_some();
                                if st.keep && alive {
                                    park(st.key.clone(), run, &st.req);
                                }
                            }
                            return Some((Ok::<_, std::io::Error>(sse), st));
                        }
                        Err(msg) => {
                            st.run = None;
                            return Some((Ok(error(&msg)), st));
                        }
                    }
                }
                Ok(None) => {
                    // Exited without finishing: stderr says why.
                    let mut run = st.run.take()?;
                    let err = (&mut run.stderr).await.unwrap_or_default();
                    let err = [st.t.trouble.take().unwrap_or_default(), err].join("\n");
                    let status = run.child.wait().await.ok();
                    let msg = format!(
                        "{} exited ({}) without an answer: {}",
                        run.cli.label(),
                        status.map(|s| s.to_string()).unwrap_or_default(),
                        err.trim()
                    );
                    return Some((Ok(error(&msg)), st));
                }
                Err(e) => {
                    st.run = None;
                    return Some((Ok(error(&e.to_string())), st));
                }
            }
        }
    });

    let res = http::Response::builder()
        .status(200)
        .header("content-type", "text/event-stream")
        .body(reqwest::Body::wrap_stream(body))
        .map_err(|e| AppError::Other(e.to_string()))?;
    Ok(reqwest::Response::from(res))
}

/// Brief quiet window for Codex to emit sibling parallel `item.started` lines
/// before blocking on the MCP bridge.
const CODEX_PARALLEL_GRACE: std::time::Duration = std::time::Duration::from_millis(50);

async fn drain_codex_parallel<R: tokio::io::AsyncBufRead + Unpin>(
    lines: &mut tokio::io::Lines<R>,
    t: &mut Translator,
    sse: &mut String,
) -> Result<(), String> {
    while !t.done {
        match tokio::time::timeout(CODEX_PARALLEL_GRACE, lines.next_line()).await {
            Ok(Ok(Some(line))) => {
                let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { continue };
                let more = t.line(Cli::Codex, &v)?;
                for c in more {
                    sse.push_str(&format!("data: {c}\n\n"));
                }
            }
            Ok(Ok(None)) | Err(_) => {
                t.done = true;
                let end = json!({ "choices": [{ "index": 0, "delta": {}, "finish_reason": "tool_calls" }] });
                sse.push_str(&format!("data: {end}\n\n"));
            }
            Ok(Err(e)) => return Err(e.to_string()),
        }
    }
    Ok(())
}

/// The whole reply at once, for the callers that do not stream.
pub async fn complete(cli: Cli, req: &ChatRequest, session: &str, workdir: Option<&str>) -> AppResult<ChatResponse> {
    let res = stream(cli, req, session, workdir).await?;
    let mut events = eventsource_stream::Eventsource::eventsource(res.bytes_stream());
    let (mut content, mut usage) = (String::new(), None);
    while let Some(ev) = events.next().await {
        let ev = ev.map_err(|e| AppError::Provider(e.to_string()))?;
        if ev.data == "[DONE]" {
            break;
        }
        if let Some(msg) = stream_error(&ev.data) {
            return Err(AppError::Provider(msg));
        }
        let Ok(chunk) = serde_json::from_str::<StreamChunk>(&ev.data) else { continue };
        if chunk.usage.is_some() {
            usage = chunk.usage;
        }
        for c in chunk.choices {
            content.push_str(c.delta.content.as_deref().unwrap_or(""));
        }
    }
    Ok(ChatResponse {
        choices: vec![ChatChoice {
            message: ChatMessage {
                role: "assistant".into(),
                content: Some(MessageContent::Text(content)),
                tool_calls: None,
                tool_call_id: None,
                name: None,
                reasoning_content: None,
            },
            finish_reason: Some("stop".into()),
        }],
        usage,
    })
}

/// The message of an `{"error": …}` frame — how OpenAI-compatible servers, and
/// this module, report a failure inside a stream that has already started.
pub fn stream_error(data: &str) -> Option<String> {
    if !data.contains("\"error\"") {
        return None;
    }
    let v: Value = serde_json::from_str(data).ok()?;
    let e = v.get("error").filter(|e| !e.is_null())?;
    Some(e.get("message").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(role: &str, text: &str) -> ChatMessage {
        ChatMessage { role: role.into(), content: Some(MessageContent::Text(text.into())), tool_calls: None, tool_call_id: None, name: None, reasoning_content: None }
    }

    #[test]
    fn base_urls_and_models() {
        assert_eq!(Cli::from_base_url("cli://Claude/"), Some(Cli::Claude));
        assert_eq!(Cli::from_base_url("cli://codex"), Some(Cli::Codex));
        assert_eq!(Cli::from_base_url("http://localhost:11434/v1"), None);
        assert_eq!(safe_model("default").unwrap(), None);
        assert_eq!(safe_model("claude-opus-5-5[1m]").unwrap(), Some("claude-opus-5-5[1m]"));
        assert!(safe_model("sonnet & calc").is_err(), "cmd.exe metacharacters");
        assert_eq!(side_model("cli://claude", "opus"), "haiku");
        assert_eq!(side_model("cli://codex", "gpt-5"), "gpt-5");
        assert_eq!(side_model("https://api.example.com/v1", "opus"), "opus");
        assert_eq!(effort(Cli::Claude, Some("high")), Some("high"));
        assert_eq!(effort(Cli::Claude, Some("minimal")), None, "not a level Claude Code takes");
        assert_eq!(effort(Cli::Codex, Some("minimal")), Some("minimal"));
        assert_eq!(effort(Cli::Codex, Some("xhigh")), Some("xhigh"));
        assert_eq!(effort(Cli::Codex, Some("max")), None);
        let r = |e: Option<&str>| {
            let mut r = ChatRequest { model: "opus".into(), messages: vec![], temperature: None, max_tokens: None, top_p: None,
                tools: None, tool_choice: None, reasoning_effort: None, chat_template_kwargs: None,
                thinking_extra: Default::default(), thinking_ask: None, stream_options: None, stream: true };
            r.reasoning_effort = e.map(str::to_string);
            run_key("c", Cli::Claude, &r, None)
        };
        assert_ne!(r(Some("low")), r(Some("high")), "a new effort needs a new process");
        let c = crate::llm::thinking::controls("opus", "cli://claude", true, "high");
        assert_eq!(c.reasoning_effort.as_deref(), Some("high"));
        assert_eq!(claude_system(String::new()), "You are a helpful assistant.", "never Claude Code's own");
        assert_eq!(claude_system("Be terse.".into()), "Be terse.");
    }

    fn with_image(role: &str, text: &str, url: &str) -> ChatMessage {
        let mut parts = vec![ContentPart::ImageUrl { image_url: ImageUrl { url: url.into(), detail: Some("low".into()) } }];
        if !text.is_empty() {
            parts.insert(0, ContentPart::Text { text: text.into() });
        }
        ChatMessage { role: role.into(), content: Some(MessageContent::Parts(parts)), tool_calls: None, tool_call_id: None, name: None, reasoning_content: None }
    }

    #[test]
    fn a_changed_system_prompt_or_folder_starts_a_fresh_run() {
        let req = |m: Vec<ChatMessage>| ChatRequest {
            model: "haiku".into(),
            messages: m,
            temperature: None, max_tokens: None, top_p: None, tools: None, tool_choice: None,
            reasoning_effort: None, chat_template_kwargs: None, thinking_extra: Default::default(),
            thinking_ask: None, stream_options: None, stream: true,
        };
        let key = |m: Vec<ChatMessage>, dir| run_key("chat", Cli::Claude, &req(m), dir);
        let base = key(vec![msg("system", "Memory: tabs."), msg("user", "hi")], Some("/p"));
        // The next turn, and a step note after a tool result, follow on.
        assert_eq!(base, key(vec![msg("system", "Memory: tabs."), msg("user", "hi"), msg("assistant", "yo"), msg("user", "more")], Some("/p")));
        assert_eq!(base, key(vec![msg("system", "Memory: tabs."), msg("user", "hi"), msg("system", "3 steps left")], Some("/p")));
        // A new memory or skill in the system prompt, or another folder, does not.
        assert_ne!(base, key(vec![msg("system", "Memory: spaces."), msg("user", "hi")], Some("/p")));
        assert_ne!(base, key(vec![msg("system", "Memory: tabs."), msg("user", "hi")], Some("/q")));
        assert_ne!(base, key(vec![msg("system", "Memory: tabs."), msg("user", "hi")], None));
    }

    #[test]
    fn images_go_to_claude_as_content_blocks() {
        // No images: the line is byte for byte what it always was.
        assert_eq!(
            user_line("hi", &all_images(&[msg("user", "hi")])),
            "{\"message\":{\"content\":[{\"text\":\"hi\",\"type\":\"text\"}],\"role\":\"user\"},\"type\":\"user\"}\n"
        );
        let shot = with_image("user", "", "data:image/png;base64,iVBORw0");
        let linked = with_image("user", "and this?", "https://example.com/a.jpg");
        let line: Value = serde_json::from_str(&user_line("what is this?", &all_images(&[shot.clone(), linked.clone()]))).unwrap();
        let content = line["message"]["content"].as_array().unwrap();
        assert_eq!(content[0]["text"], "what is this?", "the text first");
        assert_eq!(content[1], json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBORw0"}}));
        assert_eq!(content[2], json!({"type": "image", "source": {"type": "url", "url": "https://example.com/a.jpg"}}));
        assert_eq!(all_images(&[msg("assistant", "x"), with_image("tool", "", "data:image/png;base64,AA")]).len(), 1, "a tool's picture too");
        // An earlier message says its image went to the end; the prompt text is unchanged otherwise.
        let (_, p) = flatten(&[shot.clone(), msg("assistant", "a cat"), msg("user", "name it")]);
        assert!(p.contains("[User]\n\n[1 image from this message, attached at the end]"), "{p}");
        // Two image-only messages are two different messages to the resume check.
        assert_ne!(user_hashes(&[shot]), user_hashes(&[with_image("user", "", "data:image/png;base64,BB")]));
    }

    /// The per-project tail leaves the system prompt, so it is the same file in
    /// every chat with the zone and Claude Code reads it from cache.
    #[test]
    fn the_per_project_tail_leaves_the_system_prompt() {
        let env = "<env>\n  Working directory: /a\n</env>\n\n# Repository map\n\n  def f";
        let (head, tail) = split_volatile(format!("Be terse.\n\n# Memory\n- x\n\n{env}"));
        assert_eq!((head.as_str(), tail.as_deref()), ("Be terse.\n\n# Memory\n- x", Some(env)));
        assert_eq!(split_volatile(env.into()), (String::new(), Some(env.into())));
        assert_eq!(split_volatile("Be terse.".into()), ("Be terse.".into(), None));
    }

    #[test]
    fn a_conversation_flattens_to_system_and_prompt() {
        let (sys, p) = flatten(&[msg("system", "Be terse."), msg("user", "hi")]);
        assert_eq!((sys.as_str(), p.as_str()), ("Be terse.", "hi"), "one turn is sent as-is");

        let (_, p) = flatten(&[msg("user", "one"), msg("assistant", "two"), msg("user", "three")]);
        assert!(p.contains("[User]\none") && p.contains("[Assistant]\ntwo"));
        assert!(p.ends_with("</conversation_so_far>\n\nthree"));
    }

    #[test]
    fn claude_events_become_chunks() {
        let mut t = Translator::default();
        let text = json!({"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hi"}}});
        let out = t.line(Cli::Claude, &text).unwrap();
        let c: StreamChunk = serde_json::from_value(out[0].clone()).unwrap();
        assert_eq!(c.choices[0].delta.content.as_deref(), Some("Hi"));

        let think = json!({"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"hm"}}});
        let c: StreamChunk = serde_json::from_value(t.line(Cli::Claude, &think).unwrap()[0].clone()).unwrap();
        assert_eq!(c.choices[0].delta.reasoning_content.as_deref(), Some("hm"));

        // The full `assistant` message repeats the deltas and must not double them.
        assert!(t.line(Cli::Claude, &json!({"type":"assistant","message":{}})).unwrap().is_empty());

        let done = json!({"type":"result","is_error":false,"usage":{"input_tokens":2,"cache_creation_input_tokens":10,"cache_read_input_tokens":5,"output_tokens":7}});
        let out = t.line(Cli::Claude, &done).unwrap();
        let u: StreamChunk = serde_json::from_value(out[1].clone()).unwrap();
        let u = u.usage.unwrap();
        assert_eq!((u.prompt_tokens, u.cached_prompt_tokens(), u.completion_tokens), (17, 5, 7));
        assert!(t.done);

        // After tool steps, `result` totals them all; only this message is booked.
        let mut t = Translator::default();
        let ev = |e: Value| json!({ "type": "stream_event", "event": e });
        t.line(Cli::Claude, &ev(json!({"type":"message_start","message":{"usage":{"input_tokens":1000,"cache_read_input_tokens":0,"output_tokens":1}}}))).unwrap();
        t.line(Cli::Claude, &ev(json!({"type":"message_delta","usage":{"input_tokens":null,"output_tokens":20}}))).unwrap();
        let out = t.line(Cli::Claude, &json!({"type":"result","is_error":false,"usage":{"input_tokens":3000,"output_tokens":60}})).unwrap();
        let u = serde_json::from_value::<StreamChunk>(out[1].clone()).unwrap().usage.unwrap();
        assert_eq!((u.prompt_tokens, u.completion_tokens), (1000, 20));

        let err = json!({"type":"result","is_error":true,"result":"Not logged in"});
        assert_eq!(Translator::default().line(Cli::Claude, &err).unwrap_err(), "Not logged in");
    }

    #[test]
    fn claude_cache_writes_are_kept_apart_with_their_ttl() {
        // A real result line (bench round 1205c, Sonnet), its cost $0.1041796.
        let real = json!({"type": "result", "is_error": false, "total_cost_usd": 0.1041796, "usage": {"input_tokens": 6,
            "cache_creation_input_tokens": 18367, "cache_read_input_tokens": 66696, "output_tokens": 2403,
            "cache_creation": {"ephemeral_1h_input_tokens": 18367, "ephemeral_5m_input_tokens": 0}, "service_tier": "standard"}});
        let out = Translator::default().line(Cli::Claude, &real).unwrap();
        let u = serde_json::from_value::<StreamChunk>(out[1].clone()).unwrap().usage.unwrap();
        assert_eq!((u.prompt_tokens, u.cached_prompt_tokens(), u.completion_tokens), (85069, 66696, 2403));
        assert_eq!(u.cache_write_tokens(), (18367, 18367));
        // A tool-calling message's own usage: a 5-minute write.
        let mut t = Translator::default();
        let ev = |e: Value| json!({ "type": "stream_event", "event": e });
        t.line(Cli::Claude, &ev(json!({"type":"message_start","message":{"usage":{"input_tokens":2,"cache_read_input_tokens":100,
            "cache_creation_input_tokens":40,"cache_creation":{"ephemeral_5m_input_tokens":40,"ephemeral_1h_input_tokens":0},"output_tokens":1}}}))).unwrap();
        t.line(Cli::Claude, &ev(json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"t1","name":"mcp__multizone__read"}}))).unwrap();
        t.line(Cli::Claude, &ev(json!({"type":"message_delta","usage":{"output_tokens":9}}))).unwrap();
        let out = t.line(Cli::Claude, &ev(json!({"type":"message_stop"}))).unwrap();
        let u = serde_json::from_value::<StreamChunk>(out[1].clone()).unwrap().usage.unwrap();
        assert_eq!((u.prompt_tokens, u.cache_write_tokens()), (142, (40, 0)));
    }

    #[test]
    fn claude_rate_limit_event_is_kept_for_the_meter() {
        let mut t = Translator::default();
        // Missing info is ignored, not stored as null.
        assert!(t.line(Cli::Claude, &json!({"type":"rate_limit_event"})).unwrap().is_empty());
        let ev = json!({"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resetsAt":1796183400,
            "rateLimitType":"five_hour","unifiedWindows":{"five_hour":{"utilization":1.0,"resetsAt":1796183400,"status":"rejected"},
            "seven_day":{"utilization":0.47,"resetsAt":1796324400,"status":"allowed"}}}});
        assert!(t.line(Cli::Claude, &ev).unwrap().is_empty(), "no chunks: it is not part of the answer");
        let got = plan_usage_of(Cli::Claude).unwrap();
        assert_eq!(got["status"], "rejected");
        assert_eq!(got["unifiedWindows"]["seven_day"]["utilization"], 0.47);
        assert!(got["seenAt"].as_i64().unwrap() > 0);
        assert!(plan_usage()["claude"].is_object());
        assert!(t.line(Cli::Claude, &json!({"type":"result","is_error":true,"result":"You've hit your limit · resets 9pm"})).is_err());
    }

    #[test]
    fn codex_events_become_chunks() {
        let mut t = Translator::default();
        let msg = json!({"type":"item.completed","item":{"id":"i1","type":"agent_message","text":"Done."}});
        let c: StreamChunk = serde_json::from_value(t.line(Cli::Codex, &msg).unwrap()[0].clone()).unwrap();
        assert_eq!(c.choices[0].delta.content.as_deref(), Some("Done."));
        let cmd = json!({"type":"item.completed","item":{"type":"command_execution","command":"ls"}});
        assert!(t.line(Cli::Codex, &cmd).unwrap().is_empty());
        let end = json!({"type":"turn.completed","usage":{"input_tokens":100,"cached_input_tokens":40,"output_tokens":9}});
        let u: StreamChunk = serde_json::from_value(t.line(Cli::Codex, &end).unwrap()[1].clone()).unwrap();
        assert_eq!(u.usage.unwrap().cached_prompt_tokens(), 40);
        let fail = json!({"type":"turn.failed","error":{"message":"usage limit"}});
        assert_eq!(t.line(Cli::Codex, &fail).unwrap_err(), "usage limit");
    }

    /// Codex's one count covers all its steps, and each was booked as it ended: booked again, a chat looked many times as full.
    #[test]
    fn codexs_total_is_not_booked_on_top_of_its_steps() {
        let mut t = Translator { resumed: true, ..Default::default() };
        let end = t.line(Cli::Codex, &json!({"type":"turn.completed","usage":{"input_tokens":90000,"output_tokens":9}})).unwrap();
        assert!(t.done && end.len() == 1 && end[0]["usage"].is_null(), "{end:?}");
    }

    #[test]
    fn codex_gets_its_pictures_as_files() {
        let dir = tempfile::tempdir().unwrap();
        let shots = [with_image("tool", "", "data:image/jpeg;base64,/9j/"), with_image("user", "", "https://example.com/a.png")];
        let (files, links) = image_files(&all_images(&shots), dir.path()).unwrap();
        assert_eq!((files.len(), links), (1, vec!["https://example.com/a.png".to_string()]));
        assert!(files[0].path.extension().is_some_and(|e| e == "jpg") && std::fs::read(&files[0].path).unwrap() == [0xff, 0xd8, 0xff]);
        drop(files);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "gone with the run");
    }

    /// Codex says what it is about to do, then the answer; and it reports a dropped connection it is already mending
    /// ("Reconnecting... 1/5") the same way as a failure. Only the end of the turn is the end.
    #[test]
    fn codexs_messages_are_kept_apart_and_its_reconnecting_is_not_the_end() {
        let mut t = Translator::default();
        let mut said = String::new();
        for (kind, text) in [("reasoning", "hm"), ("agent_message", "I'll look at the files."), ("agent_message", "It is a tab.")] {
            let v = json!({"type":"item.completed","item":{"id":"i","type":kind,"text":text}});
            for c in t.line(Cli::Codex, &v).unwrap() {
                said.push_str(c["choices"][0]["delta"]["content"].as_str().unwrap_or(""));
            }
        }
        assert_eq!(said, "I'll look at the files.\n\nIt is a tab.");
        assert!(t.line(Cli::Codex, &json!({"type":"error","message":"Reconnecting... 1/5"})).is_ok_and(|c| c.is_empty()));
        assert!(t.line(Cli::Codex, &json!({"type":"turn.completed","usage":{}})).is_ok());
    }

    #[test]
    fn a_claude_tool_call_is_handed_back_and_the_run_cut() {
        let mut t = Translator::default();
        let ev = |e: Value| json!({ "type": "stream_event", "event": e });
        let start = ev(json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_1","name":"mcp__multizone__read_file","input":{}}}));
        let c: StreamChunk = serde_json::from_value(t.line(Cli::Claude, &start).unwrap()[0].clone()).unwrap();
        let tc = &c.choices[0].delta.tool_calls.as_ref().unwrap()[0];
        assert_eq!((tc.index, tc.id.as_deref()), (Some(0), Some("toolu_1")));
        assert_eq!(tc.function.as_ref().unwrap().name.as_deref(), Some("read_file"), "prefix stripped");

        let args = ev(json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"path\":"}}));
        let c: StreamChunk = serde_json::from_value(t.line(Cli::Claude, &args).unwrap()[0].clone()).unwrap();
        let tc = &c.choices[0].delta.tool_calls.as_ref().unwrap()[0];
        assert_eq!(tc.function.as_ref().unwrap().arguments.as_deref(), Some("{\"path\":"));

        t.line(Cli::Claude, &ev(json!({"type":"message_delta","usage":{"input_tokens":3,"output_tokens":4}}))).unwrap();
        let out = t.line(Cli::Claude, &ev(json!({"type":"message_stop"}))).unwrap();
        let c: StreamChunk = serde_json::from_value(out[0].clone()).unwrap();
        assert_eq!(c.choices[0].finish_reason.as_deref(), Some("tool_calls"));
        assert!(t.cut && out.len() == 2, "cut, with usage");

        // Cut off at the output limit mid-call: `length`, not a call to make.
        let mut short = Translator::default();
        short.line(Cli::Claude, &start).unwrap();
        short.line(Cli::Claude, &ev(json!({"type":"message_delta","delta":{"stop_reason":"max_tokens"},"usage":{"output_tokens":4}}))).unwrap();
        let out = short.line(Cli::Claude, &ev(json!({"type":"message_stop"}))).unwrap();
        let c: StreamChunk = serde_json::from_value(out[0].clone()).unwrap();
        assert_eq!(c.choices[0].finish_reason.as_deref(), Some("length"));
        assert!(short.cut && short.cut_short);

        // A bare tool name is refused by the CLI itself: not the app's to run,
        // and the message goes on to the CLI's next step uncut.
        let mut bare = Translator::default();
        let start_bare = ev(json!({"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_2","name":"bash","input":{}}}));
        assert!(bare.line(Cli::Claude, &start_bare).unwrap().is_empty());
        assert!(bare.line(Cli::Claude, &ev(json!({"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{}"}}))).unwrap().is_empty());
        assert!(bare.line(Cli::Claude, &ev(json!({"type":"message_stop"}))).unwrap().is_empty());
        assert!(!bare.cut && bare.calls.is_empty());

        // A message with no tool calls is not cut; it ends on `result`.
        let mut plain = Translator::default();
        assert!(plain.line(Cli::Claude, &ev(json!({"type":"message_stop"}))).unwrap().is_empty());
        assert!(!plain.cut);
    }

    #[test]
    fn a_codex_tool_call_is_handed_back() {
        let mut t = Translator::default();
        let other = json!({"type":"item.started","item":{"type":"mcp_tool_call","server":"github","tool":"x","arguments":{}}});
        assert!(t.line(Cli::Codex, &other).unwrap().is_empty(), "someone else's server");
        let ours = json!({"type":"item.started","item":{"id":"item_2","type":"mcp_tool_call","server":"multizone","tool":"list_dir","arguments":{"path":"."}}});
        let out = t.line(Cli::Codex, &ours).unwrap();
        let c: StreamChunk = serde_json::from_value(out[0].clone()).unwrap();
        let tc = c.choices[0].delta.tool_calls.as_ref().unwrap()[0].clone();
        let f = tc.function.unwrap();
        assert_eq!((f.name.as_deref(), f.arguments.as_deref()), (Some("list_dir"), Some("{\"path\":\".\"}")));
        assert!(t.cut);
        // The next run counts from item_1 again: its call is another one, and the bridge waits for it under the id the chat has.
        assert!(tc.id.as_deref() == Some(t.calls[0].0.as_str()) && tc.id.as_deref() != Some("item_2"));
        let mut next = Translator::default();
        next.line(Cli::Codex, &ours).unwrap();
        assert_ne!(next.calls[0].0, t.calls[0].0);
    }

    #[tokio::test]
    async fn codex_parallel_tool_calls_are_all_collected_in_one_step() {
        let (mut tx, rx) = tokio::io::duplex(4096);
        let first = json!({"type":"item.started","item":{"id":"item_1","type":"mcp_tool_call","server":"multizone","tool":"read","arguments":{"path":"a.rs"}}});
        let second = json!({"type":"item.started","item":{"id":"item_2","type":"mcp_tool_call","server":"multizone","tool":"read","arguments":{"path":"b.rs"}}});
        tokio::spawn(async move {
            let _ = tx.write_all(format!("{second}\n").as_bytes()).await;
            // Stay open (like Codex waiting on the MCP bridge) until dropped.
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        });

        let mut t = Translator::default();
        let chunks = t.line(Cli::Codex, &first).unwrap();
        let mut sse: String = chunks.iter().map(|c| format!("data: {c}\n\n")).collect();
        let mut lines = BufReader::new(rx).lines();
        drain_codex_parallel(&mut lines, &mut t, &mut sse).await.unwrap();

        assert!(t.cut && t.done);
        assert_eq!(t.calls.len(), 2);
        assert_eq!(t.calls[0].2, "{\"path\":\"a.rs\"}");
        assert_eq!(t.calls[1].2, "{\"path\":\"b.rs\"}");
        assert!(sse.contains(r#""index":0"#) && sse.contains(r#""index":1"#), "{sse}");
        assert!(sse.contains(r#""finish_reason":"tool_calls""#), "{sse}");
    }

    #[test]
    fn tool_history_reads_as_a_transcript() {
        let mut a = msg("assistant", "");
        a.content = None;
        a.tool_calls = Some(vec![ToolCall {
            id: "c1".into(),
            call_type: "function".into(),
            function: FunctionCall { name: "read_file".into(), arguments: "{\"path\":\"a\"}".into() },
            replay: None,
        }]);
        let mut r = msg("tool", "hello");
        r.tool_call_id = Some("c1".into());
        let (_, p) = flatten(&[msg("user", "read a"), a, r]);
        assert!(p.contains("[Assistant called read_file]\n{\"path\":\"a\"}"), "{p}");
        assert!(p.contains("[Result of read_file]\nhello"), "{p}");
        assert!(p.ends_with("Continue."), "a turn after a tool result has no new user message");
    }

    #[tokio::test]
    async fn the_bridge_answers_a_call_with_the_apps_result() {
        let tools = json!([{ "name": "read_file" }]);
        let calls: Calls = Default::default();
        let init = rpc(&tools, &calls, &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}})).await.unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
        assert!(rpc(&tools, &calls, &json!({"jsonrpc":"2.0","method":"notifications/initialized"})).await.is_none());
        let list = rpc(&tools, &calls, &json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).await.unwrap();
        assert_eq!(list["result"]["tools"][0]["name"], "read_file");

        // The CLI calls before the app has registered the call: it waits.
        let msg = json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"read_file","arguments":{"path":"a"}}});
        let (t2, c2) = (tools.clone(), calls.clone());
        let pending = tokio::spawn(async move { rpc(&t2, &c2, &msg).await });
        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        let (tx, rx) = tokio::sync::oneshot::channel();
        calls.lock().unwrap().push(Call { id: "t1".into(), name: "read_file".into(), args: json!({"path":"a"}), tx: None, rx: Some(rx) });
        tx.send(("contents of a".into(), image_blocks(&with_image("tool", "", "data:image/png;base64,AA")))).unwrap();
        let reply = pending.await.unwrap().unwrap();
        assert_eq!(reply["result"]["content"][0]["text"], "contents of a");
        assert_eq!(reply["result"]["content"][1], json!({"type":"image","data":"AA","mimeType":"image/png"}));
        assert_eq!(reply["result"]["isError"], false);
    }

    #[test]
    fn a_request_continues_a_run_only_when_it_follows_on() {
        let base = vec![msg("system", "s"), msg("user", "read a")];
        let users = user_hashes(&base);
        let mut called = msg("assistant", "");
        called.tool_calls = Some(vec![ToolCall {
            id: "t1".into(),
            call_type: "function".into(),
            function: FunctionCall { name: "read_file".into(), arguments: "{}".into() },
            replay: None,
        }]);
        let mut result = msg("tool", "A");
        result.tool_call_id = Some("t1".into());
        let req = |m: Vec<ChatMessage>| ChatRequest {
            model: "m".into(), messages: m, temperature: None, max_tokens: None, top_p: None, tools: None,
            tool_choice: None, reasoning_effort: None, chat_template_kwargs: None, thinking_extra: Default::default(),
            thinking_ask: None, stream_options: None, stream: true,
        };
        let pending = vec!["t1".to_string()];
        let step = [base.clone(), vec![called.clone(), result.clone(), msg("system", "two steps left")]].concat();
        assert_eq!(
            resume_plan(&users, &pending, true, &req(step)),
            Some(Resume::Results(vec![("t1".into(), "A\n\n<system_note>\ntwo steps left\n</system_note>".into(), vec![])])),
            "the result, with the nudge riding on it",
        );
        // A note the app adds after a failed step is a user message it marked:
        // it rides on the result too, rather than starting the run over.
        mark_note(&msg("user", "the read failed: fix the path"));
        let failed = [base.clone(), vec![called.clone(), result.clone(), msg("user", "the read failed: fix the path")]].concat();
        assert_eq!(
            resume_plan(&users, &pending, true, &req(failed)),
            Some(Resume::Results(vec![("t1".into(), "A\n\n<system_note>\nthe read failed: fix the path\n</system_note>".into(), vec![])])),
        );
        // The turn ended on the call (`ask_user`): the user's answer rides on
        // the result rather than restarting the CLI with the whole transcript.
        let answered = [base.clone(), vec![called.clone(), result.clone(), msg("user", "b, not a")]].concat();
        assert_eq!(
            resume_plan(&users, &pending, true, &req(answered)),
            Some(Resume::Results(vec![("t1".into(), "A\n\n<user_reply>\nb, not a\n</user_reply>".into(), vec![])])),
        );
        let shown = [base.clone(), vec![called.clone(), result.clone(), with_image("user", "this one", "data:image/png;base64,AA")]].concat();
        assert_eq!(resume_plan(&users, &pending, true, &req(shown)), None, "images take a fresh run");
        let twice = [base.clone(), vec![called.clone(), result.clone(), msg("assistant", "?"), msg("user", "b")]].concat();
        assert_eq!(resume_plan(&users, &pending, true, &req(twice)), None, "a reply the run never saw");
        let edited = vec![msg("system", "s"), msg("user", "read b"), called.clone(), result.clone()];
        assert_eq!(resume_plan(&users, &pending, true, &req(edited)), None, "an edited message");

        // Idle between turns: one new user message continues it.
        let done = [base.clone(), vec![called, result, msg("assistant", "A says hi")]].concat();
        let users = user_hashes(&done);
        let next = [done.clone(), vec![msg("user", "thanks")]].concat();
        assert_eq!(resume_plan(&users, &[], true, &req(next.clone())), Some(Resume::User("thanks".into(), vec![])));
        assert_eq!(resume_plan(&users, &[], false, &req(next)), None, "Codex cannot take another turn");
        assert_eq!(resume_plan(&users, &[], true, &req(base)), None, "a regenerated reply");

        // A turn opened with a per-turn note (recalled memories) beside the
        // message: next turn the note is gone from history, and the new turn's
        // own note rides along with its message.
        mark_note(&msg("user", "memories: tabs"));
        let noted = vec![msg("system", "s"), msg("user", "memories: tabs"), msg("user", "read a"), msg("assistant", "done")];
        let users = user_hashes(&noted);
        assert_eq!(users.len(), 1);
        let next = vec![msg("system", "s"), msg("user", "read a"), msg("assistant", "done"), msg("user", "memories: tabs"), msg("user", "and b")];
        assert_eq!(resume_plan(&users, &[], true, &req(next)), Some(Resume::User("memories: tabs\n\nand b".into(), vec![])));
        let rewritten = vec![msg("system", "s"), msg("user", "read c"), msg("assistant", "done"), msg("user", "and b")];
        assert_eq!(resume_plan(&users, &[], true, &req(rewritten)), None, "an edited message is not a dropped note");
        let regenerated = vec![msg("system", "s"), msg("user", "memories: tabs"), msg("user", "read a")];
        assert_eq!(resume_plan(&users, &[], true, &req(regenerated)), None, "a regenerated first reply");
        // A stored message deleted from the last turn: the parked run still
        // holds it, so it must not be resumed. Two stored messages and a note.
        let two = vec![msg("system", "s"), msg("user", "read a"), msg("user", "memories: tabs"), msg("user", "and c"), msg("assistant", "done")];
        let users = user_hashes(&two);
        let deleted = vec![msg("system", "s"), msg("user", "read a"), msg("assistant", "done"), msg("user", "and b")];
        assert_eq!(resume_plan(&users, &[], true, &req(deleted)), None, "a deleted message is not a dropped note");
        let kept = vec![msg("system", "s"), msg("user", "read a"), msg("user", "and c"), msg("assistant", "done"), msg("user", "and b")];
        assert_eq!(resume_plan(&users, &[], true, &req(kept)), Some(Resume::User("and b".into(), vec![])), "only the note dropped");
    }

    #[test]
    fn a_nudge_after_a_finished_reply_goes_to_the_idle_run() {
        let req = |m: Vec<ChatMessage>| ChatRequest {
            model: "m".into(), messages: m, temperature: None, max_tokens: None, top_p: None, tools: None,
            tool_choice: None, reasoning_effort: None, chat_template_kwargs: None, thinking_extra: Default::default(),
            thinking_ask: None, stream_options: None, stream: true,
        };
        let asked = vec![msg("system", "s"), msg("user", "fix the build")];
        let sent = (asked.len(), sent_hash(&asked));
        mark_note(&msg("user", "checks failed: 2 tests"));
        let nudged = [asked.clone(), vec![msg("assistant", "Fixed."), msg("user", "checks failed: 2 tests")]].concat();
        // The idle-turn check sees no new turn (notes open none), so this is the only way on.
        assert_eq!(resume_plan(&user_hashes(&asked), &[], true, &req(nudged.clone())), None);
        assert_eq!(notes_plan(sent, &req(nudged)), Some(Resume::User("checks failed: 2 tests".into(), vec![])));
        let empty = [asked.clone(), vec![msg("user", "checks failed: 2 tests")]].concat();
        assert_eq!(notes_plan(sent, &req(empty)), Some(Resume::User("checks failed: 2 tests".into(), vec![])), "an empty reply was not kept");
        let typed = [asked.clone(), vec![msg("assistant", "Fixed."), msg("user", "thanks")]].concat();
        assert_eq!(notes_plan(sent, &req(typed)), None, "a user's message is a new turn");
        let edited = vec![msg("system", "s"), msg("user", "fix the tests"), msg("assistant", "Fixed."), msg("user", "checks failed: 2 tests")];
        assert_eq!(notes_plan(sent, &req(edited)), None);
    }

    /// A steer is stored as typed (text plus hidden parts) but reached the
    /// model as a note; marked in its stored shape, the next turn's history,
    /// where it sits mid-turn, still follows on.
    #[test]
    fn a_stored_steer_marked_as_a_note_does_not_break_the_next_turn() {
        let req = |m: Vec<ChatMessage>| ChatRequest {
            model: "m".into(), messages: m, temperature: None, max_tokens: None, top_p: None, tools: None,
            tool_choice: None, reasoning_effort: None, chat_template_kwargs: None, thinking_extra: Default::default(),
            thinking_ask: None, stream_options: None, stream: true,
        };
        let stored = vec![ContentPart::Text { text: "use b".into() }, ContentPart::HiddenText { text: "[file b]".into() }];
        mark_note(&ChatMessage { content: Some(MessageContent::Parts(stored)), ..msg("user", "") });
        mark_note(&msg("user", "sent while working: use b")); // the note it was delivered as
        let mut result = msg("tool", "A");
        result.tool_call_id = Some("t1".into());
        let mut called = msg("assistant", "");
        called.tool_calls = Some(vec![ToolCall { id: "t1".into(), call_type: "function".into(),
            function: FunctionCall { name: "read".into(), arguments: "{}".into() }, replay: None }]);
        let answered = vec![msg("system", "s"), msg("user", "read a"), called.clone(), result.clone(), msg("user", "sent while working: use b"), msg("assistant", "done")];
        let users = user_hashes(&answered);
        // History unhides the hidden part, as `build_message_history` does.
        let unhidden = ChatMessage { content: Some(MessageContent::Parts(vec![ContentPart::Text { text: "use b".into() }, ContentPart::Text { text: "[file b]".into() }])), ..msg("user", "") };
        let next = vec![msg("system", "s"), msg("user", "read a"), called, result, unhidden, msg("assistant", "done"), msg("user", "thanks")];
        assert_eq!(resume_plan(&users, &[], true, &req(next)), Some(Resume::User("thanks".into(), vec![])));
    }

    #[test]
    fn a_run_mid_turn_is_the_last_to_be_evicted() {
        let (a, b, c) = ("a".to_string(), "b".to_string(), "c".to_string());
        assert_eq!(evictee([(&a, true, 1), (&b, false, 5), (&c, false, 3)].into_iter()), Some(c.clone()), "the oldest idle one");
        assert_eq!(evictee([(&a, true, 4), (&b, true, 2)].into_iter()), Some(b), "all mid-turn: the oldest");
    }

    #[test]
    fn an_error_frame_is_read_as_an_error() {
        assert_eq!(stream_error(r#"{"error":{"message":"usage limit reached"}}"#).as_deref(), Some("usage limit reached"));
        assert_eq!(stream_error(r#"{"choices":[],"error":null}"#), None);
        assert_eq!(stream_error(r#"{"choices":[{"delta":{"content":"the error was"}}]}"#), None);
    }

    /// A fake Claude Code run parked on the app's `bash` call `toolu_1`, its
    /// stdout written by `script`; with the request that brings the result.
    #[cfg(unix)]
    async fn parked(session: &str, script: &str) -> (String, ChatRequest, u32) {
        let req = |m: Vec<ChatMessage>| ChatRequest {
            model: "m".into(), messages: m, temperature: None, max_tokens: None, top_p: None, tools: None,
            tool_choice: None, reasoning_effort: None, chat_template_kwargs: None, thinking_extra: Default::default(),
            thinking_ask: None, stream_options: None, stream: true,
        };
        let base = vec![msg("system", "s"), msg("user", "fix it")];
        let mut called = msg("assistant", "");
        called.tool_calls = Some(vec![ToolCall {
            id: "toolu_1".into(),
            call_type: "function".into(),
            function: FunctionCall { name: "bash".into(), arguments: "{}".into() },
            replay: None,
        }]);
        let mut result = msg("tool", "Command timed out after 600s");
        result.tool_call_id = Some("toolu_1".into());
        let next = req([base.clone(), vec![called, result]].concat());
        let mut child = tokio::process::Command::new("sh")
            .args(["-c", script])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .process_group(0)
            .spawn()
            .unwrap();
        let pid = child.id().unwrap();
        let (tx, _rx) = tokio::sync::oneshot::channel();
        let calls: Calls = Default::default();
        // The bridge already took its half: the CLI's tools/call came in.
        calls.lock().unwrap().push(Call { id: "toolu_1".into(), name: "bash".into(), args: json!({}), tx: Some(tx), rx: None });
        let run = Run {
            cli: Cli::Claude, model: "m".into(), tools_sig: tools_sig(&next),
            stdin: child.stdin.take(), lines: BufReader::new(child.stdout.take().unwrap()).lines(), stderr: drained(child.stderr.take()),
            _tree: crate::util::children::Tree::of(Some(pid)), child, calls, users: Vec::new(), sent: (0, 0), gen: 0, _server: None, thread: None, _files: vec![],
        };
        let key = run_key(session, Cli::Claude, &next, None);
        park(key.clone(), run, &req(base));
        (key, next, pid)
    }

    #[cfg(unix)]
    fn req_without_result(r: &ChatRequest) -> ChatRequest {
        let mut r = r.clone();
        r.messages.retain(|m| m.role != "tool");
        r
    }

    #[cfg(unix)]
    fn alive(pid: u32) -> bool {
        let out = std::process::Command::new("ps").args(["-o", "stat=", "-p", &pid.to_string()]).output().unwrap();
        let stat = String::from_utf8_lossy(&out.stdout);
        !stat.trim().is_empty() && !stat.trim().starts_with('Z')
    }

    #[cfg(unix)]
    async fn until(f: impl Fn() -> bool) {
        for _ in 0..100 {
            if f() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("timed out");
    }

    /// 0.23.2: Claude Code gave up on a 600 s `bash` after 300 s, called tools
    /// the app never saw and wrote its answer while parked (the pipe filled
    /// part-way through the result line). The app's late result must not resume
    /// that run, whose buffered calls are stale: it starts afresh, and the old
    /// process is killed.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_run_that_gave_up_on_a_tool_is_not_resumed() {
        let dir = std::env::temp_dir().join(format!("mz-cli-{}", uuid::Uuid::new_v4()));
        let mark = dir.join("mark");
        std::fs::create_dir_all(&dir).unwrap();
        let script = format!(
            r#"echo '{{"type":"tool_progress","heartbeat":true}}'
echo '{{"type":"user","message":{{"content":[{{"type":"tool_result","is_error":true,"tool_use_id":"toolu_1","content":"sent no response or progress for 300s; aborting"}}]}}}}'
echo '{{"type":"stream_event","event":{{"type":"content_block_start","index":0,"content_block":{{"type":"tool_use","id":"toolu_2","name":"mcp__multizone__bash"}}}}}}'
echo '{{"type":"stream_event","event":{{"type":"message_stop"}}}}'
touch '{}'
printf '{{"type":"result","result":"%0200000d"}}\n' 0
sleep 60"#,
            mark.display()
        );
        let (key, next, pid) = parked("cli-test-gave-up", &script).await;
        until(|| mark.exists()).await;
        assert!(resume(&key, Cli::Claude, &next).await.is_none(), "a fresh run, not the stale calls");
        until(|| !alive(pid)).await;

        // A run that is only sending heartbeats is still waiting: it takes the result.
        let (key, next, _) = parked("cli-test-waiting", "echo '{\"type\":\"tool_progress\",\"heartbeat\":true}'; sleep 60").await;
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert!(resume(&key, Cli::Claude, &next).await.is_some());
        // A run waiting on a tool longer than the idle limit is still there for its result.
        let (key, next, pid3) = parked("cli-test-long-tool", "sleep 60").await;
        tokio::time::sleep(IDLE * 2 + std::time::Duration::from_millis(300)).await;
        assert!(alive(pid3) && resume(&key, Cli::Claude, &next).await.is_some(), "kept past the idle limit");
        // A request that answers a parked run's call under another key (a compete
        // run moved on: new tools, new prompt) ends it; one that doesn't, doesn't.
        let (_, mut moved, pid4) = parked("cli-test-moved-on", "sleep 60").await;
        moved.messages[0] = msg("system", "s, and now the compete run is ranked");
        end_answered("cli-test-moved-on", &req_without_result(&moved));
        end_answered("cli-test-other-chat", &moved);
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert!(alive(pid4), "kept while its call is unanswered, and by other chats");
        end_answered("cli-test-moved-on", &moved);
        until(|| !alive(pid4)).await;
        // Stop ends a parked run's process.
        // And what it runs: a CLI from npm is a small program that starts the real one.
        let real = dir.join("real");
        let (_, _, pid2) = parked("cli-test-stop", &format!("sleep 60 & echo $! > '{}'; wait", real.display())).await;
        let started = || std::fs::read_to_string(&real).ok().and_then(|s| s.trim().parse::<u32>().ok());
        until(|| started().is_some()).await;
        drop_runs("cli-test-stop");
        until(|| !alive(pid2) && !alive(started().unwrap())).await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A CLI that logs a lot: once the pipe nobody read was full it stood still, and the turn with it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_cli_that_writes_a_lot_to_stderr_still_answers() {
        let script = r#"echo '{"type":"tool_progress","heartbeat":true}'; sleep 1
head -c 300000 /dev/zero | tr '\0' 'x' >&2; echo ' the reason' >&2
[ -n "$FAIL" ] || echo '{"type":"result","result":"done","usage":{}}'"#;
        for fails in [false, true] {
            let session = format!("cli-test-noisy-{fails}");
            let (_, next, _) = parked(&session, &format!("FAIL={}; {script}", if fails { "1" } else { "" })).await;
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            let response = stream(Cli::Claude, &next, &session, None).await.unwrap();
            let body = tokio::time::timeout(std::time::Duration::from_secs(10), response.text()).await.expect("answered").unwrap();
            assert_eq!(body.contains("the reason"), fails, "how it ended is still told");
            assert!(body.len() < 20_000, "but not all it logged: {}", body.len());
        }
    }

    /// The process remembers the conversation as it was: after an edit the next message must not go to it.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_edited_message_ends_the_process_that_remembers_the_old_words() {
        let (_, _, pid) = parked("cli-test-edited", "sleep 60").await;
        crate::remote::share::chat_rewritten("cli-test-edited");
        until(|| !alive(pid)).await;
    }

    /// A fake Claude Code that writes tool calls as text, forever (0.23.3): the
    /// reply guard cuts the reply off within a few kilobytes, and dropping the
    /// stream ends the CLI's process rather than letting it run for minutes.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_cli_writing_fake_calls_forever_is_cut_off_and_ended() {
        let fake = "<function_calls>\n<invoke name=\"Bash\">\n<parameter name=\"command\">ls</parameter>\n</invoke>\n</function_calls>\n";
        let line = json!({ "type": "stream_event", "event": { "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": fake } } });
        let script = format!("echo '{{\"type\":\"tool_progress\",\"heartbeat\":true}}'; sleep 1; exec yes '{line}'");
        let (_, next, pid) = parked("cli-test-fake-calls", &script).await;
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let response = stream(Cli::Claude, &next, "cli-test-fake-calls", None).await.unwrap();
        let s = crate::llm::client::LlmStream { response, dialect: crate::llm::responses::Dialect::ChatCompletions, quiet: crate::llm::streaming::Quiet::new(None) };
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let agg = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            crate::llm::streaming::consume_stream(s, cancel, crate::llm::thinking::InText::Nothing, true, |_| {}),
        )
        .await
        .expect("cut off, not streamed forever")
        .unwrap();
        assert_eq!(agg.runaway, Some(crate::llm::runaway::Runaway::PseudoCalls { names: vec!["Bash".into()] }));
        assert!(agg.content.len() < 10_000, "{} characters", agg.content.len());
        until(|| !alive(pid)).await;
    }

    /// The bridge end to end: Claude sees an app tool over MCP, calls it, and
    /// the call comes back as an OpenAI tool call. `-- --ignored`, as below.
    #[tokio::test]
    #[ignore]
    async fn live_claude_tool_call() {
        let tool = Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "get_weather".into(),
                description: "Current weather for a city.".into(),
                parameters: json!({"type":"object","properties":{"city":{"type":"string"}},"required":["city"]}),
            },
        };
        let req = ChatRequest {
            model: "haiku".into(),
            messages: vec![msg("system", "Use your tools."), msg("user", "What's the weather in Oslo?")],
            temperature: None, max_tokens: None, top_p: None, tools: Some(vec![tool]), tool_choice: None,
            reasoning_effort: None, chat_template_kwargs: None, thinking_extra: Default::default(),
            thinking_ask: None, stream_options: None, stream: true,
        };
        let session = "live-tool-test";
        let response = stream(Cli::Claude, &req, session, None).await.unwrap();
        let s = crate::llm::client::LlmStream { response, dialect: crate::llm::responses::Dialect::ChatCompletions, quiet: crate::llm::streaming::Quiet::new(None) };
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let agg = crate::llm::streaming::consume_stream(s, cancel, crate::llm::thinking::InText::Nothing, true, |_| {}).await.unwrap();
        assert!(agg.error.is_none(), "{:?}", agg.error);
        assert_eq!(agg.finish_reason.as_deref(), Some("tool_calls"));
        let key = run_key(session, Cli::Claude, &req, None);
        let pid = runs().lock().unwrap().get(&key).and_then(|r| r.child.id()).expect("parked, waiting on the bridge");
        assert_eq!(agg.tool_calls[0].function.name, "get_weather");
        assert!(agg.tool_calls[0].function.arguments.contains("Oslo"), "{}", agg.tool_calls[0].function.arguments);

        // The app ran it; the result goes back and the model answers from it
        // instead of calling again.
        let mut next = req.clone();
        let mut called = msg("assistant", "");
        called.tool_calls = Some(agg.tool_calls.clone());
        let mut result = msg("tool", "Oslo: -3°C, snowing");
        result.tool_call_id = Some(agg.tool_calls[0].id.clone());
        next.messages.extend([called, result]);
        let response = stream(Cli::Claude, &next, session, None).await.unwrap();
        let s = crate::llm::client::LlmStream { response, dialect: crate::llm::responses::Dialect::ChatCompletions, quiet: crate::llm::streaming::Quiet::new(None) };
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let agg = crate::llm::streaming::consume_stream(s, cancel, crate::llm::thinking::InText::Nothing, true, |_| {}).await.unwrap();
        assert!(agg.error.is_none(), "{:?}", agg.error);
        assert!(agg.tool_calls.is_empty(), "called again: {:?}", agg.tool_calls);
        assert!(agg.content.contains("-3") || agg.content.to_lowercase().contains("snow"), "{}", agg.content);
        let u = agg.usage.clone().expect("usage");
        eprintln!("step 2: {} prompt tokens, {} cached", u.prompt_tokens, u.cached_prompt_tokens());
        assert!(u.cached_prompt_tokens() > 0, "the continued request read its prefix from cache");
        let pid2 = runs().lock().unwrap().get(&key).and_then(|r| r.child.id()).expect("idle between turns");
        assert_eq!(pid2, pid, "the same process, not a new one");

        // The next user turn goes to the same process too.
        let mut answered = next.clone();
        answered.messages.push(msg("assistant", &agg.content));
        answered.messages.push(msg("user", "And in Bergen? Use the tool."));
        let response = stream(Cli::Claude, &answered, session, None).await.unwrap();
        let s = crate::llm::client::LlmStream { response, dialect: crate::llm::responses::Dialect::ChatCompletions, quiet: crate::llm::streaming::Quiet::new(None) };
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let agg = crate::llm::streaming::consume_stream(s, cancel, crate::llm::thinking::InText::Nothing, true, |_| {}).await.unwrap();
        assert!(agg.error.is_none(), "{:?}", agg.error);
        assert!(agg.tool_calls[0].function.arguments.contains("Bergen"), "{:?}", agg.tool_calls);
        let u = agg.usage.clone().expect("usage");
        eprintln!("turn 2: {} prompt tokens, {} cached", u.prompt_tokens, u.cached_prompt_tokens());
        let run = runs().lock().unwrap().remove(&key).expect("parked again");
        assert_eq!(run.child.id(), Some(pid));
    }

    /// Against the real CLI, through the real stream consumer. Needs `claude`
    /// installed and signed in: `cargo test --lib live_claude -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn live_claude() {
        let req = ChatRequest {
            model: "haiku".into(),
            messages: vec![msg("system", "Answer with one word."), msg("user", "Capital of France?")],
            temperature: None, max_tokens: None, top_p: None, tools: None, tool_choice: None,
            reasoning_effort: None, chat_template_kwargs: None, thinking_extra: Default::default(),
            thinking_ask: None, stream_options: None, stream: true,
        };
        let response = stream(Cli::Claude, &req, "live-test", None).await.unwrap();
        let s = crate::llm::client::LlmStream { response, dialect: crate::llm::responses::Dialect::ChatCompletions, quiet: crate::llm::streaming::Quiet::new(None) };
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let agg = crate::llm::streaming::consume_stream(s, cancel, crate::llm::thinking::InText::Nothing, true, |_| {}).await.unwrap();
        assert!(agg.error.is_none(), "{:?}", agg.error);
        assert!(agg.content.contains("Paris"), "{}", agg.content);
        assert!(agg.usage.is_some());
        assert!(complete(Cli::Claude, &req, "live-test", None).await.unwrap().choices[0].message.content.is_some());
    }

    #[test]
    fn codex_rollout_limits_map_to_the_five_hour_and_weekly_windows() {
        let rollout = [
            r#"{"type":"session_meta","payload":{"id":"t1"}}"#,
            r#"{"type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"primary":{"used_percent":5.0,"window_minutes":300,"resets_in_seconds":600},"secondary":{"used_percent":20.0,"window_minutes":10080,"resets_in_seconds":86400}}}}"#,
            r#"{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{}},"rate_limits":{"primary":{"used_percent":100.0,"window_minutes":300,"resets_at":1796200000},"secondary":{"used_percent":42.5,"window_minutes":10080,"resets_at":1796500000}}}}"#,
            r#"{"type":"event_msg","payload":{"type":"agent_message","message":"done"}}"#,
            "{not json",
        ]
        .join("\n");
        let info = codex_limits_in(&rollout, 1_796_000_000).unwrap();
        assert_eq!(info["status"], "rejected");
        assert_eq!(info["unifiedWindows"]["five_hour"], json!({"utilization": 1.0, "resetsAt": 1796200000, "status": "rejected"}));
        assert_eq!(info["unifiedWindows"]["seven_day"]["utilization"], 0.425);
        assert_eq!(info["unifiedWindows"]["seven_day"]["resetsAt"], 1796500000);

        // An older Codex: resets counted from now.
        let old = rollout.lines().take(2).collect::<Vec<_>>().join("\n");
        let info = codex_limits_in(&old, 1_796_000_000).unwrap();
        assert_eq!(info["status"], "allowed");
        assert_eq!(info["unifiedWindows"]["five_hour"]["resetsAt"], 1_796_000_600);
        assert_eq!(info["unifiedWindows"]["seven_day"]["utilization"], 0.2);

        // Malformed or limit-free files give nothing.
        assert_eq!(codex_limits_in("{not json\n{\"type\":\"event_msg\",\"payload\":{\"type\":\"token_count\"}}", 0), None);
        assert_eq!(codex_limits_in("", 0), None);
    }
}
