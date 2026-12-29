//! `wsl_exec` — run Linux commands in WSL, optionally in a persistent shell.
//!
//! Two modes, chosen per call by the model:
//!
//!   * **one-shot (default)** — a fresh `bash -c` per call. No state carries
//!     over; a short timeout bounds it. This is the default deliberately: it is
//!     the predictable, cheap mode, and most calls do not need more.
//!   * **persistent** (`persist: true`) — the call runs in a long-lived shell
//!     scoped to the chat, so `cd`, `export`, activated venvs and started
//!     background jobs survive into later calls. Necessary for multi-step work
//!     (`cd repo && source .venv/bin/activate` then `pytest`), which one-shot
//!     mode fundamentally cannot express.
//!
//! The persistent shell is driven with a sentinel protocol rather than a PTY:
//! each command is followed by a marker carrying `$?`, and output is read until
//! that marker appears. `exec 2>&1` is issued once at session start so stderr
//! interleaves with stdout in the right order and one reader suffices.
//!
//! A command can kill its own shell (`exit`, a fatal signal). Without recovery
//! that would brick the chat's terminal for good, so a dead session is detected
//! and transparently replaced — with `session_restarted` reported, since the
//! accumulated state is genuinely gone and the model must not assume otherwise.
//! The command itself is never run a second time.

use crate::error::AppResult;
use crate::llm::types::{Tool, ToolFunction};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

/// Default wall-clock limit for a single command. Deliberately short: a hung
/// command should surface quickly rather than stall the turn. The model can
/// raise it per call for genuinely long work (builds, test suites).
const DEFAULT_TIMEOUT_SECS: u64 = 10;
const MAX_TIMEOUT_SECS: u64 = 900;

/// Idle sessions are reaped so abandoned shells do not accumulate one WSL
/// `bash` per chat for the lifetime of the app.
const IDLE_TTL: Duration = Duration::from_secs(30 * 60);

/// Output cap per call, so a runaway `cat` cannot blow up the context window.
const MAX_OUTPUT_CHARS: usize = 100_000;

/// WSL itself answering. Its first start after a boot takes a while; one that hangs is given up on.
const START_TIMEOUT: Duration = Duration::from_secs(60);

pub fn definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "wsl_exec".into(),
            description:
                "Run a Linux command in WSL (Ubuntu). Each call is independent by default. For \
                 multi-step work that needs state to carry — `cd repo`, then `source \
                 .venv/bin/activate`, then `pytest` — set `persist`; later calls then reuse that \
                 shell whether or not they pass it. Windows drives are under /mnt/c, /mnt/f."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "command": { "type": "string", "description": "As you would type it in bash." },
                    "persist": {
                        "type": "boolean",
                        "default": false,
                        "description": "Run in this chat's long-lived shell so cwd, env, and jobs survive into later calls."
                    },
                    "timeout_s": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": MAX_TIMEOUT_SECS,
                        "default": DEFAULT_TIMEOUT_SECS,
                        "description": "Raise for slow work (builds, test suites). A timeout also resets a persistent shell, since the stuck command still owns it."
                    },
                    "new_session": {
                        "type": "boolean",
                        "default": false,
                        "description": "Discard this chat's persistent shell and start clean. Use to clear bad state."
                    }
                },
                "required": ["command"]
            }),
        },
    }
}

// ── Session ──────────────────────────────────────────────────────────────────

/// A chat's place for its lasting shell. A call takes the shell out while it runs, so Stop, which drops the call, ends
/// the shell and the command in it.
struct Slot {
    session: Option<Session>,
    last_used: Instant,
}

struct Session {
    child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
    /// Printed after the last command's end marker: by a job it left running.
    left: Vec<u8>,
    seq: u64,
    /// Started under the shell sandbox; a run with another fence, or none, gets a new shell.
    fence: Option<Fence>,
}

/// A sandboxed run: the Windows drives are hidden from WSL except the project
/// (see `sandbox::wsl_args`).
#[derive(Clone, PartialEq)]
struct Fence {
    project: Option<String>,
    /// The places with saved keys kept shut, and what the user allows of them.
    places: (String, String),
}

/// `wsl.exe`, without the console window flash, matching the other spawn sites.
fn wsl() -> Command {
    // Tests run the same lines in this computer's own bash.
    #[cfg(all(test, unix))]
    let cmd = {
        let mut c = Command::new("sh");
        c.args(["-c", "shift; exec \"$@\"", "wsl"]);
        c
    };
    #[cfg(not(all(test, unix)))]
    #[allow(unused_mut)]
    let mut cmd = Command::new("wsl.exe");
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// What a command printed, fit for the result: saved values hidden before the cut, so none is left half shown.
fn printed(raw: &[u8], mut cut: bool) -> String {
    let mut text = crate::secrets::redact_active(&String::from_utf8_lossy(raw));
    if text.len() > MAX_OUTPUT_CHARS {
        text = crate::llm::repair::clip(&text, MAX_OUTPUT_CHARS);
        cut = true;
    }
    if cut {
        text.push_str("\n[output truncated]\n");
    }
    text
}

/// What follows `wsl.exe`: the command as is, or inside the fence.
async fn wsl_args(fence: Option<&Fence>, inner: &[&str]) -> Result<Vec<String>, String> {
    let Some(f) = fence else {
        return Ok(std::iter::once("-e").chain(inner.iter().copied()).map(String::from).collect());
    };
    let mut cmd = wsl();
    cmd.args(["-e", "sh", "-c", "id -u; id -g"]).stdin(Stdio::null()).kill_on_drop(true);
    let out = tokio::time::timeout(START_TIMEOUT, cmd.output())
        .await
        .map_err(|_| "WSL did not answer in a minute. Try `wsl --shutdown` in a terminal, then run this again.".to_string())?
        .map_err(|e| format!("failed to start WSL: {e}. Is WSL installed (`wsl --status`)?"))?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let mut ids = text.lines().filter_map(|l| l.trim().parse::<u32>().ok());
    let (Some(u), Some(g)) = (ids.next(), ids.next()) else {
        return Err("could not read the WSL user's id to start the sandboxed shell".into());
    };
    Ok(crate::sandbox::wsl_args(f.project.as_deref(), u, g, &f.places, inner))
}

/// Say a sandboxed WSL call was fenced, and what a refused write means.
fn mark(result: String, fenced: bool) -> String {
    if !fenced {
        return result;
    }
    let Ok(mut v) = serde_json::from_str::<Value>(&result) else { return result };
    v["sandbox"] = json!("on");
    v["sandbox_tools"] = json!(crate::sandbox::wrapped_tools());
    v["sandbox_scope"] = json!("Windows drives are hidden (read-only, empty) except the project folder. Inside Linux, places with saved keys (~/.ssh, ~/.aws, …) can't be read; other files are not fenced.");
    if v.get("output").and_then(Value::as_str).is_some_and(|o| o.contains("Read-only file system")) {
        v["sandbox_blocked"] = json!(
            "Blocked by the shell sandbox: a write to a Windows drive outside the project was refused (\"Read-only file system\"). \
             A sandboxed wsl_exec sees only the project folder on the Windows drives. Do not try to get round it. The user can \
             allow the folder for this zone (Zones, Behaviour, \"Folders sandboxed commands may write in\") or turn the shell sandbox off for this zone or in Settings, Runs."
        );
    } else if let Some(p) = v.get("output").and_then(Value::as_str).filter(|o| o.contains("Permission denied")).and_then(crate::secret_places::named_in_wsl) {
        v["sandbox_blocked"] = json!(crate::sandbox::read_blocked(&format!("This may be the shell sandbox: it keeps sandboxed commands out of {p}, where keys or passwords are saved."), &p));
        v["sandbox_allow_place"] = json!(p);
    }
    v.to_string()
}

impl Session {
    async fn start(fence: Option<Fence>) -> Result<Self, String> {
        let args = wsl_args(fence.as_ref(), &["bash"]).await?;
        let mut child = wsl()
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // `exec 2>&1` sends the shell's own errors to stdout; a pipe nobody reads would fill and stop it.
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("failed to start WSL: {e}. Is WSL installed (`wsl --status`)?"))?;
        crate::util::children::track(child.id());

        let stdin = child.stdin.take().ok_or("WSL child has no stdin")?;
        let stdout = child.stdout.take().ok_or("WSL child has no stdout")?;
        let mut s = Session { child, stdin, stdout, left: Vec::new(), seq: 0, fence };
        // Fold stderr into stdout for the whole session: preserves interleaving
        // and means a single reader can see everything.
        s.stdin
            .write_all(b"exec 2>&1\n")
            .await
            .map_err(|e| format!("WSL handshake failed: {e}"))?;
        Ok(s)
    }

    /// Run one command, adding what it prints to `out`. Its exit code, and whether it ended the shell too.
    async fn run(&mut self, cmd: &str, out: &mut Vec<u8>, cut: &mut bool) -> (i32, bool) {
        self.seq += 1;
        // The leading newline guarantees the marker starts its own line even if
        // the command left output without a trailing newline.
        let token = format!("\n__MZ_WSL_END_{}__", self.seq);
        // `eval` with no input: a command that reads its input (`cat`, `ssh`) took the marker's own line for it, and
        // one with a quote left open took that line into the string.
        let script = format!(
            "eval '{}' </dev/null\n__mz_rc=$?; printf '\\n{}%d\\n' \"$__mz_rc\"\n",
            cmd.replace('\'', "'\\''"),
            token.trim_start(),
        );
        // A shell that has gone shows as the end of its output, below.
        let _ = self.stdin.write_all(script.as_bytes()).await;
        *out = std::mem::take(&mut self.left);
        let mut from = 0;
        loop {
            let at = out[from..].windows(token.len()).position(|w| w == token.as_bytes()).map(|i| from + i);
            if let Some(at) = at {
                let code = at + token.len();
                if let Some(end) = out[code..].iter().position(|b| *b == b'\n').map(|i| code + i) {
                    let rc = String::from_utf8_lossy(&out[code..end]).trim().parse().unwrap_or(-1);
                    self.left = out.split_off(end + 1);
                    out.truncate(at);
                    return (rc, false);
                }
            }
            // Only the start is shown; the end is kept for the marker, which is shorter than this.
            const KEEP: usize = MAX_OUTPUT_CHARS + 4096;
            if at.is_none() && out.len() > 2 * KEEP {
                out.drain(KEEP..out.len() - 256);
                *cut = true;
            }
            from = at.unwrap_or(out.len().saturating_sub(token.len()));
            if !matches!(self.stdout.read_buf(out).await, Ok(1..)) {
                let status = tokio::time::timeout(Duration::from_secs(5), self.child.wait()).await;
                return (status.ok().and_then(Result::ok).and_then(|s| s.code()).unwrap_or(-1), true);
            }
        }
    }
}

/// Persistent sessions, keyed by chat id. Held only to find a chat's own: a command runs under the chat's lock, so
/// another chat's never waits for it.
fn sessions() -> &'static Mutex<HashMap<String, Arc<Mutex<Slot>>>> {
    static SESSIONS: OnceLock<Mutex<HashMap<String, Arc<Mutex<Slot>>>>> = OnceLock::new();
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Drop sessions idle beyond the TTL. Cheap enough to run on every call, which
/// avoids needing a background reaper task. One in use is not idle.
fn reap_idle(map: &mut HashMap<String, Arc<Mutex<Slot>>>) {
    map.retain(|_, s| s.try_lock().map_or(true, |s| s.last_used.elapsed() < IDLE_TTL));
}

/// Tear down a chat's session, e.g. when the chat is deleted.
pub async fn close_session(chat_id: &str) {
    sessions().lock().await.remove(chat_id);
}

// ── Entry point ──────────────────────────────────────────────────────────────

pub async fn run(args: &Value, chat_id: &str, zone_config: &Value, project_dir: Option<&str>) -> AppResult<String> {
    let fence = crate::sandbox::active(zone_config).then(|| Fence {
        project: project_dir.map(str::trim).filter(|d| !d.is_empty()).map(String::from),
        places: {
            let home = crate::secret_places::home();
            crate::secret_places::for_wsl(&crate::secret_places::allowed(zone_config, &home), &home)
        },
    });
    let fenced = fence.is_some();
    Ok(mark(run_in(args, chat_id, fence).await?, fenced))
}

async fn run_in(args: &Value, chat_id: &str, fence: Option<Fence>) -> AppResult<String> {
    let command = args.get("command").and_then(|v| v.as_str()).unwrap_or("").trim();
    if command.is_empty() {
        return Ok(json!({ "error": "command is required", "error_kind": "invalid_args" }).to_string());
    }
    let persist = args.get("persist").and_then(|v| v.as_bool()).unwrap_or(false);
    let new_session = args.get("new_session").and_then(|v| v.as_bool()).unwrap_or(false);
    let timeout = Duration::from_secs(
        args.get("timeout_s")
            .and_then(|v| v.as_u64())
            .unwrap_or(DEFAULT_TIMEOUT_SECS)
            .clamp(1, MAX_TIMEOUT_SECS),
    );

    // Once a chat has a live shell, keep using it even for calls that did not
    // ask to persist -- silently running those in a *different* shell would
    // make cwd appear to flip back and forth between calls.
    let (slot, first) = {
        let mut map = sessions().lock().await;
        reap_idle(&mut map);
        match map.get(chat_id) {
            Some(s) => (s.clone(), false),
            None if persist => {
                let s = Arc::new(Mutex::new(Slot { session: None, last_used: Instant::now() }));
                map.insert(chat_id.to_string(), s.clone());
                (s, true)
            }
            None => {
                drop(map);
                return Ok(one_shot(command, timeout, fence.as_ref()).await);
            }
        }
    };
    let mut slot = slot.lock().await;

    // Taken out while it runs. None: Stop, a timeout or the command itself ended it. One started under another
    // sandbox setting, or that has ended since, is replaced too, with a note.
    let live = slot.session.take().filter(|s| !new_session && s.fence == fence).and_then(|mut s| matches!(s.child.try_wait(), Ok(None)).then_some(s));
    let restarted = new_session || (live.is_none() && !first);
    let mut session = match live {
        Some(s) => s,
        None => match Session::start(fence).await {
            Ok(s) => s,
            Err(e) => return Ok(json!({ "error": e, "error_kind": "wsl_unavailable" }).to_string()),
        },
    };

    let (mut out, mut cut) = (Vec::new(), false);
    let result = crate::util::clock::Awake(timeout).within(session.run(command, &mut out, &mut cut)).await;
    slot.last_used = Instant::now();
    let output = printed(&out, cut);

    // The shell is not kept after either: the command still owns it, or has ended it. The command may well have
    // taken effect, so it is not run again.
    let Some((code, ended)) = result else {
        return Ok(json!({
            "error": format!("timed out after {}s", timeout.as_secs()),
            "error_kind": "timeout",
            "output": output,
            "session_restarted": true,
            "note": "The persistent shell was reset because the command still owned it. \
                     The command was NOT re-run — it may have partially applied.",
        })
        .to_string());
    };
    let mut v = json!({ "output": output, "exit_code": code, "mode": "persistent" });
    if ended {
        v["session_restarted"] = json!(true);
        v["note"] = json!(
            "The command ended the persistent shell (`exit`, or it was killed), so the next call starts a new one: \
             working directory, environment variables and background jobs are gone."
        );
        return Ok(v.to_string());
    }
    slot.session = Some(session);
    if restarted {
        v["session_restarted"] = json!(true);
        v["note"] = json!(
            "The shell was restarted, so previous working directory, environment \
             variables and background jobs are gone. Re-establish any state you rely on."
        );
    }
    Ok(v.to_string())
}

/// One-shot: a fresh `bash -c`, nothing retained.
async fn one_shot(command: &str, timeout: Duration, fence: Option<&Fence>) -> String {
    let args = match wsl_args(fence, &["bash", "-c", command]).await {
        Ok(a) => a,
        Err(e) => return json!({ "error": e, "error_kind": "wsl_unavailable" }).to_string(),
    };
    let mut cmd = wsl();
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return json!({
                "error": format!("failed to start WSL: {e}. Is WSL installed (`wsl --status`)?"),
                "error_kind": "wsl_unavailable",
            })
            .to_string()
        }
    };

    let pid = child.id();
    let mut ran = Box::pin(super::shell::output_of(child));
    let mut tree = crate::util::children::Tree::of(pid); // after the child, so it goes first
    let ran = crate::util::clock::Awake(timeout).within(&mut ran).await;
    if matches!(ran, Some(Ok(_))) {
        tree.finished();
    }
    match ran {
        None => json!({
            "error": format!("timed out after {}s", timeout.as_secs()),
            "error_kind": "timeout",
            "note": "Raise timeout_s for slow commands, or use persist=true to keep a shell \
                     alive across calls.",
        })
        .to_string(),
        Some(Err(e)) => json!({ "error": format!("WSL command failed: {e}"), "error_kind": "wsl_error" }).to_string(),
        Some(Ok(out)) => {
            let mut raw = out.stdout;
            if !out.stderr.trim_ascii().is_empty() {
                raw.extend(out.stderr);
            }
            json!({
                "output": printed(&raw, false),
                "exit_code": out.status.code().unwrap_or(-1),
                "mode": "one_shot",
            })
            .to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn call(chat: &'static str, v: Value) -> Value {
        serde_json::from_str(&run(&v, chat, &json!({}), None).await.unwrap()).unwrap()
    }
    fn out(v: &Value) -> String {
        v.get("output").and_then(|x| x.as_str()).unwrap_or("").trim().to_string()
    }

    /// On Windows against a real WSL install, so opt-in there: `cargo test --lib wsl -- --ignored --nocapture`.
    /// Elsewhere this computer's bash stands in for it.
    #[tokio::test]
    #[cfg_attr(windows, ignore = "requires a working WSL installation")]
    async fn wsl_session_semantics() {
        // Default is one-shot: nothing carries over.
        let a = call("A", json!({"command": "cd /etc && pwd"})).await;
        assert_eq!(a["mode"], "one_shot");
        assert_eq!(out(&a), "/etc");
        let b = call("A", json!({"command": "pwd"})).await;
        assert_ne!(out(&b), "/etc", "one-shot must not retain cwd");

        // persist=true keeps cwd and env across calls...
        let c = call("A", json!({"command": "cd /etc && pwd", "persist": true})).await;
        assert_eq!(c["mode"], "persistent");
        assert_eq!(out(&call("A", json!({"command": "pwd"})).await), "/etc",
            "cwd must survive; later calls reuse the live shell even without persist");
        call("A", json!({"command": "export FOO=bar"})).await;
        assert_eq!(out(&call("A", json!({"command": "echo $FOO"})).await), "bar");

        // ...but sessions are per chat.
        let other = call("B", json!({"command": "echo foo=[$FOO]", "persist": true})).await;
        assert_eq!(out(&other), "foo=[]", "chat B must not see chat A's env");

        // A command that kills the shell is recovered from transparently.
        let _ = call("A", json!({"command": "exit 7"})).await;
        let after = call("A", json!({"command": "echo alive"})).await;
        assert_eq!(out(&after), "alive", "session must recover after exit");
        assert_eq!(after["session_restarted"], json!(true), "restart must be reported");

        // Timeout bounds a hung command and resets the shell rather than re-running it.
        let t = call("A", json!({"command": "sleep 30", "timeout_s": 1})).await;
        assert_eq!(t["error_kind"], "timeout");
        assert_eq!(out(&call("A", json!({"command": "echo back"})).await), "back");

        // new_session discards accumulated state.
        call("A", json!({"command": "export X=1", "persist": true})).await;
        let fresh = call("A", json!({"command": "echo x=[$X]", "new_session": true})).await;
        assert_eq!(out(&fresh), "x=[]");

        // Exit codes propagate; stderr interleaves with stdout in order.
        assert_eq!(call("A", json!({"command": "false"})).await["exit_code"], 1);
        // stderr is captured alongside stdout, but their interleaving is not
        // guaranteed (see module docs), so assert presence rather than order.
        let both = call("A", json!({"command": "echo one; echo two >&2; echo three"})).await;
        let text = out(&both);
        for expected in ["one", "two", "three"] {
            assert!(text.contains(expected), "missing {expected:?} in {text:?}");
        }

        close_session("A").await;
        close_session("B").await;
    }

    /// One chat's long command held every other chat's, and deleting a chat, until it ended.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_chat_does_not_wait_for_another_chats_command() {
        let slow = tokio::spawn(call("slow", json!({"command": "sleep 4; echo done", "persist": true})));
        tokio::time::sleep(Duration::from_millis(300)).await;
        let begun = Instant::now();
        assert_eq!(out(&call("quick", json!({"command": "echo hi", "persist": true})).await), "hi");
        assert_eq!(out(&call("other", json!({"command": "echo hi"})).await), "hi");
        close_session("quick").await;
        assert!(begun.elapsed() < Duration::from_secs(2), "{:?}", begun.elapsed());
        assert_eq!(out(&slow.await.unwrap()), "done");
        close_session("slow").await;
    }

    /// The limit is for the whole command: one that kept printing never met it, and a line without end filled memory.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_command_that_keeps_printing_runs_out_of_time() {
        for cmd in ["while true; do echo tick; sleep 0.2; done", "yes | tr -d '\\n'"] {
            let v = tokio::time::timeout(Duration::from_secs(6), call("ticks", json!({"command": cmd, "persist": true, "timeout_s": 1}))).await.expect("no limit");
            assert_eq!(v["error_kind"], "timeout", "{cmd}");
            let n = out(&v).len();
            assert!(n > 0 && n < MAX_OUTPUT_CHARS + 100, "{cmd}: {n}");
        }
        close_session("ticks").await;
    }

    /// Bytes that are not text, and a command that ends its own shell, were taken for a dead shell and run again.
    #[cfg(unix)]
    #[tokio::test]
    async fn no_command_is_run_twice() {
        let t = tempfile::tempdir().unwrap();
        let ran = t.path().join("ran").display().to_string();
        let odd = call("twice", json!({"command": format!("echo a >> {ran}; printf '\\377\\n'"), "persist": true})).await;
        assert_eq!((odd["exit_code"].as_i64(), out(&odd).as_str()), (Some(0), "\u{FFFD}"), "{odd}");
        let ends = call("twice", json!({"command": format!("echo b >> {ran}; echo kept; exit 3")})).await;
        assert_eq!((ends["exit_code"].as_i64(), out(&ends).as_str()), (Some(3), "kept"), "{ends}");
        assert_eq!(std::fs::read_to_string(&ran).unwrap(), "a\nb\n");
        let next = call("twice", json!({"command": "echo on"})).await;
        assert_eq!((out(&next).as_str(), &next["session_restarted"], &next["mode"]), ("on", &json!(true), &json!("persistent")));
        close_session("twice").await;
    }

    /// A command that reads its input took the line that marks its end, and hung until the time limit.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_command_that_reads_input_or_has_an_open_quote_ends() {
        for (cmd, said) in [("cat; echo after", "after"), ("echo 'it'\\''s'; echo \"open", "unexpected EOF"), ("cat <<X\nin\nX", "in")] {
            let v = call("reads", json!({"command": cmd, "persist": true, "timeout_s": 3})).await;
            assert!(out(&v).contains(said), "{cmd}: {v}");
        }
        close_session("reads").await;
    }

    /// Stop drops the call: the command ends with it, not half an hour later.
    #[cfg(unix)]
    #[tokio::test]
    async fn stop_ends_the_command_in_a_lasting_shell() {
        let pid = std::process::id();
        let up = || std::process::Command::new("pgrep").args(["-f", &format!("sleep 51\\.{pid}( |$)")]).output().unwrap().status.success();
        let stopped = call("stop", json!({"command": format!("exec sleep 51.{pid}"), "persist": true, "timeout_s": 60}));
        assert!(tokio::time::timeout(Duration::from_secs(1), stopped).await.is_err());
        let left = (0..20).all(|_| up() && { std::thread::sleep(Duration::from_millis(50)); true });
        let _ = std::process::Command::new("pkill").args(["-f", &format!("sleep 51\\.{pid}( |$)")]).status();
        assert!(!left);
        assert_eq!(call("stop", json!({"command": "echo on"})).await["session_restarted"], json!(true));
        close_session("stop").await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn long_output_is_cut_and_the_shell_goes_on() {
        let v = call("long", json!({"command": "head -c 3000000 /dev/zero | tr '\\0' x", "persist": true})).await;
        assert_eq!(v["exit_code"], 0);
        assert!(out(&v).ends_with("[output truncated]") && out(&v).len() < MAX_OUTPUT_CHARS + 100);
        assert_eq!(out(&call("long", json!({"command": "echo next"})).await), "next");
        close_session("long").await;
    }
}
