//! The shell sandbox (computer use, phase 1; docs/SANDBOX.md).
//!
//! On macOS an agent's `bash` and `execute_code` commands run under
//! `sandbox-exec` with a Seatbelt profile: they read anything and use the
//! network, but write only inside the project, the chat's granted folders, the
//! temp folder and the tool caches a build needs. Children inherit it, so a
//! build's compiler stays inside too. Other systems have no sandbox yet: the
//! command runs as before and its result says so, never that it was fenced.
//!
//! Whether a run is sandboxed: the run's own switch (`sandbox` on an API send),
//! else the zone's `shell_sandbox`, else the app's `shellSandbox`. Both take
//! `unattended` (the default: on for scheduled runs, compete and their
//! sub-agents, off in ordinary chats), `always` or `off`.

use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Can this build fence a command at all.
pub const AVAILABLE: bool = cfg!(target_os = "macos");

/// The key `inject_global_tool_config` writes the turn's decision under.
pub const ACTIVE_KEY: &str = "shell_sandbox_active";

/// What a turn brings to the decision besides the settings.
#[derive(Debug, Clone, Copy, Default)]
pub struct Run {
    /// The run's own switch, which beats every setting.
    pub explicit: Option<bool>,
    /// Nobody is watching: a scheduled run, compete, or a sub-agent of one.
    pub unattended: bool,
}

/// The run's switch, else the zone's mode, else the app's.
pub fn decide(zone_mode: Option<&str>, app_mode: Option<&str>, run: Run) -> bool {
    if let Some(on) = run.explicit {
        return on;
    }
    match zone_mode.or(app_mode).unwrap_or("unattended") {
        "always" => true,
        "off" => false,
        _ => run.unattended,
    }
}

/// Each chat's latest decision, so a sub-agent, a consult or a usage-limit
/// continue follows the turn it belongs to. In memory: after a restart they
/// fall back to the settings.
fn last() -> &'static Mutex<HashMap<String, bool>> {
    static LAST: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    LAST.get_or_init(Default::default)
}

pub fn record(chat_id: &str, on: bool) {
    last().lock().unwrap_or_else(|e| e.into_inner()).insert(chat_id.to_string(), on);
}

pub fn last_for(chat_id: &str) -> Option<bool> {
    last().lock().unwrap_or_else(|e| e.into_inner()).get(chat_id).copied()
}

/// Whether a sub-agent's turn counts as unattended: a compete candidate or
/// reviewer always does; any other follows the sandbox of the chat that started it.
pub async fn inherited(db: &SqlitePool, chat_id: &str) -> bool {
    let row: Option<(Option<String>, Option<String>)> =
        sqlx::query_as("SELECT work_dir, parent_chat_id FROM chats WHERE id = ?1")
            .bind(chat_id)
            .fetch_optional(db)
            .await
            .ok()
            .flatten();
    match row {
        Some((Some(_), _)) => true,
        Some((None, Some(parent))) => last_for(&parent).unwrap_or(false),
        _ => false,
    }
}

/// The folders a sandboxed command may write in. Canonical, because Seatbelt
/// matches real paths (`/tmp` is `/private/tmp`).
pub fn writable_roots(project: Option<&Path>, granted: &[String], home: &Path, temp: &Path) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(p) = project {
        roots.push(p.to_path_buf());
        roots.extend(git_dirs(p));
    }
    roots.extend(granted.iter().map(PathBuf::from));
    // The per-user temp folder's parent holds its cache (`C`) too.
    roots.push(temp.parent().unwrap_or(temp).to_path_buf());
    roots.push("/private/tmp".into());
    roots.push("/dev".into());
    for c in CACHES {
        roots.push(home.join(c));
    }
    // A toolchain moved somewhere else keeps working.
    for var in ["CARGO_HOME", "RUSTUP_HOME", "npm_config_cache", "XDG_CACHE_HOME", "GRADLE_USER_HOME"] {
        if let Some(v) = std::env::var_os(var).filter(|v| !v.is_empty()) {
            roots.push(v.into());
        }
    }
    let mut out: Vec<PathBuf> = Vec::new();
    for r in roots {
        let r = std::fs::canonicalize(&r).unwrap_or(r);
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out
}

/// Tool caches under the home folder a build writes to.
const CACHES: &[&str] = &[
    ".cargo", ".rustup", ".npm", ".node-gyp", ".cache", ".yarn", ".pnpm-store", ".bun",
    ".gradle", ".m2", "go/pkg", "Library/Caches", "Library/pnpm",
];

/// A git worktree keeps its index and objects in the main repository's
/// `.git`, which `git commit` must write.
fn git_dirs(project: &Path) -> Vec<PathBuf> {
    let Ok(text) = std::fs::read_to_string(project.join(".git")) else { return vec![] };
    let Some(dir) = text.trim().strip_prefix("gitdir:").map(|d| project.join(d.trim())) else { return vec![] };
    let mut dirs = vec![dir.clone()];
    if let Ok(common) = std::fs::read_to_string(dir.join("commondir")) {
        dirs.push(dir.join(common.trim()));
    }
    dirs
}

/// A Seatbelt string literal.
fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Allow everything but writing outside `roots`.
pub fn profile(roots: &[PathBuf]) -> String {
    let mut p = String::from("(version 1)\n(allow default)\n(deny file-write*)\n(allow file-write*\n");
    for r in roots {
        p.push_str(&format!("  (subpath {})\n", quote(&r.to_string_lossy())));
    }
    p.push_str(")\n");
    p
}

/// The profile for a command run from `project` in a turn with this config.
pub fn profile_for(project: Option<&str>, zone_config: &Value) -> String {
    let granted: Vec<String> = zone_config
        .pointer("/file_system/granted_roots")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/var/empty"));
    profile(&writable_roots(project.map(Path::new), &granted, &home, &std::env::temp_dir()))
}

/// Is this turn's shell to be sandboxed (the decision `inject_global_tool_config` wrote).
pub fn active(zone_config: &Value) -> bool {
    zone_config.get(ACTIVE_KEY).and_then(Value::as_bool).unwrap_or(false)
}

/// `prog args…` as run under the profile.
pub fn wrap(prog: &str, args: &[String], profile: &str) -> (String, Vec<String>) {
    let mut a = vec!["-p".to_string(), profile.to_string(), prog.to_string()];
    a.extend(args.iter().cloned());
    ("/usr/bin/sandbox-exec".to_string(), a)
}

/// Tell the model, and the tool card, how the command ran.
pub fn annotate(v: &mut Value, wanted: bool, project: Option<&str>) {
    if !wanted {
        return;
    }
    if !AVAILABLE {
        v["sandbox"] = json!("unavailable");
        v["sandbox_note"] = json!(
            "The shell sandbox is not available on this OS yet: this command ran with the user's normal rights, unsandboxed."
        );
        return;
    }
    v["sandbox"] = json!("on");
    // Whatever the exit code: a script's last line can succeed after a refused write.
    let out = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").contains("Operation not permitted");
    if out("stderr") || out("stdout") {
        let place = project.map(|p| format!(" ({p})")).unwrap_or_default();
        v["sandbox_blocked"] = json!(format!(
            "Blocked by the shell sandbox: \"Operation not permitted\" above is a write outside the folders \
             this command may write to. It may write only inside the project folder{place}, folders added to \
             this chat, the temp folder and tool caches (~/.cargo, ~/.npm, ~/.cache, ~/Library/Caches and \
             similar); it can read anywhere and use the network. Do not try to get round it. If the write is \
             needed, ask the user to add that folder to this chat (drop it on the chat, or Add folder), or to \
             turn the shell sandbox off for this zone (zone settings, Behaviour) or in Settings, Chat."
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_run_beats_the_zone_and_the_zone_beats_the_app() {
        let watched = Run::default();
        let unattended = Run { unattended: true, ..Default::default() };
        assert!(!decide(None, None, watched), "ordinary chats are off by default");
        assert!(decide(None, None, unattended), "unattended runs are on by default");
        assert!(decide(Some("always"), Some("off"), watched));
        assert!(!decide(Some("off"), Some("always"), unattended));
        assert!(decide(None, Some("always"), watched));
        assert!(!decide(Some("always"), None, Run { explicit: Some(false), unattended: true }));
        assert!(decide(Some("off"), None, Run { explicit: Some(true), unattended: false }));
    }

    #[test]
    fn the_profile_allows_the_project_and_caches_but_not_home() {
        let home = Path::new("/Users/someone");
        let roots = writable_roots(Some(Path::new("/Users/someone/code/app")), &[], home, Path::new("/var/folders/ab/xyz/T"));
        let p = profile(&roots);
        assert!(p.contains("(deny file-write*)"), "{p}");
        assert!(p.contains("(subpath \"/Users/someone/code/app\")"), "{p}");
        assert!(p.contains("(subpath \"/Users/someone/.cargo\")"), "{p}");
        assert!(p.contains("(subpath \"/var/folders/ab/xyz\")") || p.contains("/private/var/folders/ab/xyz"), "{p}");
        assert!(!p.contains("(subpath \"/Users/someone\")"), "home itself is not writable: {p}");
        assert!(p.contains("(allow default)"), "reads and the network stay on: {p}");
    }

    #[test]
    fn paths_are_escaped() {
        let roots = vec![PathBuf::from("/tmp/a \"b\" \\c")];
        let p = profile(&roots);
        assert!(p.contains(r#"(subpath "/tmp/a \"b\" \\c")"#), "{p}");
    }

    #[test]
    fn granted_folders_are_writable() {
        let cfg = json!({ "file_system": { "granted_roots": ["/Users/someone/elsewhere"] } });
        assert!(profile_for(Some("/Users/someone/code"), &cfg).contains("/Users/someone/elsewhere"));
    }

    #[test]
    fn a_worktree_can_commit_to_its_main_repository() {
        let base = std::env::temp_dir().join(format!("mz-sbx-wt-{}", std::process::id()));
        let wt = base.join("wt");
        let gitdir = base.join("main/.git/worktrees/wt");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::create_dir_all(&gitdir).unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
        std::fs::write(gitdir.join("commondir"), "../..\n").unwrap();
        let roots = writable_roots(Some(&wt), &[], Path::new("/nowhere"), Path::new("/nowhere/T"));
        let common = std::fs::canonicalize(base.join("main/.git")).unwrap();
        assert!(roots.contains(&common), "{roots:?}");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_blocked_write_says_why_and_how_to_allow_it() {
        let mut v = json!({ "exit_code": 1, "stderr": "touch: /Users/x/f: Operation not permitted\n", "stdout": "" });
        annotate(&mut v, true, Some("/Users/x/app"));
        if AVAILABLE {
            assert_eq!(v["sandbox"], "on");
            let why = v["sandbox_blocked"].as_str().unwrap();
            assert!(why.contains("/Users/x/app") && why.contains("ask the user"), "{why}");
        } else {
            assert_eq!(v["sandbox"], "unavailable");
            assert!(v.get("sandbox_blocked").is_none());
        }
        let mut later = json!({ "exit_code": 0, "stderr": "touch: /x: Operation not permitted\n", "stdout": "ran" });
        annotate(&mut later, true, None);
        assert_eq!(later.get("sandbox_blocked").is_some(), AVAILABLE, "a refused write is named even when the script ends well");
        let mut quiet = json!({ "exit_code": 0, "stdout": "ok" });
        annotate(&mut quiet, false, None);
        assert!(quiet.get("sandbox").is_none(), "an unsandboxed run says nothing");
    }
}
