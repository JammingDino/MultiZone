use crate::error::AppResult;
use crate::llm::types::{Tool, ToolFunction};
use serde_json::{json, Value};
use std::process::Stdio;
use tokio::process::Child;
use tokio::time::{timeout, Duration};

pub fn definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "execute_code".into(),
            description:
                "Execute a code snippet in a subprocess with the user's rights (fenced only if the result says sandbox: on). Returns stdout, stderr and exit code. If the result indicates `error_kind: \"environment\"`, the host machine is missing the runtime: don't retry; tell the user."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "language": {
                        "type": "string",
                        "enum": ["python", "node", "bash", "powershell"]
                    },
                    "code": { "type": "string" }
                },
                "required": ["language", "code"]
            }),
        },
    }
}

/// Zone config:
/// {
///   "code_exec": {
///     "timeout_secs": 10,
///     "enabled_languages": ["python", "node"]
///   }
/// }
pub async fn run(args: &Value, zone_config: &Value, project_dir: Option<&str>) -> AppResult<String> {
    let language = args.get("language").and_then(|v| v.as_str()).unwrap_or("");
    let code = args.get("code").and_then(|v| v.as_str()).unwrap_or("");
    let cfg = zone_config.get("code_exec").cloned().unwrap_or(Value::Null);
    let timeout_secs = cfg
        .get("timeout_secs")
        .and_then(|v| v.as_u64())
        .unwrap_or(10);

    if let Some(enabled) = cfg.get("enabled_languages").and_then(|v| v.as_array()) {
        let allowed = enabled
            .iter()
            .any(|v| v.as_str().map(|s| s == language).unwrap_or(false));
        if !allowed {
            return Ok(json!({
                "error": format!("language '{language}' not enabled for this zone"),
                "error_kind": "configuration",
                "hint": "This language is disabled in the zone's tool_config.enabled_languages. Tell the user to enable it if they want this to work."
            })
            .to_string());
        }
    }

    // Candidate executables to try, in order. The first one that spawns wins.
    // Handles common Windows variants (py launcher, python3 vs python) and
    // POSIX variants (python3 vs python).
    let (candidates, prog_args): (&[&str], Vec<&str>) = match language {
        "python" => (
            &["python", "python3", "py"][..],
            vec!["-"],
        ),
        "node" => (&["node", "nodejs"][..], vec!["-"]),
        "bash" => (&["bash"][..], vec!["-s"]),
        "powershell" => (
            &["pwsh", "powershell"][..],
            crate::util::program::POWERSHELL.to_vec(),
        ),
        _ => {
            return Ok(json!({
                "error": format!("unsupported language: {language}"),
                "error_kind": "unsupported_language",
            })
            .to_string());
        }
    };

    // On unless a zone says otherwise (0.24): the console flash is never wanted.
    #[cfg(windows)]
    let headless = cfg
        .get("headless")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    // The shell sandbox (docs/SANDBOX.md): run from the project, writes fenced to it.
    let sandboxed = crate::sandbox::active(zone_config);
    let project = project_dir.map(str::trim).filter(|d| !d.is_empty());
    let profile = match (sandboxed && crate::sandbox::AVAILABLE).then(|| crate::sandbox::profile_for(project, zone_config)).transpose() {
        Ok(p) => p,
        Err(refusal) => return Ok(refusal),
    };

    let mut child: Option<Child> = None;
    let mut used_program: Option<&str> = None;
    let mut last_error: Option<String> = None;
    for candidate in candidates {
        if language == "python" && crate::util::program::store_stand_in(candidate).await {
            last_error = Some("only the Microsoft Store's stand-in for Python is there".into());
            continue;
        }
        // Via util::program so .bat/.cmd shims (pyenv-win, nvm4w and similar
        // version managers) resolve the way they would in a shell.
        let mut cmd = match &profile {
            // sandbox-exec always starts, so a missing runtime is found here instead.
            Some(_) if !on_path(candidate) => {
                last_error = Some("program not found".into());
                continue;
            }
            Some(p) => {
                let mut c = crate::util::program::command("/usr/bin/sandbox-exec");
                c.args(["-p", p.as_str(), candidate]);
                c
            }
            None => crate::util::program::command(candidate),
        };
        if let Some(dir) = project.filter(|d| std::path::Path::new(d).is_dir()) {
            cmd.current_dir(dir);
        }
        crate::util::program::utf8_python(cmd.as_std_mut());
        cmd.env("PYTHONUNBUFFERED", "1"); // into a pipe it holds what it prints until it ends, and that went with it when it was stopped
        cmd.args(&prog_args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Kill the child if dropped (e.g. on timeout) so it doesn't orphan.
            .kill_on_drop(true);
        // Its own process group, so running out of time ends what it started too (see `children::Tree`).
        #[cfg(unix)]
        cmd.process_group(0);
        #[cfg(windows)]
        if headless {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        match cmd.spawn() {
            Ok(c) => {
                child = Some(c);
                used_program = Some(candidate);
                break;
            }
            Err(e) => {
                last_error = Some(e.to_string());
            }
        }
    }

    let Some(mut child) = child else {
        let tried: Vec<&&str> = candidates.iter().collect();
        return Ok(json!({
            "error": format!(
                "No {language} runtime is installed on this machine. Tried: {}. Last error: {}",
                tried
                    .iter()
                    .map(|s| **s)
                    .collect::<Vec<_>>()
                    .join(", "),
                last_error.unwrap_or_else(|| "program not found".into())
            ),
            "error_kind": "environment",
            "language": language,
            "tried_executables": candidates,
            "hint": format!(
                "This is a host-environment problem, not a problem with the code or the request. The user needs to install {language} (or add it to PATH) for this tool to work. Do NOT retry the same call; instead tell the user what's missing and offer to walk through the calculation manually."
            ),
        })
        .to_string());
    };

    let pid = child.id();
    if let Some(stdin) = child.stdin.take() {
        super::shell::feed(stdin, if language == "powershell" { crate::util::program::powershell_script(code) } else { code.into() });
    }

    let mut group = crate::util::children::Tree::of(pid); // after the child, so it goes first
    let (out, out_reader) = super::shell::drain(child.stdout.take());
    let (err, err_reader) = super::shell::drain(child.stderr.take());
    let mut readers = Box::pin(async { tokio::join!(out_reader, err_reader) });

    let result = crate::util::clock::Awake(Duration::from_secs(timeout_secs)).within(async {
        let status = child.wait().await?;
        let _ = (&mut readers).await;
        std::io::Result::Ok(status)
    })
    .await;

    let mut v = match result {
        Some(Ok(status)) => {
            group.finished(); // finished: what it left running is its to keep
            json!({ "exit_code": status.code(), "executable": used_program })
        }
        Some(Err(e)) => return Ok(json!({ "error": e.to_string(), "error_kind": "runtime" }).to_string()),
        None => {
            drop(group); // before the child: with that gone, what it started can't be found on Windows
            let _ = child.kill().await;
            let _ = timeout(Duration::from_millis(500), readers).await;
            json!({
                "error": format!("execution timed out after {timeout_secs}s"),
                "error_kind": "timeout",
                "hint": "It was stopped; what it printed so far is below. Either the snippet is genuinely slow or it deadlocked. Do not retry blindly; consider simplifying or asking the user before re-running."
            })
        }
    };
    let taken = |b: &std::sync::Mutex<Vec<u8>>| String::from_utf8_lossy(&b.lock().unwrap_or_else(|e| e.into_inner())).into_owned();
    super::shell::put_output(&mut v, &taken(&out), &taken(&err), super::outputs::own(zone_config));
    crate::sandbox::annotate(&mut v, sandboxed, project);
    Ok(v.to_string())
}

/// Is `prog` an executable on PATH.
fn on_path(prog: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|d| d.join(prog).is_file()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The description never claims a sandbox it doesn't have (12 Dec decision).
    #[test]
    fn the_description_does_not_claim_a_sandbox() {
        let d = definition().function.description;
        assert!(!d.to_lowercase().replace("not sandboxed", "").contains("sandboxed subprocess"), "{d}");
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn sandboxed_code_runs_in_the_project_and_cannot_write_home() {
        if crate::sandbox::nested() {
            return;
        }
        let proj = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("target/sandbox-code-{}", std::process::id()));
        std::fs::create_dir_all(&proj).unwrap();
        let cfg = json!({ crate::sandbox::ACTIVE_KEY: true });
        let probe = format!("{}/.mz-sandbox-code-{}", std::env::var("HOME").unwrap(), std::process::id());
        let code = format!("echo ok > here.txt && touch '{probe}'");
        let v: Value = serde_json::from_str(&run(&json!({ "language": "bash", "code": code }), &cfg, proj.to_str()).await.unwrap()).unwrap();
        let landed = std::path::Path::new(&probe).exists();
        let _ = std::fs::remove_file(&probe);
        assert!(!landed, "{v}");
        assert!(proj.join("here.txt").exists(), "it runs from the project: {v}");
        assert_eq!(v["sandbox"], "on");
        assert!(v["sandbox_blocked"].is_string(), "{v}");
        let _ = std::fs::remove_dir_all(&proj);
    }

    /// What a snippet started ends with it at the time limit, as with `bash`.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_snippet_that_ran_out_of_time_leaves_nothing_behind() {
        let pid = std::process::id();
        let code = format!("sleep 47.{pid} & sleep 47.{pid}");
        let cfg = json!({ "code_exec": { "timeout_secs": 1 } });
        let v: Value = serde_json::from_str(&run(&json!({ "language": "bash", "code": code }), &cfg, None).await.unwrap()).unwrap();
        assert_eq!(v["error_kind"], "timeout", "{v}");
        let up = || std::process::Command::new("pgrep").args(["-f", &format!("sleep 47\\.{pid}( |$)")]).output().unwrap().status.success();
        let left = (0..20).all(|_| up() && { std::thread::sleep(Duration::from_millis(50)); true });
        let _ = std::process::Command::new("pkill").args(["-f", &format!("sleep 47\\.{pid}( |$)")]).status();
        assert!(!left);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_snippet_that_ran_out_of_time_still_says_what_it_printed() {
        let cfg = json!({ "code_exec": { "timeout_secs": 3 } });
        for (language, code) in [("bash", "echo before; echo oops >&2; sleep 9; echo after"), ("python", "import sys, time\nprint('before')\nprint('oops', file=sys.stderr)\ntime.sleep(9)\nprint('after')")] {
            let v: Value = serde_json::from_str(&run(&json!({ "language": language, "code": code }), &cfg, None).await.unwrap()).unwrap();
            assert_eq!((&v["error_kind"], &v["stdout"], &v["stderr"]), (&json!("timeout"), &json!("before\n"), &json!("oops\n")), "{v}");
        }
    }

    /// A shell reads its script as it runs it: a long one behind a slow command, or one that prints while the rest
    /// is still being sent, was outside the time limit.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_long_script_still_has_a_time_limit() {
        let cfg = json!({ "code_exec": { "timeout_secs": 1 } });
        let filler = "echo 0123456789012345678901234567890123456789\n".repeat(8000);
        let args = json!({ "language": "bash", "code": format!("sleep 5\n{filler}") });
        let slow = run(&args, &cfg, None);
        let v: Value = serde_json::from_str(&timeout(Duration::from_secs(4), slow).await.expect("past its time limit").unwrap()).unwrap();
        assert_eq!(v["error_kind"], "timeout", "{v}");
        let cfg = json!({ "code_exec": { "timeout_secs": 30 } });
        let args = json!({ "language": "bash", "code": filler });
        let chatty = run(&args, &cfg, None);
        let v: Value = serde_json::from_str(&timeout(Duration::from_secs(25), chatty).await.expect("stuck: it prints, and we were still sending").unwrap()).unwrap();
        assert_eq!(v["exit_code"], 0, "{v}");
        assert_eq!(v["truncated"], true, "{v}");
        assert_eq!(v["stdout"].as_str().unwrap().chars().count(), crate::tools::shell::MAX_RETURN_CHARS);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn unsandboxed_code_runs_in_project_dir_and_spills_long_output() {
        let dir = tempfile::tempdir().unwrap();
        let v: Value = serde_json::from_str(
            &run(&json!({ "language": "bash", "code": "pwd" }), &Value::Null, dir.path().to_str()).await.unwrap(),
        )
        .unwrap();
        let got = std::fs::canonicalize(v["stdout"].as_str().unwrap().trim()).unwrap();
        let want = std::fs::canonicalize(dir.path()).unwrap();
        assert_eq!(got, want, "{v}");
        let cfg = json!({ "code_exec": { "timeout_secs": 30 }, crate::tools::outputs::CHATS_KEY: ["code-exec-t"] });
        let filler = "echo 0123456789012345678901234567890123456789\n".repeat(1000);
        let long: Value = serde_json::from_str(&run(&json!({ "language": "bash", "code": filler }), &cfg, None).await.unwrap()).unwrap();
        assert_eq!(long["truncated"], true, "{long}");
        let file = long["stdout_file"].as_str().expect("full output spilled to file");
        assert!(std::fs::read_to_string(file).unwrap().lines().count() == 1000);
        let _ = std::fs::remove_file(file);
    }
}
