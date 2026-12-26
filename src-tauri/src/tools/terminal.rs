//! `terminal` — long-lived terminals an agent can start, watch, and type into.
//!
//! `bash` and `wsl_exec` both answer the same shape of question: run this,
//! tell me what it printed. Neither can express *starting something and leaving it
//! running* — a dev server, a REPL, a docker log follow, a program that asks a
//! question part-way through. `bash` blocks until the process exits, so a
//! server either times out or hangs the turn; `wsl_exec`'s persistent shell reads
//! until a sentinel marker, so a command that never finishes never returns.
//!
//! A terminal here is a process the app keeps for as long as it is running, with a
//! reader draining its output into a bounded window the whole time. Nothing blocks
//! on the process finishing: [`start`] returns as soon as the terminal exists,
//! [`read`] returns whatever has arrived, and [`write`] types into its stdin.
//! Several terminals run at once and are addressed by id (`t1`, `t2`, …).
//!
//! ## Timing
//!
//! Driving an interactive program is a timing problem: the password prompt has to
//! be on screen before the password is typed. Three controls, on every call that
//! can wait:
//!
//!   * `delay_ms` — wait this long *before* typing. The blunt instrument, and the
//!     one that always works: start a server, then send the sudo password five
//!     seconds later.
//!   * `wait_for` — a regex to wait for in the new output, up to `timeout_ms`.
//!     Better than a delay when the program says something recognisable, because
//!     it returns the moment the prompt appears instead of always paying the
//!     worst case. Reported back as `matched`, so a false is visible rather than
//!     silently proceeding.
//!   * `wait_ms` — after typing, collect output for this long before returning.
//!
//! ## Pipes, not a PTY
//!
//! stdin/stdout/stderr are pipes, as everywhere else in this codebase. That covers
//! servers, build tools, REPLs and anything that reads stdin — but not programs
//! that insist on a real terminal:
//!
//!   * `sudo` reads the password from `/dev/tty` unless given `-S`.
//!   * `ssh` password prompts and full-screen TUIs (`top`, `vim`) do not work.
//!   * Ctrl-C cannot be sent: 0x03 on a pipe is a byte, not a signal. Stop the
//!     process with [`stop`].
//!
//! Children also block-buffer their output when stdout is a pipe, so a chatty
//! program can look silent. `PYTHONUNBUFFERED` is set for the child to cover the
//! most common case; the tool description names the flag for the rest.
//!
//! ## Lifetime and scope
//!
//! Terminals are deliberately not reaped on idle — "still running an hour later"
//! is the entire point — so they live until stopped, until their process exits, or
//! until the app closes (see [`shutdown_all`], wired to the Tauri exit event).
//!
//! Visibility is scoped to the *session*: the root chat plus every sub-agent
//! beneath it, the same scope [`crate::tools::teamwork`] coordinates over. A leader
//! can start a dev server and have five sub-agents query it; an unrelated chat
//! cannot see it at all.

use crate::error::AppResult;
use crate::llm::types::{Tool, ToolFunction};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{ChildStdin, Command};
use tokio::sync::{oneshot, Mutex, Notify};

/// Terminals one session may hold at once. A runaway agent that starts a terminal
/// per step would otherwise leave processes running for the life of the app.
const MAX_TERMINALS_PER_SESSION: usize = 8;

/// Output window per terminal. A server left running for an hour prints more than
/// anyone will read; the oldest output falls off the front, and a read whose
/// cursor fell off is told so rather than quietly skipping ahead.
const BUFFER_CHARS: usize = 200_000;
/// Slack before trimming, so a chatty process doesn't memmove the window on every
/// chunk it prints.
const BUFFER_SLACK: usize = 32_000;

/// Cap on what one call returns, so a terminal that printed a megabyte can't take
/// the context window with it.
const MAX_RETURN_CHARS: usize = 30_000;

/// Finished terminals one session keeps to look back at.
const MAX_FINISHED: usize = 20;
/// How long typing may wait for a program that is not reading.
const TYPE_LIMIT: Duration = Duration::from_secs(5);

const DEFAULT_START_WAIT_MS: u64 = 700;
const DEFAULT_WRITE_WAIT_MS: u64 = 400;
const DEFAULT_TIMEOUT_MS: u64 = 15_000;
/// A wait that names a finishing condition is waiting on *work*, not on a prompt
/// appearing, so it gets a working-length default instead of the fifteen seconds
/// that suits "is it asking for the password yet".
const DEFAULT_UNTIL_TIMEOUT_MS: u64 = 300_000;
/// How long without output counts as quiet, for `until: "idle"`.
const DEFAULT_IDLE_MS: u64 = 2_000;

const MAX_DELAY_MS: u64 = 120_000;
const MAX_WAIT_MS: u64 = 120_000;
const MAX_TIMEOUT_MS: u64 = 600_000;

// ── Tool definitions ─────────────────────────────────────────────────────────

pub fn definitions() -> Vec<Tool> {
    vec![
        start_definition(),
        write_definition(),
        read_definition(),
        list_definition(),
        stop_definition(),
    ]
}

fn tool(name: &str, description: &str, parameters: Value) -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: name.into(),
            description: description.into(),
            parameters,
        },
    }
}

/// Shared by every function that can wait, so the timing vocabulary is identical
/// wherever it appears.
///
/// `until` is the one that stops a read loop. Without it the only questions this
/// tool could answer were "has this text appeared yet" and "what has it printed
/// in the last N milliseconds" — both of which a caller waiting on a build has to
/// ask over and over, paying for the transcript on every turn and still learning
/// late that it finished. `until` names the condition instead, so the call
/// returns once, at the moment it holds.
fn wait_props() -> Value {
    json!({
        "until": {
            "type": "string",
            "enum": ["exit", "idle", "output"],
            "description": "End the call when the process exits, when its output has gone quiet for `idle_ms` (a server that has booted), or at the next output. One call with a generous `timeout_ms`, not a read loop."
        },
        "idle_ms": { "type": "integer", "description": "What counts as quiet for until=idle. Default 2000." },
        "wait_for": {
            "type": "string",
            "description": "Regex to wait for in the new output, e.g. \"[Pp]assword:\". Returns the moment it matches; `matched` says whether it did."
        },
        "timeout_ms": { "type": "integer", "description": "Cap on the wait. Default 15000; 300000 with `until`." },
        "wait_ms": { "type": "integer", "description": "With no wait_for, collect output for this long." }
    })
}

fn start_definition() -> Tool {
    tool(
        "terminal_start",
        "Start a process that keeps running after this call returns — a server, a REPL, a log to follow, anything you must type into later. For a command that finishes on its own use `bash`, or start it here with `until: \"exit\"` if it outlives that timeout. Pipes, not a TTY: pass `sudo -S`, and unbuffer output (`python -u`).",
        {
            let mut props = json!({
                "command": {
                    "type": "string",
                    "description": "Program to run, as you would type it. Omit for a bare shell to type into."
                },
                "name": { "type": "string", "description": "Short label, e.g. \"api-server\"." },
                "shell": {
                    "type": "string",
                    "enum": ["auto", "powershell", "cmd", "bash", "wsl"],
                    "description": "Default auto: PowerShell on Windows, bash elsewhere."
                },
                "cwd": { "type": "string", "description": "Defaults to the chat's project directory." }
            });
            merge(&mut props, wait_props());
            json!({ "type": "object", "properties": props })
        },
    )
}

fn write_definition() -> Tool {
    tool(
        "terminal_write",
        "Type into a running terminal — a command, or an answer to a prompt it is waiting on. Returns only the output that followed. Use `delay_ms` or `wait_for` to let the program reach its prompt first.",
        {
            let mut props = json!({
                "terminal_id": { "type": "string", "description": "From terminal_start or terminal_list." },
                "input": { "type": "string", "description": "Text to type. A newline is appended unless submit is false." },
                "submit": { "type": "boolean", "description": "False sends no trailing newline." },
                "delay_ms": {
                    "type": "integer",
                    "description": "Wait this long BEFORE typing — lets a prompt appear first."
                }
            });
            merge(&mut props, wait_props());
            json!({ "type": "object", "properties": props, "required": ["terminal_id", "input"] })
        },
    )
}

fn read_definition() -> Tool {
    tool(
        "terminal_read",
        "Read what a terminal has printed, and whether it is still running. Pass a previous call's `cursor` for only what is new; otherwise the tail. Never poll: one call with `cursor` and `until: \"exit\"` returns the moment a long job finishes.",
        {
            let mut props = json!({
                "terminal_id": { "type": "string" },
                "cursor": {
                    "type": "integer",
                    "description": "From any terminal call; reads only what arrived since."
                },
                "tail_lines": {
                    "type": "integer",
                    "description": "With no cursor, trailing lines to return. Default 200."
                }
            });
            merge(&mut props, wait_props());
            json!({ "type": "object", "properties": props, "required": ["terminal_id"] })
        },
    )
}

fn list_definition() -> Tool {
    tool(
        "terminal_list",
        "This conversation's terminals — id, label, whether each is running, output waiting. Sub-agents see the leader's.",
        json!({ "type": "object", "properties": {} }),
    )
}

fn stop_definition() -> Tool {
    tool(
        "terminal_stop",
        "Stop a terminal and return its final output. They otherwise run until the app closes, so stop what you finish with.",
        json!({
            "type": "object",
            "properties": {
                "terminal_id": { "type": "string", "description": "Omit with all=true." },
                "all": { "type": "boolean", "description": "Stop all of this conversation's terminals." }
            }
        }),
    )
}

/// Fold `extra`'s keys into `target`, both JSON objects.
fn merge(target: &mut Value, extra: Value) {
    if let (Some(t), Some(e)) = (target.as_object_mut(), extra.as_object()) {
        for (k, v) in e {
            t.insert(k.clone(), v.clone());
        }
    }
}

// ── Output window ────────────────────────────────────────────────────────────

/// A terminal's output as a bounded sliding window, plus enough bookkeeping for a
/// cursor to stay meaningful after the front has been dropped.
struct Buffer {
    text: String,
    len_chars: usize,
    /// Characters that have fallen off the front.
    dropped: u64,
    /// Wall-clock ms of the last append.
    last_at: u64,
}

impl Buffer {
    fn new() -> Self {
        Buffer { text: String::new(), len_chars: 0, dropped: 0, last_at: now_ms() }
    }

    /// Total characters ever printed — the value handed back as `cursor`.
    fn total(&self) -> u64 {
        self.dropped + self.len_chars as u64
    }

    fn push(&mut self, s: &str) {
        self.text.push_str(s);
        self.len_chars += s.chars().count();
        self.last_at = now_ms();
        if self.len_chars > BUFFER_CHARS + BUFFER_SLACK {
            let mut excess = self.len_chars - BUFFER_CHARS;
            let mut byte = self
                .text
                .char_indices()
                .nth(excess)
                .map(|(i, _)| i)
                .unwrap_or(self.text.len());
            // Drop the rest of the line it cut into too, or the window opens on a
            // fragment that reads as a line of its own ("29" before "271430").
            // Only a near one: past that it is one long line, and dropping it whole would lose everything.
            if let Some(nl) = self.text[byte..].find('\n').filter(|nl| *nl < 2_000) {
                excess += self.text[byte..byte + nl + 1].chars().count();
                byte += nl + 1;
            }
            self.text.drain(..byte);
            self.dropped += excess as u64;
            self.len_chars -= excess;
        }
    }

    /// Everything after `cursor`. The flag reports that the cursor pointed at
    /// output already dropped, so the caller knows it has a hole rather than a
    /// complete record.
    fn since(&self, cursor: u64) -> (String, bool) {
        let lost = cursor < self.dropped;
        let skip = cursor.max(self.dropped) - self.dropped;
        let text = self.text.chars().skip(skip as usize).collect();
        (text, lost)
    }

    fn tail(&self, lines: usize) -> String {
        let mut start = self.text.len();
        let mut seen = 0;
        for (i, c) in self.text.char_indices().rev() {
            if c == '\n' {
                seen += 1;
                if seen > lines {
                    start = i + 1;
                    break;
                }
            }
            start = i;
        }
        self.text[start..].to_string()
    }
}

// ── Terminal ─────────────────────────────────────────────────────────────────

/// What a wait is waiting *for* — the `until` argument, once parsed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Goal {
    /// The process finishes. The one that turns a poll into a single call.
    Exit,
    /// Output stops for this long — a server that has finished booting, or a
    /// build that is between phases.
    Idle(Duration),
    /// Anything at all is printed.
    Output,
}

struct Terminal {
    id: String,
    name: String,
    shell: String,
    command: Option<String>,
    cwd: Option<String>,
    /// Root chat of the session that owns this terminal (see module docs).
    session: String,
    created_at: u64,
    /// Started under the shell sandbox (the agent's own terminals in a sandboxed run).
    sandboxed: bool,
    project: Option<String>,
    pid: Option<u32>,
    /// Held separately from the output window so a write to one terminal never
    /// waits on a read of another.
    stdin: Mutex<Option<ChildStdin>>,
    /// Shared with the reader tasks, which fill it for as long as the process
    /// lives — including between tool calls, so nothing printed is missed.
    out: Arc<Mutex<Buffer>>,
    /// Rung on every chunk of output and on exit, so a waiter wakes the moment
    /// there is something to see instead of polling.
    bell: Arc<Notify>,
    /// Written by the supervisor task once the process is reaped.
    exit: Arc<Mutex<Option<i32>>>,
    /// Consumed once, by [`Terminal::kill`].
    kill: Mutex<Option<oneshot::Sender<()>>>,
}

impl Terminal {
    async fn exit_code(&self) -> Option<i32> {
        *self.exit.lock().await
    }

    async fn running(&self) -> bool {
        self.exit.lock().await.is_none()
    }

    /// The output after `from`, the cursor just past it and whether some was lost, read as one: a cursor asked
    /// for afterwards would step over whatever was printed in between, and no later read would show it.
    async fn take(&self, from: u64) -> (String, u64, bool) {
        let buf = self.out.lock().await;
        let (text, lost) = buf.since(from);
        (text, buf.total(), lost)
    }

    /// Type `payload`. Bounded: a program that never reads leaves the pipe full, and the write would never end.
    async fn type_in(&self, payload: &str) -> Result<(), String> {
        let typing = async {
            let mut guard = self.stdin.lock().await;
            let pipe = guard.as_mut().ok_or("this terminal's input has been closed")?;
            pipe.write_all(payload.as_bytes()).await.map_err(|e| format!("write failed: {e}"))?;
            pipe.flush().await.map_err(|e| format!("flush failed: {e}"))
        };
        tokio::time::timeout(TYPE_LIMIT, typing)
            .await
            .unwrap_or_else(|_| Err("the program is not reading what is typed, so only part of it (or none) went in".into()))
    }

    /// [`kill`](Self::kill), and a moment for the process to be gone, so what is said next is true.
    async fn kill_and_wait(&self) {
        self.kill().await;
        let gone = async {
            while self.running().await {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        let _ = tokio::time::timeout(Duration::from_secs(2), gone).await;
    }

    /// Stop the process *and everything it started*.
    ///
    /// A shell's children are not its own to lose: `terminal_start` with a
    /// command runs it under a shell, so the thing the user cares about — the
    /// server — is a grandchild. Killing only the direct child leaves it holding
    /// its port with nothing left to stop it from.
    ///
    /// Order matters, and getting it wrong is silent. Both mechanisms below find
    /// the descendants by walking links that only exist while the parent is
    /// alive, so the tree has to come down *before* the supervisor reaps the
    /// shell. Kill the shell first and the server is simply re-parented, out of
    /// reach, still serving.
    async fn kill(&self) {
        // On Windows one that has ended leaves nothing to find its children by, and its number may be another program's by now.
        let there = cfg!(unix) || self.running().await;
        if let Some(pid) = self.pid.filter(|_| there) {
            let _ = tokio::task::spawn_blocking(move || crate::util::children::kill_tree(pid)).await;
        }
        // Then let the supervisor reap, so `exit` is recorded either way — and so
        // a terminal with no pid still stops.
        if let Some(tx) = self.kill.lock().await.take() {
            let _ = tx.send(());
        }
    }

    /// Wait until `pattern` matches the output after `from`, the timeout expires,
    /// or the process exits. Returns (new output, matched).
    ///
    /// The pattern case of [`wait_until`](Self::wait_until). Only the tests call
    /// it now — every shipping caller wants `wait_until`'s reason string, not
    /// just a bool — so it is compiled for them and not for a release build,
    /// where it would be dead code.
    #[cfg(test)]
    async fn wait_for_pattern(
        &self,
        from: u64,
        pattern: &regex::Regex,
        timeout: Duration,
    ) -> (String, bool) {
        let (text, reason) = self.wait_until(from, Some(pattern), Goal::Exit, timeout).await;
        (text, reason == "match")
    }

    /// Wait for a named finishing condition, and say which one ended the wait.
    ///
    /// This is what makes one call enough. A caller that wants to know when a
    /// build finishes says so once and is told once, at the moment it happens,
    /// instead of reading the buffer on a timer — which pays for the transcript
    /// every turn and still learns late.
    ///
    /// `pattern` is an *additional* early exit rather than the goal, so
    /// `wait_for` and `until` compose: whichever holds first returns.
    ///
    /// `Notify` keeps no permit for a notification nobody was waiting on, so the
    /// waiter is armed with `enable()` *before* the buffer is read. Registering
    /// after the read would drop any output that landed in between, and the wait
    /// would then run to its full timeout with the answer already on screen.
    async fn wait_until(
        &self,
        from: u64,
        pattern: Option<&regex::Regex>,
        goal: Goal,
        timeout: Duration,
    ) -> (String, &'static str) {
        let deadline = tokio::time::Instant::now() + timeout;
        // Quiet is measured from the start of the wait as well as from the last
        // chunk: a process that went silent before the call is idle *now*, and
        // should not have to print something first to be allowed to say so.
        let opened = now_ms();

        loop {
            let waiter = self.bell.notified();
            tokio::pin!(waiter);
            waiter.as_mut().enable();

            let (text, last_at, total) = {
                let buf = self.out.lock().await;
                (buf.since(from).0, buf.last_at, buf.total())
            };
            if let Some(re) = pattern {
                if re.is_match(&text) {
                    return (text, "match");
                }
            }
            // A dead process prints nothing more, so waiting on one is waiting out
            // a timeout that can only fail — and its exit satisfies every goal
            // below, which is the whole point of `until: "exit"`.
            if !self.running().await {
                return (text, "exit");
            }
            if goal == Goal::Output && total > from {
                return (text, "output");
            }

            // How long to sleep before looking again. Only `idle` has a deadline
            // of its own; the rest wake on the bell or on the timeout.
            let wake = match goal {
                Goal::Idle(quiet) => {
                    let quiet_ms = quiet.as_millis() as u64;
                    let silent_for = now_ms().saturating_sub(last_at.max(opened));
                    if silent_for >= quiet_ms {
                        return (text, "idle");
                    }
                    (tokio::time::Instant::now() + Duration::from_millis(quiet_ms - silent_for))
                        .min(deadline)
                }
                _ => deadline,
            };

            if tokio::time::timeout_at(wake, waiter).await.is_err() {
                if tokio::time::Instant::now() >= deadline {
                    let (text, _) = self.out.lock().await.since(from);
                    return (text, "timeout");
                }
                // An idle window elapsed with the bell silent: round again, and
                // the check at the top of the loop is what returns.
            }
        }
    }

    /// Collect output for a fixed span, returning early only if the process exits.
    async fn wait_span(&self, span: Duration) {
        let deadline = tokio::time::Instant::now() + span;
        loop {
            let waiter = self.bell.notified();
            tokio::pin!(waiter);
            waiter.as_mut().enable();

            if !self.running().await {
                break;
            }
            if tokio::time::timeout_at(deadline, waiter).await.is_err() {
                break;
            }
        }
    }
}

// ── Registry ─────────────────────────────────────────────────────────────────

fn registry() -> &'static Mutex<HashMap<String, Arc<Terminal>>> {
    static R: OnceLock<Mutex<HashMap<String, Arc<Terminal>>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(HashMap::new()))
}

fn next_id() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    format!("t{}", N.fetch_add(1, Ordering::Relaxed) + 1)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Every terminal in a session, oldest first. Cloned out so the registry lock is
/// never held across a wait.
async fn session_terminals(session: &str) -> Vec<Arc<Terminal>> {
    let mut v: Vec<Arc<Terminal>> = registry()
        .lock()
        .await
        .values()
        .filter(|t| t.session == session)
        .cloned()
        .collect();
    v.sort_by_key(|t| t.created_at);
    v
}

/// Register a new terminal, and let go of the oldest finished ones once its session has many: each holds its output.
async fn keep(term: &Arc<Terminal>) {
    let mut done = Vec::new();
    for t in session_terminals(&term.session).await {
        if !t.running().await {
            done.push(t.id.clone());
        }
    }
    let mut map = registry().lock().await;
    for id in done.iter().take(done.len().saturating_sub(MAX_FINISHED)) {
        map.remove(id);
    }
    map.insert(term.id.clone(), term.clone());
}

/// Resolve a terminal id within the caller's session. Refuses ids owned by
/// another conversation rather than reaching across, so one chat's dev server is
/// not something an unrelated chat can type into.
async fn lookup(id: &str, session: &str) -> Result<Arc<Terminal>, Value> {
    let found = registry().lock().await.get(id).cloned();
    match found {
        Some(t) if t.session == session => Ok(t),
        Some(_) => Err(json!({
            "error": format!("terminal {id} belongs to another conversation"),
            "error_kind": "not_found",
        })),
        None => {
            let open = session_terminals(session).await;
            Err(json!({
                "error": format!("no terminal {id}"),
                "error_kind": "not_found",
                "open_terminals": open.iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
                "hint": "Call terminal_list, or terminal_start to open one. Terminals do not survive an app restart.",
            }))
        }
    }
}

/// Kill every terminal, for app shutdown. Without this, a server started through
/// the tool outlives the window that started it — on Windows a child is not taken
/// down with its parent.
pub async fn shutdown_all() {
    let all: Vec<Arc<Terminal>> = registry().lock().await.drain().map(|(_, t)| t).collect();
    for t in all {
        t.kill().await;
    }
}

/// Drop the terminals owned by a deleted chat's session.
pub async fn close_session(chat_id: &str) {
    let doomed: Vec<Arc<Terminal>> = {
        let mut map = registry().lock().await;
        let ids: Vec<String> = map
            .values()
            .filter(|t| t.session == chat_id)
            .map(|t| t.id.clone())
            .collect();
        ids.iter().filter_map(|id| map.remove(id)).collect()
    };
    for t in doomed {
        t.kill().await;
    }
}

// ── Spawning ─────────────────────────────────────────────────────────────────

/// How to launch a terminal: the program, its arguments, and the label reported
/// back as `shell`.
struct Launch {
    prog: String,
    args: Vec<String>,
    label: String,
}

/// Candidates in preference order — the first that spawns wins, so a machine with
/// no `pwsh` falls back to Windows PowerShell without the caller knowing.
fn launches(shell: &str, command: Option<&str>) -> Vec<Launch> {
    let l = |prog: &str, args: Vec<&str>, label: &str| Launch {
        prog: prog.into(),
        args: args.into_iter().map(String::from).collect(),
        label: label.into(),
    };
    // With a command, it has to *be* the process on the other end of the pipe, or an answer typed later would go to the
    // shell instead of the program waiting for it. As plain text: one argument reaches PowerShell as it was written, and
    // `-EncodedCommand` is what virus scanners look for. With none, `-Command -` runs what is typed, line by line; it takes
    // its letters from the console once, at the start, so on Windows `cmd` sets that to UTF-8 first (see `shell_args`).
    let ps = |prog: &str| match command {
        Some(c) => l(prog, vec!["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", &format!("$OutputEncoding=[Console]::InputEncoding=[Console]::OutputEncoding=[Text.Encoding]::UTF8; {c}")], "powershell"),
        None if cfg!(windows) => l("cmd", vec!["/C", &format!("{prog} -NoLogo -NoProfile -NonInteractive -Command -")], "powershell"),
        None => l(prog, vec!["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", "-"], "powershell"),
    };
    // Through `cmd`, one that isn't there would start all the same.
    let shells = || ["pwsh", "powershell"].into_iter().filter(|p| crate::util::program::there(p)).map(ps).collect();
    let sh = |prog: &str| match command {
        Some(c) => Launch {
            prog: prog.into(),
            args: vec!["-c".into(), c.into()],
            label: prog.into(),
        },
        None => l(prog, vec![], prog),
    };

    match shell {
        "cmd" => vec![match command {
            Some(c) => Launch { prog: "cmd".into(), args: vec!["/C".into(), c.into()], label: "cmd".into() },
            None => l("cmd", vec!["/K", "chcp", "65001", ">nul"], "cmd"),
        }],
        "bash" => vec![sh("bash"), sh("sh")],
        "wsl" => vec![match command {
            Some(c) => Launch {
                prog: "wsl.exe".into(),
                args: vec!["-e".into(), "bash".into(), "-c".into(), c.into()],
                label: "wsl".into(),
            },
            None => l("wsl.exe", vec!["-e", "bash"], "wsl"),
        }],
        "powershell" => shells(),
        _ => {
            #[cfg(windows)]
            {
                shells()
            }
            #[cfg(not(windows))]
            {
                vec![sh("bash"), sh("sh")]
            }
        }
    }
}

/// Drain one pipe into the shared window until EOF.
///
/// Read as bytes rather than lines: an interactive program's prompt ("Password: ")
/// has no trailing newline, and a line reader would hold it back until the answer
/// it is waiting for had already been sent.
/// Bytes read so far as text, and the incomplete character at the end to carry
/// into the next read. A byte that can never be valid (Latin-1 output, binary)
/// becomes U+FFFD and the rest of the read still comes through.
fn decode(bytes: &[u8]) -> (String, Vec<u8>) {
    let mut text = String::new();
    let mut rest = bytes;
    loop {
        match std::str::from_utf8(rest) {
            Ok(s) => return (text + s, Vec::new()),
            Err(e) => {
                let (good, after) = rest.split_at(e.valid_up_to());
                text.push_str(std::str::from_utf8(good).unwrap_or_default());
                match e.error_len() {
                    Some(n) => {
                        text.push('\u{FFFD}');
                        rest = &after[n..];
                    }
                    None => return (text, after.to_vec()),
                }
            }
        }
    }
}

/// Where an escape code (a colour) at the end of `text` was cut off, to be joined to what follows.
fn cut_escape(text: &str) -> Option<usize> {
    let i = text.rfind('\x1b').filter(|i| text.len() - i < 32)?;
    let code = &text[i + 1..];
    let open = code.is_empty() || code.strip_prefix('[').is_some_and(|c| c.bytes().all(|b| (0x20..0x40).contains(&b)));
    open.then_some(i)
}

fn pump<R>(mut reader: R, out: Arc<Mutex<Buffer>>, bell: Arc<Notify>) -> tokio::task::JoinHandle<()>
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    // Saved secrets never reach the buffer, even split across two reads
    // (docs/designs/secrets.md), whoever opened the terminal and whenever the secret was saved.
    let mut hide = crate::secrets::Stream::new(crate::secrets::current());
    tokio::spawn(async move {
        let mut raw = [0u8; 4096];
        // A multi-byte character split across two reads would decode as garbage,
        // so the incomplete tail is carried into the next chunk.
        let mut carry: Vec<u8> = Vec::new();
        loop {
            match reader.read(&mut raw).await {
                Ok(0) | Err(_) => {
                    let rest = hide.push_current(&String::from_utf8_lossy(&carry)) + &hide.finish();
                    if !rest.is_empty() {
                        out.lock().await.push(&rest);
                        bell.notify_waiters();
                    }
                    break;
                }
                Ok(n) => {
                    carry.extend_from_slice(&raw[..n]);
                    let (mut text, rest) = decode(&carry);
                    carry = match cut_escape(&text) {
                        Some(i) => [text.split_off(i).into_bytes(), rest].concat(),
                        None => rest,
                    };
                    let text = hide.push_current(&text);
                    if text.is_empty() {
                        continue;
                    }
                    out.lock().await.push(&text);
                    bell.notify_waiters();
                }
            }
        }
    })
}

async fn spawn_terminal(
    name: String,
    command: Option<String>,
    shell: &str,
    cwd: Option<String>,
    session: String,
    sandbox: Option<String>,
) -> Result<Arc<Terminal>, Value> {
    if let Some(dir) = cwd.as_deref().filter(|d| !std::path::Path::new(d).is_dir()) {
        // Else the spawn fails as "zsh: No such file or directory", as if the shell were missing.
        return Err(json!({
            "error": format!("the folder {dir} no longer exists"),
            "error_kind": "not_found",
            "hint": "Pass a cwd that exists, or ask the user to choose another folder for this chat.",
        }));
    }
    // The panel and the API show the name and the command: only the process gets a secret's value.
    let secrets = crate::secrets::current();
    let (name, shown) = (secrets.redact(&name), command.as_deref().map(|c| secrets.redact(c)));
    let mut last_err = String::new();
    for mut launch in launches(shell, command.as_deref()) {
        // The shell sandbox (docs/SANDBOX.md): the same profile as `bash`.
        if let Some(profile) = sandbox.as_deref().filter(|_| crate::sandbox::AVAILABLE) {
            (launch.prog, launch.args) = crate::sandbox::wrap(&launch.prog, &launch.args, profile);
        }
        let mut cmd = Command::new(crate::util::program::shell(&launch.prog));
        crate::util::program::shell_args(cmd.as_std_mut(), &launch.prog, &launch.args);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            // Colour codes and progress spinners are noise to a model reading the
            // output, and block buffering makes a live process look dead.
            .env("TERM", "dumb")
            .env("NO_COLOR", "1")
            .env("PYTHONUNBUFFERED", "1");
        if let Some(dir) = &cwd {
            cmd.current_dir(dir);
        }
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        // Its own process group, so stopping the terminal can signal everything
        // it started rather than just the shell. See `children::kill_tree`.
        #[cfg(unix)]
        cmd.process_group(0);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                last_err = format!("{}: {e}", launch.prog);
                continue;
            }
        };

        let pid = child.id();
        crate::util::children::track(pid);
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let out = Arc::new(Mutex::new(Buffer::new()));
        let bell = Arc::new(Notify::new());
        let mut pumps = Vec::new();
        if let Some(o) = stdout {
            pumps.push(pump(o, out.clone(), bell.clone()));
        }
        // stderr is folded into the same window: a program's error output belongs
        // in the transcript next to what it was doing, not in a separate stream.
        if let Some(e) = stderr {
            pumps.push(pump(e, out.clone(), bell.clone()));
        }

        let exit: Arc<Mutex<Option<i32>>> = Arc::new(Mutex::new(None));
        let (kill_tx, kill_rx) = oneshot::channel::<()>();

        // One task owns the child for its whole life: it either waits it out or is
        // told to kill it. Nothing else needs `&mut Child`, so nothing else has to
        // contend for it.
        {
            let exit = exit.clone();
            let bell = bell.clone();
            tokio::spawn(async move {
                let status = tokio::select! {
                    s = child.wait() => s,
                    _ = kill_rx => {
                        let _ = child.start_kill();
                        child.wait().await
                    }
                };
                // Its last words are still in the pipes: read before it counts as ended. Bounded, because
                // something it left running can hold them open.
                let _ = tokio::time::timeout(Duration::from_millis(500), futures_util::future::join_all(pumps)).await;
                *exit.lock().await = Some(status.ok().and_then(|s| s.code()).unwrap_or(-1));
                bell.notify_waiters();
            });
        }

        return Ok(Arc::new(Terminal {
            id: next_id(),
            name,
            shell: launch.label.clone(),
            command: shown,
            cwd: cwd.clone(),
            session,
            created_at: now_ms(),
            sandboxed: sandbox.is_some(),
            project: cwd.clone(),
            pid,
            stdin: Mutex::new(stdin),
            out,
            bell,
            exit,
            kill: Mutex::new(Some(kill_tx)),
        }));
    }

    Err(json!({
        "error": format!("could not start a terminal. Last error: {last_err}"),
        "error_kind": "environment",
    }))
}

// ── Entry points ─────────────────────────────────────────────────────────────

/// A terminal's name when none was given. Hidden before the cut, or the cut would leave half a secret.
fn default_name(command: &str) -> String {
    crate::secrets::current().redact(command).chars().take(40).collect()
}

/// Clamp a millisecond argument, so a model that asks to wait a day doesn't.
fn ms(args: &Value, key: &str, max: u64) -> Option<u64> {
    args.get(key).and_then(|v| v.as_u64()).map(|v| v.min(max))
}

fn s(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(String::from)
}

/// Reduce raw terminal output to the text a reader would see.
///
/// Two things a real terminal does that a pipe does not. ANSI escapes survive
/// `TERM=dumb` in programs that colour unconditionally, and are pure noise in a
/// transcript. A carriage return means "redraw this line", which is how every
/// progress bar and spinner works — kept verbatim, a download would arrive as a
/// hundred copies of itself, so only what follows the last `\r` on a line is
/// kept, leaving the final state the user would have watched settle on.
fn clean_output(s: &str) -> String {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        // CSI (colour, cursor moves) and OSC (window title) — the two families
        // that actually show up on a pipe.
        regex::Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)")
            .expect("static ANSI pattern")
    });
    let stripped = re.replace_all(s, "");
    if !stripped.contains('\r') {
        return stripped.into_owned();
    }

    let mut out = String::with_capacity(stripped.len());
    for (i, line) in stripped.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        // Searching back for the last non-empty segment also handles a CRLF pair,
        // whose trailing `\r` would otherwise read as "erase everything".
        if let Some(seg) = line.rsplit('\r').find(|seg| !seg.is_empty()) {
            out.push_str(seg);
        }
    }
    out
}

/// Trim from the front: the end of a long log is the part that says what happened.
fn clip(text: &str) -> (String, bool) {
    let n = text.chars().count();
    if n <= MAX_RETURN_CHARS {
        return (text.to_string(), false);
    }
    let tail: String = text.chars().skip(n - MAX_RETURN_CHARS).collect();
    (tail, true)
}

/// The status fields every call reports, so the model never has to guess whether
/// the thing it is talking to is still alive.
async fn envelope(t: &Terminal, output: &str, cursor: u64, clipped: bool, lost: bool) -> Value {
    let mut v = json!({
        "terminal_id": t.id,
        "output": output,
        "cursor": cursor,
        "running": t.running().await,
    });
    if let Some(code) = t.exit_code().await {
        v["exit_code"] = json!(code);
    }
    if clipped {
        v["truncated"] = json!("only the last part of the output is shown; read again with a cursor to follow along");
    }
    if lost {
        v["gap"] = json!("output before this point has scrolled out of the buffer");
    }
    crate::sandbox::annotate(&mut v, t.sandboxed, t.project.as_deref());
    v
}

/// What a wait produced: the new output, whether `wait_for` matched, and — when
/// the call named a finishing condition — which one ended it.
struct Waited {
    text: String,
    /// Just past `text`: where the next read goes on.
    cursor: u64,
    lost: bool,
    matched: Option<bool>,
    /// `"exit"`, `"match"`, `"idle"`, `"output"` or `"timeout"`; `None` when the
    /// call only asked to collect output for a fixed span.
    reason: Option<&'static str>,
}

/// Apply whichever wait the call asked for, from cursor `from`.
async fn apply_wait(t: &Terminal, args: &Value, from: u64, default_ms: u64) -> Waited {
    let asked = s(args, "wait_for");
    let re = asked.as_deref().and_then(|p| regex::Regex::new(p).ok());
    // An unparseable pattern is the model's mistake, not a reason to return
    // nothing: it falls through as "no pattern" and is reported via `matched`.
    let bad_pattern = asked.is_some() && re.is_none();

    let goal = match s(args, "until").as_deref() {
        Some("exit") => Some(Goal::Exit),
        Some("idle") => Some(Goal::Idle(Duration::from_millis(
            ms(args, "idle_ms", MAX_WAIT_MS).unwrap_or(DEFAULT_IDLE_MS),
        ))),
        Some("output") => Some(Goal::Output),
        // An unrecognised value is not a licence to block for five minutes.
        _ => None,
    };

    // Nothing to wait *for*: collect output for a span, as before.
    if goal.is_none() && re.is_none() {
        let span = if bad_pattern {
            DEFAULT_TIMEOUT_MS.min(2_000)
        } else {
            ms(args, "wait_ms", MAX_WAIT_MS).unwrap_or(default_ms)
        };
        t.wait_span(Duration::from_millis(span)).await;
        let (text, cursor, lost) = t.take(from).await;
        return Waited { text, cursor, lost, matched: bad_pattern.then_some(false), reason: None };
    }

    // A named condition is worth minutes; a prompt that has not appeared in
    // fifteen seconds usually is not coming.
    let default_timeout = if goal.is_some() { DEFAULT_UNTIL_TIMEOUT_MS } else { DEFAULT_TIMEOUT_MS };
    let timeout =
        Duration::from_millis(ms(args, "timeout_ms", MAX_TIMEOUT_MS).unwrap_or(default_timeout));
    // With only a pattern, exit is still an early out — waiting for text from a
    // process that has stopped printing can only run the clock out.
    let (text, reason) = t
        .wait_until(from, re.as_ref(), goal.unwrap_or(Goal::Exit), timeout)
        .await;

    let matched = if bad_pattern {
        Some(false)
    } else {
        re.as_ref().map(|r| r.is_match(&text))
    };
    let (text, cursor, lost) = t.take(from).await;
    Waited { text, cursor, lost, matched, reason: Some(reason) }
}

/// Report how the wait ended, and — when the clock ran out on something still
/// running — the single call that resumes it.
///
/// The hint is the point. Told only "still running", a caller reads again, and
/// again, paying for the output every turn; told the one call that returns at
/// the moment it finishes, it makes that call instead.
fn note_wait(v: &mut Value, w: &Waited) {
    if let Some(m) = w.matched {
        v["matched"] = json!(m);
    }
    let Some(reason) = w.reason else { return };
    v["waited_until"] = json!(reason);
    if reason == "timeout" && v["running"] == json!(true) {
        v["hint"] = json!(format!(
            "still running. Do not read again in a loop: make one call to terminal_read with cursor={} and until=\"exit\" (and a timeout_ms you are willing to wait), which returns at the moment it finishes.",
            v["cursor"]
        ));
    }
}

pub async fn start(
    args: &Value,
    db: &SqlitePool,
    chat_id: &str,
    project_dir: Option<&str>,
    zone_config: &Value,
) -> AppResult<String> {
    let session = crate::tools::teamwork::session_root(db, chat_id).await?;

    let open = session_terminals(&session).await;
    let live = {
        let mut n = 0;
        for t in &open {
            if t.running().await {
                n += 1;
            }
        }
        n
    };
    if live >= MAX_TERMINALS_PER_SESSION {
        return Ok(json!({
            "error": format!("this conversation already has {live} terminals open (the limit)"),
            "error_kind": "limit",
            "hint": "Stop one with terminal_stop, or reuse an existing terminal from terminal_list.",
        })
        .to_string());
    }

    let command = s(args, "command");
    let shell = s(args, "shell").unwrap_or_else(|| "auto".into());
    let cwd = s(args, "cwd").or_else(|| project_dir.map(String::from));
    let name = s(args, "name")
        .or_else(|| command.as_deref().map(default_name))
        .unwrap_or_else(|| "shell".into());

    let sandbox = match (crate::sandbox::active(zone_config) && crate::sandbox::AVAILABLE)
        .then(|| crate::sandbox::profile_for(project_dir.map(str::trim).filter(|d| !d.is_empty()), zone_config))
        .transpose()
    {
        Ok(p) => p,
        Err(refusal) => return Ok(refusal),
    };
    let term = match spawn_terminal(name, command, &shell, cwd, session, sandbox).await {
        Ok(t) => t,
        Err(e) => return Ok(e.to_string()),
    };
    keep(&term).await;

    if let Some(delay) = ms(args, "delay_ms", MAX_DELAY_MS) {
        tokio::time::sleep(Duration::from_millis(delay)).await;
    }
    let waited = apply_wait(&term, args, 0, DEFAULT_START_WAIT_MS).await;
    let (output, clipped) = clip(&clean_output(&waited.text));

    let mut v = envelope(&term, &output, waited.cursor, clipped, waited.lost).await;
    v["name"] = json!(term.name);
    v["shell"] = json!(term.shell);
    if let Some(dir) = &term.cwd {
        v["cwd"] = json!(dir);
    }
    note_wait(&mut v, &waited);
    Ok(v.to_string())
}

pub async fn write(args: &Value, db: &SqlitePool, chat_id: &str, zone_config: &Value) -> AppResult<String> {
    let session = crate::tools::teamwork::session_root(db, chat_id).await?;
    let Some(id) = s(args, "terminal_id") else {
        return Ok(json!({ "error": "terminal_id is required", "error_kind": "invalid_args" }).to_string());
    };
    let term = match lookup(&id, &session).await {
        Ok(t) => t,
        Err(e) => return Ok(e.to_string()),
    };
    if crate::sandbox::active(zone_config) && crate::sandbox::AVAILABLE && !term.sandboxed {
        return Ok(json!({ "error": "this terminal runs outside the shell sandbox, and this run's commands are sandboxed: start your own with terminal_start. Nothing was typed.", "error_kind": "denied" }).to_string());
    }
    let input = args.get("input").and_then(|v| v.as_str()).unwrap_or("");

    // The delay is the whole point of the parameter: it lets the program reach the
    // prompt before the answer arrives. Taken before the cursor is read, so the
    // returned output is what followed the input rather than what preceded it.
    if let Some(delay) = ms(args, "delay_ms", MAX_DELAY_MS) {
        tokio::time::sleep(Duration::from_millis(delay)).await;
    }

    if !term.running().await {
        let (text, cursor, _) = term.take(0).await;
        let (output, clipped) = clip(&clean_output(&text));
        let mut v = envelope(&term, &output, cursor, clipped, false).await;
        v["error"] = json!("the process has exited; nothing is reading its input");
        v["error_kind"] = json!("not_running");
        return Ok(v.to_string());
    }

    let from = term.out.lock().await.total();
    let submit = args.get("submit").and_then(|v| v.as_bool()).unwrap_or(true);
    let payload = if submit { format!("{input}\n") } else { input.to_string() };

    if let Err(e) = term.type_in(&payload).await {
        return Ok(json!({ "error": e, "error_kind": "io" }).to_string());
    }

    let waited = apply_wait(&term, args, from, DEFAULT_WRITE_WAIT_MS).await;
    let (output, clipped) = clip(&clean_output(&waited.text));
    let mut v = envelope(&term, &output, waited.cursor, clipped, waited.lost).await;
    note_wait(&mut v, &waited);
    Ok(v.to_string())
}

pub async fn read(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let session = crate::tools::teamwork::session_root(db, chat_id).await?;
    let Some(id) = s(args, "terminal_id") else {
        return Ok(json!({ "error": "terminal_id is required", "error_kind": "invalid_args" }).to_string());
    };
    let term = match lookup(&id, &session).await {
        Ok(t) => t,
        Err(e) => return Ok(e.to_string()),
    };

    let cursor = args.get("cursor").and_then(|v| v.as_u64());
    let mut waited: Option<Waited> = None;
    let (text, cursor, lost) = match cursor {
        Some(from) => {
            let mut w = apply_wait(&term, args, from, 0).await;
            let read = (std::mem::take(&mut w.text), w.cursor, w.lost);
            waited = Some(w);
            read
        }
        None => {
            // No cursor: wait first if asked, then hand back the tail, so a
            // `wait_for` or an `until` on a fresh read still behaves.
            if args.get("wait_for").is_some()
                || args.get("wait_ms").is_some()
                || args.get("until").is_some()
            {
                let from = term.out.lock().await.total();
                waited = Some(apply_wait(&term, args, from, 0).await);
            }
            let lines = args
                .get("tail_lines")
                .and_then(|v| v.as_u64())
                .unwrap_or(200)
                .clamp(1, 5_000) as usize;
            let buf = term.out.lock().await;
            (buf.tail(lines), buf.total(), false)
        }
    };

    let (output, clipped) = clip(&clean_output(&text));
    let mut v = envelope(&term, &output, cursor, clipped, lost).await;
    if let Some(w) = &waited {
        note_wait(&mut v, w);
    }
    Ok(v.to_string())
}

pub async fn list(db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let session = crate::tools::teamwork::session_root(db, chat_id).await?;
    let terms = session_terminals(&session).await;
    let mut rows = Vec::new();
    for t in &terms {
        let (cursor, idle_ms) = {
            let buf = t.out.lock().await;
            (buf.total(), now_ms().saturating_sub(buf.last_at))
        };
        let code = t.exit_code().await;
        let mut row = json!({
            "terminal_id": t.id,
            "name": t.name,
            "shell": t.shell,
            "running": code.is_none(),
            "cursor": cursor,
            "idle_ms": idle_ms,
        });
        if let Some(c) = &t.command {
            row["command"] = json!(c);
        }
        if let Some(dir) = &t.cwd {
            row["cwd"] = json!(dir);
        }
        if let Some(code) = code {
            row["exit_code"] = json!(code);
        }
        rows.push(row);
    }
    Ok(json!({ "terminals": rows, "count": rows.len() }).to_string())
}

pub async fn stop(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let session = crate::tools::teamwork::session_root(db, chat_id).await?;

    if args.get("all").and_then(|v| v.as_bool()).unwrap_or(false) {
        let terms = session_terminals(&session).await;
        let mut map = registry().lock().await;
        for t in &terms {
            map.remove(&t.id);
        }
        drop(map);
        for t in &terms {
            t.kill().await;
        }
        return Ok(json!({ "stopped": terms.iter().map(|t| t.id.clone()).collect::<Vec<_>>() }).to_string());
    }

    let Some(id) = s(args, "terminal_id") else {
        return Ok(json!({
            "error": "terminal_id is required (or pass all=true)",
            "error_kind": "invalid_args",
        })
        .to_string());
    };
    let term = match lookup(&id, &session).await {
        Ok(t) => t,
        Err(e) => return Ok(e.to_string()),
    };
    registry().lock().await.remove(&id);
    term.kill_and_wait().await;

    let (tail, cursor) = {
        let buf = term.out.lock().await;
        (buf.tail(60), buf.total())
    };
    let (output, clipped) = clip(&clean_output(&tail));
    let mut v = envelope(&term, &output, cursor, clipped, false).await;
    v["stopped"] = json!(true);
    Ok(v.to_string())
}

// ── The user's view ──────────────────────────────────────────────────────────
//
// Everything above is the model's interface: JSON strings shaped for a tool
// result. The app's terminal panel wants the same terminals as typed values,
// without the clip-to-30k and wait vocabulary a transcript needs — and it wants
// to *follow* output rather than ask for it, which [`ui_read`] does by holding
// the call until something arrives. Scoping is identical: a chat sees its
// session's terminals, so the panel shows exactly what the agent in that chat
// can see, and a terminal the user opens here is one the agent can list.

/// One terminal as the panel lists it.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalInfo {
    pub id: String,
    pub name: String,
    pub shell: String,
    pub command: Option<String>,
    pub cwd: Option<String>,
    pub running: bool,
    pub exit_code: Option<i32>,
    pub cursor: u64,
    pub idle_ms: u64,
    pub created_at: u64,
}

/// What a follow-read hands back.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalRead {
    /// New output since the cursor asked for (ANSI stripped; `\r` left in so
    /// the viewer can resolve redraws over the whole transcript, not per chunk).
    pub output: String,
    pub cursor: u64,
    pub running: bool,
    pub exit_code: Option<i32>,
    /// The cursor pointed at output that has since scrolled out of the window.
    pub gap: bool,
}

async fn info(t: &Terminal) -> TerminalInfo {
    let (cursor, idle_ms) = {
        let buf = t.out.lock().await;
        (buf.total(), now_ms().saturating_sub(buf.last_at))
    };
    let exit_code = t.exit_code().await;
    TerminalInfo {
        id: t.id.clone(),
        name: t.name.clone(),
        shell: t.shell.clone(),
        command: t.command.clone(),
        cwd: t.cwd.clone(),
        running: exit_code.is_none(),
        exit_code,
        cursor,
        idle_ms,
        created_at: t.created_at,
    }
}

/// Strip escapes but keep carriage returns: the panel resolves those itself.
fn strip_ansi(s: &str) -> String {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)")
            .expect("static ANSI pattern")
    });
    re.replace_all(s, "").into_owned()
}

fn ui_err(v: Value) -> crate::error::AppError {
    let msg = v
        .get("error")
        .and_then(|e| e.as_str())
        .unwrap_or("terminal error")
        .to_string();
    // A terminal that isn't there (or is another chat's) is a 404, not a 500.
    if v.get("error_kind").and_then(|k| k.as_str()) == Some("not_found") {
        return crate::error::AppError::NotFound(msg);
    }
    crate::error::AppError::Other(msg)
}

/// When each terminal of every chat was started.
pub async fn all_since() -> Vec<u64> {
    registry().lock().await.values().map(|t| t.created_at).collect()
}

pub async fn ui_list(db: &SqlitePool, chat_id: &str) -> AppResult<Vec<TerminalInfo>> {
    let session = crate::tools::teamwork::session_root(db, chat_id).await?;
    let mut rows = Vec::new();
    for t in session_terminals(&session).await {
        rows.push(info(&t).await);
    }
    Ok(rows)
}

/// Read a terminal for display. With no cursor, the whole retained window is
/// returned at once. With one, the call waits — up to `timeout_ms` — for output
/// past it, so a viewer that calls again with each returned cursor follows the
/// process live without polling on a timer. It returns early when the process
/// exits, so the viewer learns of that promptly too.
pub async fn ui_read(
    db: &SqlitePool,
    chat_id: &str,
    terminal_id: &str,
    cursor: Option<u64>,
    timeout_ms: Option<u64>,
) -> AppResult<TerminalRead> {
    let session = crate::tools::teamwork::session_root(db, chat_id).await?;
    let term = lookup(terminal_id, &session).await.map_err(ui_err)?;

    if let Some(from) = cursor {
        let timeout = Duration::from_millis(timeout_ms.unwrap_or(20_000).min(MAX_TIMEOUT_MS));
        term.wait_until(from, None, Goal::Output, timeout).await;
    }
    // Before the text: said to have ended, a viewer reads no more, so what it is handed then has to be all of it.
    let exit_code = term.exit_code().await;
    let (raw, cursor, gap) = term.take(cursor.unwrap_or(0)).await;
    Ok(TerminalRead {
        output: strip_ansi(&raw),
        cursor,
        running: exit_code.is_none(),
        exit_code,
        gap,
    })
}

/// Type into a terminal from the panel. Nothing is waited for: the follow-read
/// the panel already has open will show whatever the program says back.
pub async fn ui_write(
    db: &SqlitePool,
    chat_id: &str,
    terminal_id: &str,
    input: &str,
    submit: bool,
) -> AppResult<()> {
    let session = crate::tools::teamwork::session_root(db, chat_id).await?;
    let term = lookup(terminal_id, &session).await.map_err(ui_err)?;
    if !term.running().await {
        return Err(crate::error::AppError::Other(
            "the process has exited; nothing is reading its input".into(),
        ));
    }
    let payload = if submit { format!("{input}\n") } else { input.to_string() };
    term.type_in(&payload).await.map_err(crate::error::AppError::Other)
}

pub async fn ui_stop(db: &SqlitePool, chat_id: &str, terminal_id: &str) -> AppResult<()> {
    let session = crate::tools::teamwork::session_root(db, chat_id).await?;
    let term = lookup(terminal_id, &session).await.map_err(ui_err)?;
    registry().lock().await.remove(terminal_id);
    term.kill().await;
    Ok(())
}

/// Open a terminal from the panel, in the chat's session, so the agent can see
/// and use it too. Same limit as the tool: a person can also leave eight
/// servers running by accident.
pub async fn ui_start(
    db: &SqlitePool,
    chat_id: &str,
    command: Option<String>,
    shell: Option<String>,
    cwd: Option<String>,
    name: Option<String>,
) -> AppResult<TerminalInfo> {
    let session = crate::tools::teamwork::session_root(db, chat_id).await?;
    let mut live = 0;
    for t in session_terminals(&session).await {
        if t.running().await {
            live += 1;
        }
    }
    if live >= MAX_TERMINALS_PER_SESSION {
        return Err(crate::error::AppError::Other(format!(
            "this conversation already has {live} terminals open (the limit); stop one first"
        )));
    }
    crate::secrets::loaded(db).await; // the reader task holds no database
    let command = command.map(|c| c.trim().to_string()).filter(|c| !c.is_empty());
    let shell = shell.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "auto".into());
    // In the chat's folder unless told otherwise, as the agent's terminal_start
    // is; without this it opened wherever the app happened to be started.
    let cwd = match cwd.filter(|c| !c.trim().is_empty()) {
        Some(c) => Some(c),
        None => crate::commands::messages::resolve_working_dir(db, chat_id).await?,
    };
    let name = name
        .filter(|n| !n.trim().is_empty())
        .or_else(|| command.as_deref().map(default_name))
        .unwrap_or_else(|| "shell".into());
    let term = spawn_terminal(name, command, &shell, cwd, session, None)
        .await
        .map_err(ui_err)?;
    keep(&term).await;
    Ok(info(&term).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With `MZ_PWSH=<path of pwsh>` PowerShell itself runs it: the command as it was written, and what is typed reaches the program.
    #[test]
    fn powershell_gets_its_command_as_plain_text_and_the_typing_stays_the_programs() {
        use std::io::Write;
        let command = "\"a 'b' $(1+1) é\"\nif ($true) {\n\n  $x = [Console]::In.ReadLine(); \"$($x.Length) $x\"\n} # end";
        let l = &launches("powershell", Some(command))[0];
        assert!(l.args[3] == "-Command" && l.args[4].ends_with(command) && l.args.len() == 5);
        let Ok(shell) = std::env::var("MZ_PWSH") else { return };
        let mut c = std::process::Command::new(shell);
        // The old letters, as a Windows console has them.
        crate::util::program::no_window(&mut c).args(&l.args).env("LC_ALL", "en_US.ISO8859-1").stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = c.spawn().unwrap();
        child.stdin.take().unwrap().write_all("é→\n".as_bytes()).unwrap();
        assert_eq!(String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap().replace('\r', ""), "a 'b' 2 é\n2 é→\n");
    }

    /// Security review 8 and 9: the panel's own terminal, and one open since before the secret was saved.
    #[tokio::test]
    async fn a_terminal_never_shows_a_secret_in_its_name_command_or_output() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('csec', 't', 0, 0)").execute(&db).await.unwrap();
        let value = "tok-term-5521-secret";
        crate::secrets::set_current(&[]);
        let old = ui_start(&db, "csec", Some("read x; echo got $x".into()), Some("bash".into()), None, None).await.unwrap();
        crate::secrets::set_current(&[("TERM_TOK", value)]);
        ui_write(&db, "csec", &old.id, value, true).await.unwrap();
        let r = ui_read(&db, "csec", &old.id, Some(0), Some(10_000)).await.unwrap();
        assert_eq!(r.output.trim(), "got <secret:TERM_TOK>");
        // Changed while a terminal holds the old value, which it prints only now.
        let held = ui_start(&db, "csec", Some(format!("x={value}; read y; echo got $x $y")), Some("bash".into()), None, None).await.unwrap();
        crate::secrets::set_current(&[("TERM_TOK", "tok-term-the-next-one")]);
        ui_write(&db, "csec", &held.id, "tok-term-the-next-one", true).await.unwrap();
        let r = ui_read(&db, "csec", &held.id, Some(0), Some(10_000)).await.unwrap();
        assert_eq!(r.output.trim(), "got <secret:TERM_TOK> <secret:TERM_TOK>");
        let cmd = format!("echo this-is-padding-padding-pad {value}");
        let out = start(&json!({ "command": cmd, "shell": "bash", "until": "exit" }), &db, "csec", None, &json!({})).await.unwrap();
        ui_start(&db, "csec", Some("true".into()), Some("bash".into()), None, Some(format!("deploy {value}"))).await.unwrap();
        let listed = serde_json::to_string(&ui_list(&db, "csec").await.unwrap()).unwrap();
        for text in [&out, &listed] {
            assert!(!text.contains("tok-term") && text.contains("<secret:TERM_TOK>"), "{text}");
        }
        close_session("csec").await;
        crate::secrets::set_current(&[]);
    }

    /// A terminal opened from the panel or the API starts in the chat's folder,
    /// as one the agent opens does (bug sweep 26).
    #[tokio::test]
    async fn a_panel_terminal_starts_in_the_chats_folder() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        let dir = std::env::temp_dir().join(format!("mz-term-cwd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = crate::grants::strip_verbatim(&dir.canonicalize().unwrap());
        sqlx::query("INSERT INTO projects (id, name, directory, created_at, updated_at) VALUES ('p', 'P', ?1, 0, 0)")
            .bind(dir.to_string_lossy().to_string())
            .execute(&db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO chats (id, title, project_id, created_at, updated_at) VALUES ('c', 't', 'p', 0, 0)")
            .execute(&db)
            .await
            .unwrap();
        // PowerShell's `pwd` alone prints a table.
        let t = ui_start(&db, "c", Some(if cfg!(windows) { "(pwd).Path" } else { "pwd" }.into()), None, None, None).await.unwrap();
        let r = ui_read(&db, "c", &t.id, Some(0), Some(10_000)).await.unwrap();
        let _ = ui_stop(&db, "c", &t.id).await;
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(r.output.trim(), dir.to_string_lossy());
    }

    #[test]
    fn a_missing_terminal_is_a_404_for_the_window_and_api() {
        let gone = json!({ "error": "no terminal t1", "error_kind": "not_found" });
        assert!(matches!(ui_err(gone), crate::error::AppError::NotFound(_)));
        assert!(matches!(ui_err(json!({ "error": "boom" })), crate::error::AppError::Other(_)));
    }

    #[tokio::test]
    async fn a_deleted_folder_is_named_not_blamed_on_the_shell() {
        let gone = std::env::temp_dir().join("mz-no-such-folder-7f3a").to_string_lossy().into_owned();
        let Err(e) = spawn_terminal("t".into(), None, "auto", Some(gone), "s".into(), None).await else {
            panic!("spawned in a folder that isn't there");
        };
        assert!(e["error"].as_str().unwrap().contains("no longer exists"), "{e}");
        assert!(matches!(ui_err(e), crate::error::AppError::NotFound(_)));
    }

    #[test]
    fn buffer_window_slides_and_reports_the_gap() {
        let mut b = Buffer::new();
        // Fill past the window plus its slack, so a trim actually happens.
        let chunk = "x".repeat(10_000);
        for _ in 0..30 {
            b.push(&chunk);
        }
        assert_eq!(b.total(), 300_000, "cursor counts everything ever printed");
        assert!(b.dropped > 0, "the front should have been trimmed");
        assert!(b.len_chars <= BUFFER_CHARS + BUFFER_SLACK);

        // A cursor into dropped output is a gap, not a silent skip.
        let (_, lost) = b.since(0);
        assert!(lost);
        let (text, lost) = b.since(b.total());
        assert!(!lost);
        assert_eq!(text, "", "reading from the head returns nothing new");
    }

    #[test]
    fn the_window_opens_on_a_whole_line() {
        let mut b = Buffer::new();
        for i in 0..40_000 {
            b.push(&format!("{i:06}\n"));
        }
        assert!(b.dropped > 0);
        let (text, _) = b.since(0);
        assert_eq!(text.lines().next().unwrap().len(), 6, "first line is whole: {:?}", &text[..20]);
        assert_eq!(b.total(), 40_000 * 7, "the cursor still counts every character");
    }

    #[test]
    fn tail_returns_the_last_lines() {
        let mut b = Buffer::new();
        b.push("one\ntwo\nthree\nfour\n");
        assert_eq!(b.tail(2), "three\nfour\n");
        assert_eq!(b.tail(99), "one\ntwo\nthree\nfour\n");
    }

    #[test]
    fn output_is_cleaned_the_way_a_terminal_would_show_it() {
        assert_eq!(clean_output("\x1b[32mok\x1b[0m"), "ok");
        assert_eq!(clean_output("\x1b]0;a title\x07done"), "done");
        // A progress bar redraws one line over and over; only where it landed is
        // worth carrying into a transcript.
        assert_eq!(clean_output("10%\r50%\r100%"), "100%");
        // ...but a CRLF pair is a line ending, not a redraw of nothing.
        assert_eq!(clean_output("one\r\ntwo"), "one\ntwo");
        assert_eq!(clean_output("plain\ntext"), "plain\ntext");
        // Redraws on separate lines each resolve on their own.
        assert_eq!(clean_output("a\rb\nc\rd"), "b\nd");
    }

    async fn type_into(t: &Terminal, s: &str) {
        let mut g = t.stdin.lock().await;
        let p = g.as_mut().expect("stdin");
        p.write_all(s.as_bytes()).await.unwrap();
        p.flush().await.unwrap();
    }

    fn re(p: &str) -> regex::Regex {
        regex::Regex::new(p).unwrap()
    }

    /// Exercises real processes, so it is opt-in:
    /// `cargo test --lib terminal -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "spawns real shell processes"]
    async fn terminal_lifecycle() {
        let session = "session-a".to_string();
        let term = spawn_terminal("test".into(), None, "auto", None, session.clone(), None)
            .await
            .expect("spawn");
        registry().lock().await.insert(term.id.clone(), term.clone());

        // The point of the whole module: output arrives, and the process is still
        // there afterwards to be asked for more.
        let from = term.out.lock().await.total();
        type_into(&term, "echo hello-terminal\n").await;
        let (text, matched) = term
            .wait_for_pattern(from, &re("hello-terminal"), Duration::from_secs(20))
            .await;
        assert!(matched, "expected the echo back, got {text:?}");
        assert!(term.running().await, "the shell must outlive the command");

        // A cursor advances, so a follow-up read sees only what is new.
        let after_first = term.out.lock().await.total();
        assert!(after_first > from);
        type_into(&term, "echo second-line\n").await;
        let (only_new, matched) = term
            .wait_for_pattern(after_first, &re("second-line"), Duration::from_secs(20))
            .await;
        assert!(matched);
        assert!(
            !only_new.contains("hello-terminal"),
            "a cursor read must not repeat what was already reported: {only_new:?}"
        );

        // Output printed with no trailing newline still reaches the buffer — this
        // is what makes an interactive prompt ("Password: ") visible in time to
        // answer it, and what a line-buffered reader would swallow.
        let before_prompt = term.out.lock().await.total();
        type_into(&term, "Write-Host -NoNewline 'Password: '\n").await;
        let (prompt, matched) = term
            .wait_for_pattern(before_prompt, &re("Password: $"), Duration::from_secs(20))
            .await;
        assert!(matched, "unterminated prompt never surfaced: {prompt:?}");

        // Another session cannot reach it.
        assert!(lookup(&term.id, "session-b").await.is_err());
        assert!(lookup(&term.id, &session).await.is_ok());

        term.kill().await;
        registry().lock().await.remove(&term.id);
    }

    /// The scenario the module exists for: start something that asks a question,
    /// let it get to the prompt, then answer it. What makes this worth a test is
    /// that the answer has to reach *the program*, not the shell that launched it
    /// — the bug that hid behind `-Command -` ignoring its command entirely.
    #[tokio::test]
    #[ignore = "spawns real shell processes"]
    async fn a_command_receives_input_typed_after_it_started() {
        let script = "Write-Host -NoNewline 'Secret: '; \
                      $answer = [Console]::In.ReadLine(); \
                      Write-Host \"accepted:$answer\"";
        let term = spawn_terminal(
            "prompter".into(),
            Some(script.into()),
            "auto",
            None,
            "session-y".into(),
            None,
        )
        .await
        .expect("spawn");

        // Wait for the prompt rather than guessing at a delay — then answer it.
        let (_, prompted) = term
            .wait_for_pattern(0, &re("Secret: "), Duration::from_secs(20))
            .await;
        assert!(prompted, "the program never reached its prompt");

        let from = term.out.lock().await.total();
        type_into(&term, "hunter2\n").await;
        let (out, matched) = term
            .wait_for_pattern(from, &re("accepted:hunter2"), Duration::from_secs(20))
            .await;
        assert!(matched, "input did not reach the running program: {out:?}");

        term.kill().await;
    }

    /// Stopping a terminal must stop what it *started*, not just the shell.
    ///
    /// The bug this pins down shipped and was caught by hand: a server started
    /// through the tool kept serving after `terminal_stop` reported
    /// `stopped: true, running: false`. The shell was killed first, which
    /// re-parented the server out of reach before the tree-kill ran, so the call
    /// truthfully reported the shell dead while the thing holding the port lived
    /// on. Black-box on purpose — the grandchild writes a second marker only if
    /// it survives, so the test cannot pass by inspecting the mechanism that was
    /// wrong in the first place.
    #[tokio::test]
    #[ignore = "spawns real shell processes"]
    async fn stopping_a_terminal_kills_what_it_started() {
        let dir = std::env::temp_dir().join(format!("mz-term-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let started = dir.join("started.txt");
        let survived = dir.join("survived.txt");
        let _ = std::fs::remove_file(&started);
        let _ = std::fs::remove_file(&survived);

        // A grandchild: our shell launches *another* shell, which is what a
        // `python -m http.server` or an `npm run dev` really looks like here.
        #[cfg(windows)]
        let script = format!(
            "powershell -NoProfile -Command \"'x' > '{}'; Start-Sleep -Seconds 6; 'x' > '{}'\"",
            started.display(),
            survived.display(),
        );
        #[cfg(not(windows))]
        let script = format!(
            "sh -c \"echo x > '{}'; sleep 6; echo x > '{}'\"",
            started.display(),
            survived.display(),
        );

        let term = spawn_terminal("tree".into(), Some(script), "auto", None, "session-z".into(), None)
            .await
            .expect("spawn");

        // Wait for the grandchild to actually be running before killing it.
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !started.exists() && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(started.exists(), "grandchild never started");

        term.kill().await;

        // Past when it would have written the second marker had it survived.
        tokio::time::sleep(Duration::from_secs(8)).await;
        assert!(
            !survived.exists(),
            "the process the terminal started outlived terminal_stop",
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One call, one answer — the reason this module grew an `until`.
    ///
    /// A caller waiting on a slow command used to have only `wait_for`, so it
    /// asked "has the text appeared yet" on a fifteen-second timer and paid for
    /// the transcript on every round. `until: "exit"` states the condition once:
    /// the call sits there for as long as the work takes and returns *at* the
    /// exit, which is what this pins down — the wait must outlast a run longer
    /// than the old default and still come back promptly when it ends.
    #[tokio::test]
    #[ignore = "spawns real shell processes"]
    async fn one_wait_spans_a_whole_run_and_returns_when_it_exits() {
        #[cfg(windows)]
        let script = "Start-Sleep -Seconds 3; Write-Host done; exit 7";
        #[cfg(not(windows))]
        let script = "sleep 3; echo done; exit 7";

        let term = spawn_terminal("slow".into(), Some(script.into()), "auto", None, "session-w".into(), None)
            .await
            .expect("spawn");

        let started = std::time::Instant::now();
        let (text, reason) = term
            .wait_until(0, None, Goal::Exit, Duration::from_secs(60))
            .await;
        let elapsed = started.elapsed();

        assert_eq!(reason, "exit", "the wait must end because it finished: {text:?}");
        assert!(text.contains("done"), "output printed before the exit is missing: {text:?}");
        assert_eq!(term.exit_code().await, Some(7));
        // Long enough that a fifteen-second wait_for would have returned empty
        // first, short enough that the call did not sit out its own timeout.
        assert!(elapsed >= Duration::from_secs(2), "returned before the work did: {elapsed:?}");
        assert!(elapsed < Duration::from_secs(30), "kept waiting after the exit: {elapsed:?}");

        term.kill().await;
    }

    /// `idle` is the answer for something that never exits. A server prints its
    /// banner and goes quiet, and "quiet" is the only signal that it is up —
    /// there is no exit to wait for and the banner text is not known in advance.
    #[tokio::test]
    #[ignore = "spawns real shell processes"]
    async fn idle_returns_once_the_output_settles() {
        #[cfg(windows)]
        let script = "Write-Host booting; Start-Sleep -Seconds 1; Write-Host ready; Start-Sleep -Seconds 30";
        #[cfg(not(windows))]
        let script = "echo booting; sleep 1; echo ready; sleep 30";

        let term = spawn_terminal("server".into(), Some(script.into()), "auto", None, "session-v".into(), None)
            .await
            .expect("spawn");

        let started = std::time::Instant::now();
        let (text, reason) = term
            .wait_until(0, None, Goal::Idle(Duration::from_millis(1_500)), Duration::from_secs(25))
            .await;

        assert_eq!(reason, "idle", "expected the settle, got {reason} with {text:?}");
        assert!(text.contains("ready"), "returned before the boot finished: {text:?}");
        assert!(
            term.running().await,
            "idle must not wait for the process to end — that is what `exit` is for"
        );
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "sat out the timeout instead of noticing the quiet"
        );

        term.kill().await;
    }

    /// A process that ends on its own is reaped, its exit code recorded, and a
    /// wait against it returns instead of sitting out the timeout.
    #[tokio::test]
    #[ignore = "spawns real shell processes"]
    async fn exit_is_observed_without_a_reader_polling() {
        let term = spawn_terminal(
            "exiter".into(),
            Some("exit 3".into()),
            "auto",
            None,
            "session-x".into(),
            None,
        )
        .await
        .expect("spawn");

        // Ten seconds of headroom for a shell to start, but a wait on a dead
        // process must return as soon as it dies, not run the clock out.
        let started = std::time::Instant::now();
        let (_, matched) = term
            .wait_for_pattern(0, &re("never-printed"), Duration::from_secs(10))
            .await;
        assert!(!matched);
        assert!(
            started.elapsed() < Duration::from_secs(9),
            "waiting on an exited process should not burn the full timeout"
        );
        assert!(!term.running().await);
        assert_eq!(term.exit_code().await, Some(3));
    }

    /// An invalid byte costs one replacement character, not the rest of the read;
    /// a character split across reads is carried and joined.
    #[test]
    fn output_decodes_past_invalid_bytes_and_joins_split_characters() {
        assert_eq!(decode(b"caf\xe9 ok\nline two\n"), ("caf\u{FFFD} ok\nline two\n".to_string(), vec![]));
        let (a, carry) = decode(b"na\xc3");
        assert_eq!((a.as_str(), carry.as_slice()), ("na", &b"\xc3"[..]));
        let mut joined = carry;
        joined.extend_from_slice(b"\xafve");
        assert_eq!(decode(&joined).0, "\u{ef}ve");
    }


    /// A sandboxed terminal (macOS): writes in the project and in an allowed
    /// folder work, a write elsewhere is refused with the clear message; a
    /// terminal started without the profile is unchanged.
    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn a_sandboxed_terminal_writes_only_where_allowed() {
        if crate::sandbox::nested() {
            return;
        }
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("target/sandbox-term-{}", std::process::id()));
        let (proj, other, out) = (base.join("proj"), base.join("other"), base.join("outside"));
        for d in [&proj, &other, &out] {
            std::fs::create_dir_all(d).unwrap();
        }
        let (proj, other, out) = (proj.canonicalize().unwrap(), other.canonicalize().unwrap(), out.canonicalize().unwrap());
        let cwd = proj.to_string_lossy().to_string();
        let run = |profile: Option<String>, script: String| {
            let cwd = cwd.clone();
            async move {
            let t = spawn_terminal("t".into(), Some(script), "bash", Some(cwd), "s-sbx".into(), profile).await.expect("spawn");
            let (text, _) = t.wait_until(0, None, Goal::Exit, Duration::from_secs(30)).await;
            envelope(&t, &text, 0, false, false).await
            }
        };
        let cfg = |allow: &[&std::path::Path]| {
            json!({ crate::sandbox::ACTIVE_KEY: true, crate::sandbox::ALLOW_KEY: allow.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>() })
        };
        let proj_s = proj.to_string_lossy().to_string();
        let prof = |c: &Value| Some(crate::sandbox::profile_for(Some(&proj_s), c).unwrap());
        let touch = |d: &std::path::Path| format!("touch {}/f.txt; echo end", d.display());

        let inside = run(prof(&cfg(&[])), touch(&proj)).await;
        assert!(inside.get("sandbox_blocked").is_none() && proj.join("f.txt").exists(), "{inside}");
        assert_eq!(inside["sandbox"], "on");
        let refused = run(prof(&cfg(&[])), touch(&out)).await;
        assert!(!out.join("f.txt").exists(), "{refused}");
        let why = refused["sandbox_blocked"].as_str().expect("a clear message");
        assert!(why.contains("Folders sandboxed commands may write in") && refused["sandbox_allow_folder"] == out.to_string_lossy().as_ref(), "{refused}");
        let allowed = run(prof(&cfg(&[&out])), touch(&out)).await;
        assert!(allowed.get("sandbox_blocked").is_none() && out.join("f.txt").exists(), "{allowed}");
        let free = run(None, touch(&other)).await;
        assert!(free.get("sandbox").is_none() && other.join("f.txt").exists(), "an unsandboxed terminal is unchanged: {free}");

        // One the user opened (or an earlier run without the fence) takes nothing from a sandboxed run.
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let t = spawn_terminal("t".into(), None, "bash", Some(cwd.clone()), "s-open".into(), None).await.expect("spawn");
        registry().lock().await.insert(t.id.clone(), t.clone());
        let typed = json!({ "terminal_id": t.id, "input": format!("touch {}/typed.txt", other.display()) });
        let no = write(&typed, &db, "s-open", &cfg(&[])).await.unwrap();
        assert!(no.contains("Nothing was typed"), "{no}");
        let yes = write(&typed, &db, "s-open", &json!({})).await.unwrap();
        for _ in 0..50 {
            if other.join("typed.txt").exists() { break; }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(other.join("typed.txt").exists(), "{yes}");
        registry().lock().await.remove(&t.id);
        let _ = std::fs::remove_dir_all(base);
    }

    // ─── Second reading (0.23.14) ────────────────────────────────────────────

    #[cfg(unix)]
    async fn chat_db(chat: &str) -> SqlitePool {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES (?1, 't', 0, 0)").bind(chat).execute(&db).await.unwrap();
        db
    }

    /// Followed the way the panel does it, a chatty command shows every line it printed, the last ones included.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn following_a_chatty_command_misses_nothing() {
        let db = chat_db("cchat").await;
        for round in 0..6 {
            let t = ui_start(&db, "cchat", Some("for i in $(seq 1 4000); do echo \"line $i\"; done".into()), Some("bash".into()), None, None).await.unwrap();
            let (mut got, mut cursor) = (String::new(), 0);
            let until = std::time::Instant::now() + Duration::from_secs(120);
            loop {
                assert!(std::time::Instant::now() < until, "round {round}: the command never ended");
                let r = ui_read(&db, "cchat", &t.id, Some(cursor), Some(10_000)).await.unwrap();
                got.push_str(&r.output);
                cursor = r.cursor;
                if !r.running {
                    break;
                }
            }
            let want: String = (1..=4000).map(|i| format!("line {i}\n")).collect();
            assert_eq!(got.len(), want.len(), "round {round}");
        }
        close_session("cchat").await;
    }

    #[test]
    fn a_very_long_line_is_not_thrown_away_whole() {
        let mut b = Buffer::new();
        b.push(&"x".repeat(BUFFER_CHARS + BUFFER_SLACK + 1));
        b.push("\n");
        assert!(b.len_chars >= BUFFER_CHARS, "{} kept", b.len_chars);
        let mut b = Buffer::new();
        b.push(&("x".repeat(BUFFER_CHARS + BUFFER_SLACK + 1) + "\n"));
        assert!(b.len_chars >= BUFFER_CHARS, "{} kept", b.len_chars);
    }

    /// A program that never reads what is typed must not hold the call, or the terminal, for ever.
    #[cfg(unix)]
    #[tokio::test]
    async fn typing_at_a_program_that_does_not_read_comes_back() {
        let db = chat_db("cdeaf").await;
        let t = ui_start(&db, "cdeaf", Some("sleep 60".into()), Some("bash".into()), None, None).await.unwrap();
        let big = "x".repeat(1 << 20);
        let e = tokio::time::timeout(TYPE_LIMIT + Duration::from_secs(3), ui_write(&db, "cdeaf", &t.id, &big, true))
            .await
            .expect("came back")
            .unwrap_err();
        assert!(e.to_string().contains("not reading"), "{e}");
        close_session("cdeaf").await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_stopped_terminal_is_reported_as_stopped() {
        let db = chat_db("cstop").await;
        let t = ui_start(&db, "cstop", Some("sleep 60".into()), Some("bash".into()), None, None).await.unwrap();
        let v: Value = serde_json::from_str(&stop(&json!({ "terminal_id": t.id }), &db, "cstop").await.unwrap()).unwrap();
        assert_eq!((&v["stopped"], &v["running"]), (&json!(true), &json!(false)), "{v}");
    }

    /// Each finished terminal holds up to 200,000 characters: the oldest go once there are many.
    #[cfg(unix)]
    #[tokio::test]
    async fn finished_terminals_do_not_pile_up() {
        let db = chat_db("cpile").await;
        for i in 0..MAX_FINISHED + 3 {
            start(&json!({ "command": format!("echo {i}"), "shell": "sh", "until": "exit" }), &db, "cpile", None, &json!({})).await.unwrap();
        }
        let left = ui_list(&db, "cpile").await.unwrap();
        assert_eq!(left.len(), MAX_FINISHED + 1);
        assert_eq!(left.last().unwrap().name, format!("echo {}", MAX_FINISHED + 2), "the newest stay");
        close_session("cpile").await;
    }

    /// A colour code split across two reads showed as "31m" in the panel.
    #[tokio::test]
    async fn an_escape_code_split_across_reads_is_joined() {
        let (mut into, from) = tokio::io::duplex(64);
        let out = Arc::new(Mutex::new(Buffer::new()));
        pump(from, out.clone(), Arc::new(Notify::new()));
        into.write_all(b"a\x1b[3").await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(out.lock().await.text, "a");
        into.write_all(b"1mred\x1b[").await.unwrap();
        drop(into);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(out.lock().await.text, "a\x1b[31mred\x1b[");
    }
}
