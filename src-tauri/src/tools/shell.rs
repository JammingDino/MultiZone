use crate::error::AppResult;
use crate::llm::types::{Tool, ToolFunction};
use std::process::Stdio;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::time::{timeout, timeout_at, Duration, Instant};

/// Characters of stdout/stderr returned to the model. Beyond this the tail is
/// kept — the end of a build log is the part that says what happened — and the
/// whole output goes to a file the model can `read` in windows. Same ceiling as
/// `terminal_read`. Without it, `cat` on a large log put the whole thing into
/// context and could end the turn on its own.
pub(crate) const MAX_RETURN_CHARS: usize = 30_000;

/// How long a command may run when neither the call nor the zone's
/// `shell_exec.timeout_secs` says: Claude Code's own default. It was 30 s,
/// and in the 2026-12-02 harness benchmark a 45-second benchmark script timed
/// out, lost the output printed before it, and cost the model a re-run plus a
/// background-and-poll workaround the plain CLI never needed.
const DEFAULT_TIMEOUT_SECS: u64 = 120;
/// The most a call may ask for with `timeout` unless the app's
/// `bashMaxTimeoutSecs` says otherwise (0 there is no limit); a zone set higher
/// keeps its own. It was 600 s; a rare benchmark task needs longer, and Stop
/// ends a running command whatever its timeout (0.23.3).
const MAX_TIMEOUT_SECS: u64 = 3600;

pub fn definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "bash".into(),
            description: format!(
                "Run a shell command in the working directory and get back stdout, stderr and the \
                 exit code. Output longer than {MAX_RETURN_CHARS} characters is cut to its tail \
                 and the full text saved to a file whose path is returned.\n\n\
                 For terminal operations — git, package managers, builds, tests, \
                 scripts. Do NOT use it for files: `read`, `write` and `edit` do that and show \
                 the user what happened. Search with `grep`/`glob`; shell search only for what \
                 they cannot do.\n\n\
                 A command is stopped after {DEFAULT_TIMEOUT_SECS} seconds unless the call passes \
                 `timeout` (max {MAX_TIMEOUT_SECS}). For a server or watcher that never ends, run \
                 it in the background with output to a file and `read` it.\n\n\
                 Git: only commit, push or open a PR when asked. Before committing: \
                 `git status` and `git diff`, stage only what you changed, never commit secrets, \
                 never skip hooks or force-push unless told to."
            ),
            parameters: json!({
                "type": "object",
                "properties": {
                    "command": {
                        "type": "string",
                        "description": "The command to execute"
                    },
                    "workdir": {
                        "type": "string",
                        "description": "Directory to run in, relative to the working directory. Use this instead of `cd`."
                    },
                    "shell": {
                        "type": "string",
                        "enum": ["auto", "cmd", "powershell", "bash"],
                        "description": "Shell to use. 'auto' picks PowerShell on Windows and bash/sh on Unix."
                    },
                    "env": {
                        "type": "object",
                        "description": "Extra environment variables for this command, e.g. {\"GITHUB_TOKEN\": \"<secret:GITHUB_TOKEN>\"}.",
                        "additionalProperties": { "type": "string" }
                    },
                    "timeout": {
                        "type": "integer",
                        "description": "Seconds before the command is stopped. Raise it for a long build or test suite: one that hangs (a test that loops) runs until its timeout. Run the tests for the code you changed before a whole suite. Output printed before a timeout is still returned."
                    }
                },
                "required": ["command"]
            }),
        },
    }
}

/// Where versions before 0.23.14 saved long output ([`super::outputs`] has it now). Still one of the file tools' allowed roots
/// (`filesystem::allowed_roots`), so an older message's path opens for as long as its file is there.
pub fn old_spill_dir() -> std::path::PathBuf {
    // A test profile doesn't know the app's own chats, so it must not count or delete what they left.
    std::env::temp_dir().join(crate::util::profile().map_or("multizone-bash-output".into(), |p| format!("multizone-bash-output-{p}")))
}

/// Keep the tail of a long output and park the whole thing on disk, with its chat. Returns
/// what to send and, when cut, where the rest is (or why it could not be kept).
pub(crate) fn spill(text: &str, tag: &str, chat: Option<&str>) -> (String, Option<std::io::Result<String>>) {
    // Before the cut and the file: a value split by the cut, or parked on disk, stays hidden.
    let text = &crate::secrets::redact_active(text);
    let n = text.chars().count();
    if n <= MAX_RETURN_CHARS {
        return (text.to_string(), None);
    }
    let saved = super::outputs::keep(chat, tag, text);
    let tail: String = text.chars().skip(n - MAX_RETURN_CHARS).collect();
    (tail, Some(saved))
}

/// One way to launch the command. `stdin` carries the script when the shell
/// reads its command from standard input (the robust path for PowerShell on
/// Windows, which side-steps argument-quoting bugs); otherwise the command is
/// already baked into `args` and stdin is left empty.
struct Candidate {
    prog: String,
    args: Vec<String>,
    stdin: Option<String>,
}

/// What a command printed before Stop ended it, by chat, for that call's
/// result (0.23.3): Continue then picks up with the output in view.
fn stopped() -> &'static Mutex<std::collections::HashMap<String, Value>> {
    static STOPPED: std::sync::OnceLock<Mutex<std::collections::HashMap<String, Value>>> = std::sync::OnceLock::new();
    STOPPED.get_or_init(Default::default)
}

/// The output of the chat's command that Stop ended, once.
pub fn take_stopped(chat_id: &str) -> Option<Value> {
    stopped().lock().unwrap_or_else(|e| e.into_inner()).remove(chat_id)
}

/// [`take_stopped`] for the call Stop ended, `tool`: its output only when it
/// is a shell call. Always drains, so output parked by a shell dropped some
/// other way never rides on a later stopped call of another tool.
pub fn take_stopped_for(chat_id: &str, tool: &str) -> Option<Value> {
    take_stopped(chat_id).filter(|_| tool == "bash")
}

/// Parks the output so far when the call is dropped before it returns.
struct Unfinished {
    chat: Option<String>,
    keep: Option<String>,
    out: Arc<Mutex<Vec<u8>>>,
    err: Arc<Mutex<Vec<u8>>>,
}
impl Drop for Unfinished {
    fn drop(&mut self) {
        let Some(chat) = self.chat.take() else { return };
        let text = |b: &Arc<Mutex<Vec<u8>>>| String::from_utf8_lossy(&b.lock().unwrap_or_else(|e| e.into_inner())).into_owned();
        let mut v = json!({});
        put_output(&mut v, &text(&self.out), &text(&self.err), self.keep.as_deref());
        stopped().lock().unwrap_or_else(|e| e.into_inner()).insert(chat, v);
    }
}

/// `chat_id` names the chat whose Stop may end the call (see [`take_stopped`]).
pub async fn run(args: &Value, zone_config: &Value, project_dir: Option<&str>, chat_id: Option<&str>) -> AppResult<String> {
    let command = args.get("command").and_then(|v| v.as_str()).unwrap_or("").trim();
    if command.is_empty() {
        return Ok(json!({ "error": "command is required", "error_kind": "invalid_args" }).to_string());
    }

    let shell = args.get("shell").and_then(|v| v.as_str()).unwrap_or("auto");
    let cfg = zone_config.get("shell_exec").cloned().unwrap_or(Value::Null);
    let zone_secs = cfg.get("timeout_secs").and_then(|v| v.as_u64());
    let cap = zone_config.get("bash_max_timeout_secs").and_then(Value::as_u64).unwrap_or(MAX_TIMEOUT_SECS);
    let timeout_secs = resolve_timeout(args.get("timeout").and_then(|v| v.as_u64()), zone_secs, cap);

    let mut candidates = build_candidates(command, shell);
    // The shell sandbox (docs/SANDBOX.md): writes fenced to the project, temp and tool caches.
    let sandboxed = crate::sandbox::active(zone_config);
    let project = project_dir.map(str::trim).filter(|d| !d.is_empty());
    if sandboxed && crate::sandbox::AVAILABLE {
        let profile = match crate::sandbox::profile_for(project, zone_config) {
            Ok(p) => p,
            Err(refusal) => return Ok(refusal),
        };
        for c in &mut candidates {
            (c.prog, c.args) = crate::sandbox::wrap(&c.prog, &c.args, &profile);
        }
    }

    // `workdir` is a subdirectory of the working directory, never a way out of
    // it: the shell can `cd` anywhere anyway, but the tool's own argument should
    // not be the thing that quietly moves an agent outside the project.
    let workdir: Option<std::path::PathBuf> = match (
        project_dir.map(str::trim).filter(|d| !d.is_empty()),
        args.get("workdir").and_then(|v| v.as_str()).map(str::trim).filter(|w| !w.is_empty()),
    ) {
        (Some(dir), Some(sub)) => Some(workdir_in(dir, sub)),
        (Some(dir), None) => Some(std::path::PathBuf::from(dir)),
        (None, _) => None,
    };
    if let Some(w) = &workdir {
        if !w.is_dir() {
            return Ok(json!({
                "error": format!("workdir does not exist: {}", w.to_string_lossy()),
                "error_kind": "invalid_args",
            })
            .to_string());
        }
    }

    let mut spawned = None;
    let mut last_err = String::new();

    for cand in &candidates {
        let mut cmd = Command::new(crate::util::program::shell(&cand.prog));
        crate::util::program::shell_args(cmd.as_std_mut(), &cand.prog, &cand.args);
        cmd.stdin(if cand.stdin.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Kill the child if we drop it (e.g. on timeout) so it doesn't orphan.
            .kill_on_drop(true);

        if let Some(dir) = &workdir {
            cmd.current_dir(dir);
        }
        if let Some(env) = args.get("env").and_then(Value::as_object) {
            cmd.envs(env.iter().filter_map(|(k, v)| v.as_str().map(|v| (k, v))));
        }
        // Its own process group, so a timeout or Stop ends what the shell
        // started too, not only the shell (see `children::Tree`).
        #[cfg(unix)]
        cmd.process_group(0);

        // Suppress the transient console window on Windows.
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        match cmd.spawn() {
            Ok(mut child) => {
                // Feed the command via stdin when the shell expects it.
                if let Some(script) = &cand.stdin {
                    if let Some(stdin) = child.stdin.take() {
                        feed(stdin, script.clone());
                    }
                }
                spawned = Some(child);
                break;
            }
            Err(e) => { last_err = e.to_string(); }
        }
    }

    let Some(mut child) = spawned else {
        return Ok(json!({
            "error": format!("Failed to start shell. Last error: {last_err}"),
            "error_kind": "environment",
            "hint": "Ensure the required shell is installed and in PATH.",
        }).to_string());
    };

    let mut group = crate::util::children::Tree::of(child.id());
    // Read the pipes as the command runs, so a timeout still returns what it
    // printed (a test runner's last lines say how far it got).
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    let (out_buf, out_reader) = drain(child.stdout.take());
    let (err_buf, err_reader) = drain(child.stderr.take());
    let readers = async {
        let _ = out_reader.await;
        let _ = err_reader.await;
    };
    let taken = |b: &Arc<Mutex<Vec<u8>>>| String::from_utf8_lossy(&b.lock().unwrap_or_else(|e| e.into_inner())).into_owned();
    let keep = super::outputs::own(zone_config);
    let mut unfinished = Unfinished { chat: chat_id.map(str::to_string), keep: keep.map(str::to_string), out: out_buf.clone(), err: err_buf.clone() };

    let result = match timeout_at(deadline, child.wait()).await {
        Ok(Ok(status)) => {
            // Finished: a job it left running in the background is its to keep.
            group.finished();
            // EOF on the pipes, bounded by the same deadline: a job the
            // command left running in the background can hold them open.
            let _ = timeout_at(deadline, readers).await;
            let mut v = json!({ "exit_code": status.code() });
            put_output(&mut v, &taken(&out_buf), &taken(&err_buf), keep);
            crate::sandbox::annotate(&mut v, sandboxed, project);
            Ok(v.to_string())
        }
        Ok(Err(e)) => Ok(json!({ "error": e.to_string(), "error_kind": "runtime" }).to_string()),
        Err(_) => {
            drop(group); // before the shell: with that gone, what it started can't be found on Windows
            let _ = child.kill().await;
            let _ = timeout(Duration::from_millis(500), readers).await;
            let mut v = json!({
                "error": format!("Command timed out after {timeout_secs}s"),
                "error_kind": "timeout",
                "hint": match cap {
                    0 => "It was stopped; what it printed so far is below. If it needs longer, run it again with a larger `timeout`.".to_string(),
                    _ => format!("It was stopped; what it printed so far is below. If it needs longer, run it again with `timeout` (up to {}s: the app setting bashMaxTimeoutSecs, in Settings → Runs, where 0 is no limit).", cap.max(zone_secs.unwrap_or(0))),
                },
            });
            put_output(&mut v, &taken(&out_buf), &taken(&err_buf), keep);
            crate::sandbox::annotate(&mut v, sandboxed, project);
            Ok(v.to_string())
        }
    };
    unfinished.chat = None;
    result
}

/// The call's `timeout`, else the zone's, else the default. A call may go up to
/// `cap` (0: no limit), or to the zone's own limit when that is higher.
/// `workdir` under the project: a relative one joins it; an absolute one that
/// already lies inside it (models pass the project path itself) is kept, any
/// other absolute one is read as relative, so it can't leave the project.
fn workdir_in(dir: &str, sub: &str) -> std::path::PathBuf {
    let d = std::path::Path::new(dir);
    let s = std::path::Path::new(sub);
    if s.is_absolute() && s.starts_with(d) && !s.components().any(|c| c == std::path::Component::ParentDir) {
        return s.to_path_buf();
    }
    // Joining a path with a drive would put it in the project's place.
    let mut sub = sub.trim_start_matches(['/', '\\']);
    while let [drive, b':', ..] = sub.as_bytes() {
        if !drive.is_ascii_alphabetic() {
            break;
        }
        sub = sub[2..].trim_start_matches(['/', '\\']);
    }
    d.join(sub)
}

fn resolve_timeout(call: Option<u64>, zone: Option<u64>, cap: u64) -> u64 {
    let base = zone.unwrap_or(DEFAULT_TIMEOUT_SECS);
    let cap = if cap == 0 { u64::MAX } else { cap.max(base) };
    match call {
        // A tokio deadline overflows near u64::MAX; ten years is no limit.
        Some(secs) => secs.clamp(1, cap.min(315_360_000)),
        None => base,
    }
}

/// Send a script while the shell already runs it: one that is waited for here is outside the time limit, and stuck for good
/// when the shell stops reading to print. Ends with the shell.
pub(super) fn feed(mut stdin: tokio::process::ChildStdin, script: String) {
    tokio::spawn(async move {
        let _ = stdin.write_all(script.as_bytes()).await;
        let _ = stdin.shutdown().await;
    });
}

/// The most of one stream that is kept while a command runs; past it the oldest goes.
const MAX_KEPT_BYTES: usize = 64 << 20;

/// Collect a pipe into a buffer that outlives the command.
pub(super) fn drain<R: AsyncRead + Unpin + Send + 'static>(pipe: Option<R>) -> (Arc<Mutex<Vec<u8>>>, tokio::task::JoinHandle<()>) {
    let buf = Arc::new(Mutex::new(Vec::new()));
    let sink = buf.clone();
    let task = tokio::spawn(async move {
        let Some(mut pipe) = pipe else { return };
        let mut chunk = [0u8; 8192];
        while let Ok(n) = pipe.read(&mut chunk).await {
            if n == 0 {
                break;
            }
            let mut kept = sink.lock().unwrap_or_else(|e| e.into_inner());
            kept.extend_from_slice(&chunk[..n]);
            if kept.len() > MAX_KEPT_BYTES + MAX_KEPT_BYTES / 4 {
                let cut = kept.len() - MAX_KEPT_BYTES;
                let note = format!("[earlier output was dropped: only the last {} MB is kept]\n", MAX_KEPT_BYTES >> 20);
                kept.splice(..cut, note.into_bytes());
            }
        }
    });
    (buf, task)
}

/// `wait_with_output`, holding no more than [`MAX_KEPT_BYTES`] of each stream.
pub(super) async fn output_of(mut child: tokio::process::Child) -> std::io::Result<std::process::Output> {
    let (out, out_reader) = drain(child.stdout.take());
    let (err, err_reader) = drain(child.stderr.take());
    let status = child.wait().await?;
    let _ = tokio::join!(out_reader, err_reader);
    let taken = |b: Arc<Mutex<Vec<u8>>>| std::mem::take(&mut *b.lock().unwrap_or_else(|e| e.into_inner()));
    Ok(std::process::Output { status, stdout: taken(out), stderr: taken(err) })
}

/// stdout and stderr into the result, long ones cut to their tail with the
/// whole text parked on disk.
pub(super) fn put_output(v: &mut Value, stdout: &str, stderr: &str, chat: Option<&str>) {
    let (stdout, out_file) = spill(stdout, "out", chat);
    let (stderr, err_file) = spill(stderr, "err", chat);
    v["stdout"] = json!(stdout);
    v["stderr"] = json!(stderr);
    if out_file.is_some() || err_file.is_some() {
        v["truncated"] = json!(true);
        let mut lost = None;
        for (key, file) in [("stdout_file", out_file), ("stderr_file", err_file)] {
            match file {
                Some(Ok(f)) => v[key] = json!(f),
                Some(Err(e)) => lost = Some(e),
                None => {}
            }
        }
        let rest = match lost {
            None => "The full text is saved to a file — `read` it (with offset/limit) if the \
                     part you need is earlier, or re-run with a narrower command."
                .to_string(),
            Some(e) => format!("The rest could not be saved to a file ({e}): re-run with a narrower command if the part you need is earlier."),
        };
        v["note"] = json!(format!("Output longer than {MAX_RETURN_CHARS} characters: only the tail is shown. {rest}"));
    }
}

/// PowerShell candidate: the command is read from stdin rather than passed as an argument, which Windows' quoting would
/// spoil for one with quotes, `$` or newlines.
fn powershell_candidate(prog: &str, command: &str) -> Candidate {
    Candidate {
        prog: prog.into(),
        args: crate::util::program::POWERSHELL.map(String::from).to_vec(),
        stdin: Some(crate::util::program::powershell_script(command)),
    }
}

/// Returns the launch candidates to try in order.
fn build_candidates(command: &str, shell: &str) -> Vec<Candidate> {
    let arg = |prog: &str, args: Vec<String>| Candidate { prog: prog.into(), args, stdin: None };
    let c = command.to_string();

    #[cfg(windows)]
    {
        match shell {
            "bash" => vec![arg("bash", vec!["-c".into(), c])],
            "cmd" => vec![arg("cmd", vec!["/C".into(), c])],
            "powershell" => vec![
                powershell_candidate("pwsh", command),
                powershell_candidate("powershell", command),
            ],
            // auto → PowerShell first (pwsh, then Windows PowerShell), cmd as a
            // last-resort fallback if no PowerShell is present.
            _ => vec![
                powershell_candidate("pwsh", command),
                powershell_candidate("powershell", command),
                arg("cmd", vec!["/C".into(), c]),
            ],
        }
    }

    #[cfg(not(windows))]
    {
        match shell {
            "powershell" => vec![powershell_candidate("pwsh", command)],
            "cmd" => vec![
                arg("bash", vec!["-c".into(), c.clone()]),
                arg("sh", vec!["-c".into(), c]),
            ],
            _ => vec![
                arg("bash", vec!["-c".into(), c.clone()]),
                arg("sh", vec!["-c".into(), c]),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn workdir_keeps_an_absolute_path_inside_the_project() {
        use super::workdir_in;
        use std::path::PathBuf;
        assert_eq!(workdir_in("/p/work", "/p/work"), PathBuf::from("/p/work"));
        assert_eq!(workdir_in("/p/work", "/p/work/sub"), PathBuf::from("/p/work/sub"));
        assert_eq!(workdir_in("/p/work", "sub"), PathBuf::from("/p/work/sub"));
        assert_eq!(workdir_in("/p/work", "/etc"), PathBuf::from("/p/work/etc"));
        assert_eq!(workdir_in("/p/work", "/p/work/../x"), PathBuf::from("/p/work/p/work/../x"));
        assert_eq!(workdir_in("/p/work", r"C:\out"), PathBuf::from("/p/work/out"));
        assert_eq!(workdir_in("/p/work", "C:out"), PathBuf::from("/p/work/out"));
        assert_eq!(workdir_in("/p/work", "/C:/out"), PathBuf::from("/p/work/out"));
        assert_eq!(workdir_in("/p/work", r"C:D:\out"), PathBuf::from("/p/work/out"));
    }

    use super::*;

    #[test]
    fn short_output_is_returned_whole_and_long_output_keeps_its_tail() {
        let (kept, file) = spill("hello", "t", Some("shell-t"));
        assert_eq!(kept, "hello");
        assert!(file.is_none());

        let long: String = (0..(MAX_RETURN_CHARS + 500)).map(|i| char::from(b'a' + (i % 26) as u8)).collect();
        let (kept, file) = spill(&long, "t", Some("shell-t"));
        assert_eq!(kept.chars().count(), MAX_RETURN_CHARS);
        assert!(long.ends_with(&kept), "the tail is what survives");
        let path = file.expect("the whole output is parked on disk").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), long);
        let _ = std::fs::remove_file(path);
    }

    /// Two chats' long outputs in one millisecond: the second replaced the first, and one chat read the other's.
    #[test]
    fn two_long_outputs_at_once_are_two_files() {
        let files: Vec<String> = (0..50).map(|i| spill(&format!("{i:>width$}", width = MAX_RETURN_CHARS + 1), "twice", Some("shell-t")).1.unwrap().unwrap()).collect();
        let kept: Vec<String> = files.iter().map(|f| std::fs::read_to_string(f).unwrap().trim().to_string()).collect();
        files.iter().for_each(|f| drop(std::fs::remove_file(f)));
        assert_eq!(kept, (0..50).map(|i| i.to_string()).collect::<Vec<_>>());
    }

    /// With no room to park it, a cut output says it was cut.
    #[test]
    fn an_output_cut_with_no_room_to_keep_it_says_so() {
        let (kept, file) = spill(&"x".repeat(MAX_RETURN_CHARS + 1), "no-such-folder/out", Some("shell-t"));
        assert_eq!(kept.len(), MAX_RETURN_CHARS);
        assert!(file.expect("it was cut").is_err());
    }

    /// The model asked for the whole hour on a broad sympy run whose change
    /// made a test loop, and waited 45 minutes (SWE-bench 16597, 0.23.3).
    #[test]
    fn the_timeout_is_described_as_a_ceiling_a_hang_uses_up() {
        let d = definition().function.parameters["properties"]["timeout"]["description"].to_string();
        assert!(d.contains("hangs") && d.contains("before a whole suite"), "{d}");
    }

    /// The main description carries the default, not only the parameter's.
    #[test]
    fn the_main_description_mentions_the_default_timeout() {
        let d = definition().function.description;
        assert!(d.contains("timeout"), "{d}");
        assert!(d.contains(&DEFAULT_TIMEOUT_SECS.to_string()), "{d}");
    }

    #[test]
    fn timeout_comes_from_the_call_then_the_zone_then_the_default() {
        let cap = MAX_TIMEOUT_SECS;
        assert_eq!(resolve_timeout(None, None, cap), DEFAULT_TIMEOUT_SECS);
        assert_eq!(resolve_timeout(None, Some(30), cap), 30);
        assert_eq!(resolve_timeout(Some(300), Some(30), cap), 300);
        assert_eq!(resolve_timeout(Some(5000), None, cap), MAX_TIMEOUT_SECS);
        assert_eq!(resolve_timeout(Some(5000), Some(900), 600), 900, "a zone set higher keeps its own ceiling");
        assert_eq!(resolve_timeout(Some(0), None, cap), 1);
        // The app setting moves the ceiling; 0 lifts it.
        assert_eq!(resolve_timeout(Some(5000), None, 600), 600);
        assert_eq!(resolve_timeout(Some(30_000), None, 0), 30_000);
        assert_eq!(resolve_timeout(Some(u64::MAX), None, 0), 315_360_000);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_timeout_still_returns_what_was_printed() {
        let args = json!({ "command": "echo before; sleep 5; echo after", "timeout": 1 });
        let v: Value = serde_json::from_str(&run(&args, &Value::Null, None, None).await.unwrap()).unwrap();
        assert_eq!(v["error_kind"], "timeout");
        assert_eq!(v["stdout"], "before\n");
    }

    /// A timeout or Stop ends the command's children too; a finished
    /// command's background job is left alone.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_ended_call_takes_what_it_started_with_it() {
        // Each sleep's duration carries this process's pid, and the pattern ends
        // there, so pgrep/pkill see only this run's sleeps: another checkout
        // running the same test at once (parallel workers) used to kill or hold
        // the shared "sleep 43.5" and fail this one.
        let pid = std::process::id();
        let sleep = |secs: u32| format!("sleep {secs}.{pid}");
        let pattern = |secs: u32| format!("sleep {secs}\\.{pid}( |$)");
        let up = |secs: u32| std::process::Command::new("pgrep").args(["-f", &pattern(secs)]).output().unwrap().status.success();
        // A killed process can take a moment to leave the table.
        let alive = |secs: u32| (0..20).all(|_| up(secs) && { std::thread::sleep(Duration::from_millis(50)); true });
        let args = json!({ "command": format!("{} & {}", sleep(41), sleep(41)), "timeout": 1 });
        run(&args, &Value::Null, None, None).await.unwrap();
        assert!(!alive(41), "timed out");
        let args = json!({ "command": format!("{} & {}", sleep(42), sleep(42)) });
        let _ = tokio::time::timeout(Duration::from_millis(500), run(&args, &Value::Null, None, None)).await;
        assert!(!alive(42), "dropped, as Stop does");
        let args = json!({ "command": format!("nohup {} >/dev/null 2>&1 &", sleep(43)) });
        run(&args, &Value::Null, None, None).await.unwrap();
        assert!(alive(43), "finished: its job keeps running");
        let _ = std::process::Command::new("pkill").args(["-f", &pattern(43)]).status();
    }

    /// Stop drops the call; what it printed is kept for its result (0.23.3),
    /// and only for the chat it ran in, once.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_stopped_call_keeps_its_output() {
        let args = json!({ "command": "echo early; sleep 44.5" });
        let _ = tokio::time::timeout(Duration::from_millis(1500), run(&args, &Value::Null, None, Some("shell-stop-test"))).await;
        let v = take_stopped("shell-stop-test").expect("parked");
        assert_eq!(v["stdout"], "early\n");
        assert!(take_stopped("shell-stop-test").is_none());
        // A call that finishes leaves nothing behind.
        run(&json!({ "command": "echo done" }), &Value::Null, None, Some("shell-done-test")).await.unwrap();
        assert!(take_stopped("shell-done-test").is_none());
    }

    /// A real sandboxed run (macOS): builds, tests and commits work inside the
    /// project; a write to home or another project is refused, and says why.
    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn a_sandboxed_command_writes_only_inside_its_project() {
        if crate::sandbox::nested() {
            return;
        }
        // Under the checkout, so in the home folder: the temp folder is writable on purpose.
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("target/sandbox-test-{}", std::process::id()));
        let (proj, other) = (base.join("proj"), base.join("other"));
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let cfg = json!({ crate::sandbox::ACTIVE_KEY: true });
        let dir = proj.to_str().unwrap();
        let sh = |c: String| { let cfg = cfg.clone(); async move {
            let v: Value = serde_json::from_str(&run(&json!({ "command": c, "timeout": 300 }), &cfg, Some(dir), None).await.unwrap()).unwrap();
            v
        }};
        let ok = sh("echo hi > f.txt && git init -q && git add f.txt && git -c user.name=t -c user.email=t@t commit -qm one && echo done".into()).await;
        assert_eq!(ok["exit_code"], 0, "{ok}");
        assert_eq!(ok["sandbox"], "on");
        assert!(ok.get("sandbox_blocked").is_none(), "{ok}");

        let home_probe = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join(format!(".mz-sandbox-probe-{}", std::process::id()));
        let home = sh(format!("touch '{}'", home_probe.display())).await;
        let landed = home_probe.exists();
        let _ = std::fs::remove_file(&home_probe);
        assert!(!landed, "a write to home got through: {home}");
        assert!(home["sandbox_blocked"].as_str().unwrap().contains("ask the user"), "{home}");
        let elsewhere = sh(format!("touch '{}/x'", other.display())).await;
        assert_ne!(elsewhere["exit_code"], 0, "{elsewhere}");
        assert!(elsewhere["stderr"].as_str().unwrap().contains("Operation not permitted"), "{elsewhere}");

        let has = |p: &str| std::process::Command::new("which").arg(p).output().map(|o| o.status.success()).unwrap_or(false);
        if has("cargo") {
            let b = sh("cargo init -q --name sbxdemo crate1 && cd crate1 && cargo build -q && echo built".into()).await;
            assert_eq!(b["exit_code"], 0, "cargo build under the sandbox: {b}");
        }
        if has("npm") {
            std::fs::write(proj.join("package.json"), r#"{"name":"d","version":"1.0.0","scripts":{"test":"node -e \"require('fs').writeFileSync('t.out','ok')\""}}"#).unwrap();
            let t = sh("npm test --silent".into()).await;
            assert_eq!(t["exit_code"], 0, "npm test under the sandbox: {t}");
            assert!(proj.join("t.out").exists(), "the test wrote in the project");
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The three tools that run commands, against a made-up home (T157): a saved key is refused with a message that says
    /// what to allow, an allowed one is read, and the rest of the home folder still is.
    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn a_sandboxed_command_cannot_read_saved_keys_until_the_user_allows_the_place() {
        if crate::sandbox::nested() {
            return;
        }
        let home = crate::secret_places::test_home();
        let proj = home.join("code/app");
        let dir = proj.to_str().unwrap();
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for (allow, place) in [(json!([]), "~/.aws"), (json!(["~/.aws"]), ""), (json!(["~/.netrc"]), "~/.aws")] {
            let cfg = json!({ crate::sandbox::ACTIVE_KEY: true, crate::secret_places::ALLOW_KEY: allow });
            let key = home.join(".aws/credentials");
            let cat = format!("cat '{}'", key.display());
            let bash = run(&json!({ "command": cat }), &cfg, Some(dir), None).await.unwrap();
            let code = crate::tools::code_exec::run(&json!({ "language": "python", "code": format!("print(open({:?}).read())", key.to_str().unwrap()) }), &cfg, Some(dir)).await.unwrap();
            let term = crate::tools::terminal::start(&json!({ "command": cat, "until": "exit" }), &db, "c", Some(dir), &cfg).await.unwrap();
            for (tool, out) in [("bash", bash), ("execute_code", code), ("terminal_start", term)] {
                let v: Value = serde_json::from_str(&out).unwrap();
                assert_eq!(v["sandbox"], "on", "{tool}: {out}");
                assert_eq!(out.contains("sk-made-up"), place.is_empty(), "{tool} with {allow}: {out}");
                if place.is_empty() {
                    assert!(v.get("sandbox_blocked").is_none(), "{tool}: {out}");
                } else {
                    let why = v["sandbox_blocked"].as_str().unwrap_or_else(|| panic!("{tool}: {out}"));
                    assert!(why.contains("Settings, Runs, Shell sandbox") && why.contains("agents may open") && why.contains("Only they can"), "{why}");
                    assert_eq!((v["sandbox_allow_place"].as_str(), v["sandbox_blocked_path"].as_str()), (Some(place), key.to_str()), "{tool}");
                }
            }
        }
        let cfg = json!({ crate::sandbox::ACTIVE_KEY: true });
        let ok = run(&json!({ "command": format!("cat '{0}/.gitconfig' '{0}/.ssh/config' '{0}/code/app/.env'", home.display()) }), &cfg, Some(dir), None).await.unwrap();
        assert!(ok.contains("finefinefine"), "{ok}");
    }

    /// Off: no sandbox and no note.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_unsandboxed_command_says_nothing_about_it() {
        let v: Value = serde_json::from_str(&run(&json!({ "command": "true" }), &Value::Null, None, None).await.unwrap()).unwrap();
        assert!(v.get("sandbox").is_none(), "{v}");
    }

    /// Output a shell left parked is not given to another tool's stopped call,
    /// and does not wait for the next one (bug sweep 5).
    #[test]
    fn stale_output_never_rides_on_another_tool() {
        let park = || stopped().lock().unwrap().insert("shell-stale-test".into(), json!({ "stdout": "old" }));
        park();
        assert!(take_stopped_for("shell-stale-test", "web_fetch").is_none());
        assert!(take_stopped("shell-stale-test").is_none(), "drained");
        park();
        assert_eq!(take_stopped_for("shell-stale-test", "bash").unwrap()["stdout"], "old");
    }

    /// Output without end used to be held in memory until the time limit, gigabytes of it.
    #[cfg(unix)]
    #[tokio::test]
    async fn endless_output_is_cut_and_says_so() {
        let args = json!({ "command": "yes 0123456789 | head -c 150000000; echo; echo the end" });
        let v: Value = serde_json::from_str(&run(&args, &json!({ crate::tools::outputs::CHATS_KEY: ["shell-t"] }), None, None).await.unwrap()).unwrap();
        let file = v["stdout_file"].as_str().unwrap();
        let (size, text) = (std::fs::metadata(file).unwrap().len(), std::fs::read_to_string(file).unwrap());
        let _ = std::fs::remove_file(file);
        assert!(size <= (MAX_KEPT_BYTES + MAX_KEPT_BYTES / 4) as u64, "{size}");
        assert!(text.starts_with("[earlier output was dropped"), "{}", &text[..80]);
        assert!(v["stdout"].as_str().unwrap().ends_with("the end\n"));
    }
}
