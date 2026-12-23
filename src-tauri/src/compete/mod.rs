//! Compete mode (0.23.3, BR): N candidates fix one issue in copies of the
//! project, each on its own diagnosis; a deterministic verifier runs the
//! lead's test command in every copy and ranks them; the lead picks one.
//!
//! This file is the engine (the run itself, its tool and its table are in `run`): making the copies, diffing them, running and
//! reading tests, cross-checking repro tests and ranking. No model calls.
//!
//! A copy is an APFS clone where the filesystem has one (`cp -c`: instant,
//! and it carries `.venv`, `node_modules` and uncommitted work), else a
//! detached `git worktree` with the dirty diff and untracked files laid on
//! top, else a plain copy. Its starting state is recorded as a git tree in a
//! private index, so a candidate's change is `git diff` of two trees and its
//! own git use (commits, stashes) never moves the base.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AppError, AppResult};

pub(crate) mod programs;
pub mod run;

/// One candidate's copy of the project.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Copy {
    pub dir: PathBuf,
    /// "clone" | "worktree" | "copy"
    pub method: String,
    /// The git tree of the copy as made: what a candidate's diff is against.
    pub base: String,
    /// The repository a worktree belongs to, to remove it from.
    #[serde(default)]
    worktree_of: Option<PathBuf>,
}

async fn run(dir: &Path, prog: &str, args: &[&str], env: &[(&str, &str)]) -> AppResult<String> {
    let out = crate::util::program::quiet(prog)
        .args(args)
        .current_dir(dir)
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|e| AppError::Other(format!("{prog}: {e}")))?;
    if !out.status.success() {
        return Err(AppError::Other(format!(
            "{prog} {}: {}",
            args[programs::settings_end(args)..].join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// [`programs::look`], off the async threads.
pub(crate) async fn look(dir: &Path, args: &[&str]) -> AppResult<programs::Off> {
    let (dir, args) = (dir.to_path_buf(), args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
    tokio::task::spawn_blocking(move || programs::look(&dir, &args.iter().map(String::as_str).collect::<Vec<_>>())).await.map_err(|e| AppError::Other(e.to_string()))?.map_err(AppError::Invalid)
}

/// A git call the app makes itself. It isn't sandboxed, and agents can write a repository's config and hooks: nothing they left there
/// runs ([`programs`]), nor do the user's own hooks for the app's bookkeeping.
pub(crate) async fn git(dir: &Path, args: &[&str]) -> AppResult<String> {
    let off = look(dir, args).await?;
    run_git(dir, &off, args, true, &[]).await
}

async fn run_git(dir: &Path, off: &programs::Off, args: &[&str], keeps: bool, env: &[(&str, &str)]) -> AppResult<String> {
    let all = off.args(args, keeps);
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    run(dir, "git", &all, env).await.map_err(|e| off.explain(&e.to_string()).unwrap_or(e))
}

/// `git worktree add` in two calls: a setting that holds only in the new folder (`includeIf`) is seen before its files are written.
pub(crate) async fn add_worktree(repo: &Path, dir: &Path, args: &[&str]) -> AppResult<()> {
    git(repo, &[&["worktree", "add", "--no-checkout", "-q"], args].concat()).await?;
    if let Err(e) = git(dir, &["reset", "-q", "--hard"]).await {
        let _ = git(repo, &["worktree", "remove", "--force", &dir.to_string_lossy()]).await;
        return Err(e);
    }
    Ok(())
}

/// The copy's own index, so recording a tree never touches the index a
/// candidate (or, for a worktree, the real repository) uses.
async fn index_env(dir: &Path) -> AppResult<String> {
    let p = git(dir, &["rev-parse", "--git-path", "compete-index"]).await?;
    let p = PathBuf::from(p.trim());
    Ok(if p.is_absolute() { p } else { dir.join(p) }.to_string_lossy().into_owned())
}

/// What running tests leaves behind, kept out of a diff even where the
/// project doesn't ignore it.
const ARTEFACTS: [&str; 4] = [":(exclude,glob)**/__pycache__/**", ":(exclude,glob)**/*.pyc", ":(exclude,glob)**/.pytest_cache/**", ":(exclude,glob)**/.compete-*.patch"];

/// Every file git would track in `dir` (ignored ones left out), as a tree.
pub(crate) async fn snapshot(dir: &Path) -> AppResult<String> {
    let index = index_env(dir).await?;
    let env = [("GIT_INDEX_FILE", index.as_str())];
    // One at a time per copy: two reads at once (two windows, a refresh after Apply) fight over git's index.lock.
    static TURNS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>>> = std::sync::LazyLock::new(Default::default);
    let turn = TURNS.lock().unwrap_or_else(|e| e.into_inner()).entry(index.clone()).or_default().clone();
    let _turn = turn.lock().await;
    // With the turn ours no live call holds this private index's lock: one left there is from a killed app.
    let _ = std::fs::remove_file(format!("{index}.lock"));
    let add = [&["add", "-A", "--", "."][..], &ARTEFACTS].concat();
    let off = look(dir, &add).await?;
    run_git(dir, &off, &add, false, &env).await?;
    Ok(run_git(dir, &off, &["write-tree"], false, &env).await?.trim().to_string())
}

/// Is `dir` the top of a repository? Both as the system names them: git on Windows says `C:/x`, which is `\\?\C:\x` there.
pub(crate) async fn is_repo(dir: &Path) -> bool {
    let Ok(top) = git(dir, &["rev-parse", "--show-toplevel"]).await else { return false };
    matches!((Path::new(top.trim()).canonicalize(), dir.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// `cp -R` for Windows, which has no `cp`.
/// shortcut: links are left out, follow or remake them if a project without git needs them.
#[cfg(any(windows, test))]
fn copy_folder(src: &Path, dest: &Path) -> std::io::Result<()> {
    std::fs::create_dir(dest)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let (kind, to) = (e.file_type()?, dest.join(e.file_name()));
        if kind.is_dir() {
            copy_folder(&e.path(), &to)?;
        } else if kind.is_file() {
            std::fs::copy(e.path(), to)?;
        }
    }
    Ok(())
}

/// Copy `src` (a project folder) to `dest`, which must not exist yet.
pub async fn isolate(src: &Path, dest: &Path) -> AppResult<Copy> {
    isolate_with(src, dest, cfg!(target_os = "macos")).await
}

async fn isolate_with(src: &Path, dest: &Path, try_clone: bool) -> AppResult<Copy> {
    if dest.exists() {
        return Err(AppError::Invalid(format!("{} already exists", dest.display())));
    }
    if let Some(why) = crate::own_data::refuse_tree(src).or_else(|| crate::key_guard::copy_refused(src)) {
        return Err(AppError::Invalid(why));
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let (s, d) = (src.to_string_lossy().into_owned(), dest.to_string_lossy().into_owned());
    let mut worktree_of = None;
    let method = if try_clone && run(Path::new("/"), "cp", &["-c", "-R", &s, &d], &[]).await.is_ok() {
        "clone"
    } else {
        let _ = std::fs::remove_dir_all(dest); // a clone that failed part-way
        // A worktree needs a commit to stand on: a repository without one is copied as it is.
        if is_repo(src).await && git(src, &["rev-parse", "-q", "--verify", "HEAD"]).await.is_ok() {
            add_worktree(src, dest, &["--detach", &d, "HEAD"]).await?;
            worktree_of = Some(src.to_path_buf());
            // The work not yet committed comes along: the tracked changes, then the untracked files.
            let dirty = git(src, &["diff", "HEAD", "--binary"]).await?;
            if !dirty.trim().is_empty() {
                let patch = dest.join(".compete-dirty.patch");
                std::fs::write(&patch, dirty)?;
                let applied = git(dest, &["apply", "--binary", "--whitespace=nowarn", ".compete-dirty.patch"]).await;
                let _ = std::fs::remove_file(&patch);
                applied?;
            }
            let untracked = git(src, &["ls-files", "--others", "--exclude-standard", "-z"]).await?;
            for rel in untracked.split('\0').filter(|r| !r.is_empty()) {
                let to = dest.join(rel);
                if let Some(p) = to.parent() {
                    std::fs::create_dir_all(p)?;
                }
                if crate::own_data::refuse(&src.join(rel)).is_none() && !crate::key_guard::shut(&src.join(rel)) {
                    std::fs::copy(src.join(rel), to)?;
                }
            }
            "worktree"
        } else {
            #[cfg(windows)]
            {
                let (src, dest) = (src.to_path_buf(), dest.to_path_buf());
                tokio::task::spawn_blocking(move || copy_folder(&src, &dest)).await.map_err(|e| AppError::Other(e.to_string()))??;
            }
            #[cfg(not(windows))]
            run(Path::new("/"), "cp", &["-R", &s, &d], &[]).await?;
            "copy"
        }
    };
    // A clone of a linked worktree (or a submodule) copies only its `.git` file, which points at the
    // original's git dir: a candidate's commit would move the user's branch, and every copy would share
    // one index. Give the copy a worktree of its own, at the same HEAD, keeping the cloned files.
    if method == "clone" && dest.join(".git").is_file() {
        let tmp = dest.with_extension("wt");
        git(src, &["worktree", "add", "--detach", "--no-checkout", "-q", &tmp.to_string_lossy(), "HEAD"]).await?;
        std::fs::remove_file(dest.join(".git"))?;
        std::fs::rename(tmp.join(".git"), dest.join(".git"))?;
        std::fs::remove_dir(&tmp)?;
        git(dest, &["worktree", "repair"]).await?;
        git(dest, &["reset", "-q"]).await?;
        worktree_of = Some(src.to_path_buf());
    }
    if !is_repo(dest).await {
        git(dest, &["init", "-q"]).await?;
        // Git for Windows makes every line end CRLF: files that aren't in git go back as they were written.
        git(dest, &["config", "core.autocrlf", "false"]).await?;
    }
    let base = snapshot(dest).await?;
    Ok(Copy { dir: dest.to_path_buf(), method: method.into(), base, worktree_of })
}

/// What the candidate changed in its copy, as a patch `git apply` takes.
pub async fn diff(copy: &Copy) -> AppResult<String> {
    Ok(diff_now(copy).await?.0)
}

/// [`diff`], and the tree it reads: the copy as it was at that moment.
pub async fn diff_now(copy: &Copy) -> AppResult<(String, String)> {
    let now = snapshot(&copy.dir).await?;
    // No rename detection, and names as they are: every path the patch touches is named, for the checkpoints that cover applying it.
    Ok((git(&copy.dir, &["-c", "core.quotepath=off", "diff", "--binary", "--no-renames", &copy.base, &now]).await?, now))
}

/// `+added -removed` and the files a patch touches.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffStat {
    pub files: Vec<String>,
    pub added: usize,
    pub removed: usize,
}

pub fn diff_stat(patch: &str) -> DiffStat {
    let mut s = DiffStat::default();
    for line in patch.lines() {
        if let Some(rest) = line.strip_prefix("diff --git a/") {
            if let Some((_, b)) = rest.split_once(" b/") {
                s.files.push(b.to_string());
            }
        } else if line.starts_with('+') && !line.starts_with("+++") {
            s.added += 1;
        } else if line.starts_with('-') && !line.starts_with("---") {
            s.removed += 1;
        }
    }
    s
}

/// The part of `patch` that touches `paths` (a candidate's repro test files).
pub fn only_files(patch: &str, paths: &[String]) -> String {
    let mut out = String::new();
    let mut keep = false;
    for chunk in patch.split_inclusive('\n') {
        if let Some(rest) = chunk.strip_prefix("diff --git a/") {
            keep = rest.split_once(" b/").is_some_and(|(_, b)| paths.iter().any(|p| p == b.trim_end()));
        }
        if keep {
            out.push_str(chunk);
        }
    }
    out
}

/// Remove a copy: the folder, and a worktree's entry in its repository.
pub async fn remove(copy: &Copy) {
    if let Some(repo) = &copy.worktree_of {
        let _ = git(repo, &["worktree", "remove", "--force", &copy.dir.to_string_lossy()]).await;
    }
    let _ = std::fs::remove_dir_all(&copy.dir);
    if let Some(repo) = &copy.worktree_of {
        let _ = git(repo, &["worktree", "prune"]).await;
    }
}

/// One run of a test command.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestRun {
    /// None when it was stopped at the time limit.
    pub exit_code: Option<i32>,
    /// The tests the output names as failing or erroring.
    pub failing: BTreeSet<String>,
    /// The output's last lines, for the lead to read.
    pub tail: String,
}

impl TestRun {
    pub fn passed(&self) -> bool {
        self.exit_code == Some(0) && self.failing.is_empty()
    }
}

/// Run `command` in `dir` through the shell, killed (with what it started)
/// at `limit`. Sandboxed as a run with this config is (`sandbox::own_run`): it runs code agents wrote.
pub async fn run_tests(dir: &Path, command: &str, limit: Duration, zone_config: &Value) -> TestRun {
    let sh = if cfg!(windows) { ("cmd", ["/C", command]) } else { ("sh", ["-c", command]) };
    let (mut prog, mut args) = (sh.0.to_string(), sh.1.map(String::from).to_vec());
    if crate::sandbox::active(zone_config) && crate::sandbox::AVAILABLE {
        match crate::sandbox::profile_for(Some(&dir.to_string_lossy()), zone_config) {
            Ok(profile) => (prog, args) = crate::sandbox::wrap(&prog, &args, &profile),
            Err(why) => return TestRun { exit_code: Some(-1), tail: why, ..Default::default() },
        }
    }
    let mut cmd = crate::util::program::quiet(&prog);
    crate::util::program::shell_args(cmd.as_std_mut(), &prog, &args);
    cmd.current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);
    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return TestRun { exit_code: Some(-1), tail: format!("could not start: {e}"), ..Default::default() },
    };
    let pid = child.id();
    #[cfg(unix)]
    crate::util::children::track(pid);
    let output = std::pin::pin!(child.wait_with_output());
    let mut tree = crate::util::children::Tree(pid);
    match tokio::time::timeout(limit, output).await {
        Ok(Ok(out)) => {
            tree.0 = None;
            let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            let code = out.status.code().unwrap_or(-1);
            let mut said = tail(&text, 40);
            // What the sandbox kept from a failed run is no fault in the code: said first, as a long tail is cut at the end.
            if code != 0 && crate::sandbox::active(zone_config) {
                let mut v = serde_json::json!({ "output": text });
                crate::sandbox::annotate(&mut v, true, Some(&dir.to_string_lossy()));
                if let Some(why) = v["sandbox_blocked"].as_str() {
                    said = format!("{why}\n\n{said}");
                }
            }
            TestRun { exit_code: Some(code), failing: failing_tests(&text), tail: said }
        }
        Ok(Err(e)) => TestRun { exit_code: Some(-1), tail: e.to_string(), ..Default::default() },
        Err(_) => TestRun { exit_code: None, tail: format!("stopped after {} s", limit.as_secs()), ..Default::default() },
    }
}

fn tail(text: &str, lines: usize) -> String {
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

/// The failing tests a runner's output names: pytest, unittest and Django,
/// cargo, Go, and jest/vitest. Unknown output names none, and the exit code
/// decides.
pub fn failing_tests(output: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for line in output.lines() {
        let l = line.trim();
        // pytest's short summary: "FAILED tests/t.py::test_x - AssertionError"
        if let Some(rest) = l.strip_prefix("FAILED ").or_else(|| l.strip_prefix("ERROR ")) {
            if let Some(id) = rest.split(" - ").next().filter(|id| id.contains("::")) {
                out.insert(id.trim().to_string());
                continue;
            }
        }
        // unittest / Django: "FAIL: test_x (app.tests.Case)" or "(app.tests.Case.test_x)"
        if let Some(rest) = l.strip_prefix("FAIL: ").or_else(|| l.strip_prefix("ERROR: ")) {
            out.insert(rest.trim().to_string());
            continue;
        }
        // cargo: "test m::t ... FAILED"
        if let Some(name) = l.strip_prefix("test ").and_then(|r| r.strip_suffix(" ... FAILED")) {
            out.insert(name.to_string());
            continue;
        }
        // go: "--- FAIL: TestX (0.00s)"
        if let Some(rest) = l.strip_prefix("--- FAIL: ") {
            out.insert(rest.split(" (").next().unwrap_or(rest).to_string());
            continue;
        }
        // jest / vitest: "✕ adds (3 ms)" / "× adds"
        if let Some(rest) = l.strip_prefix("✕ ").or_else(|| l.strip_prefix("× ")) {
            out.insert(rest.rsplit_once(" (").map_or(rest, |(n, _)| n).to_string());
        }
    }
    out
}

/// A candidate's result against the baseline (the command run in an untouched copy).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    /// Tests failing now that did not fail before; a command that newly fails
    /// without naming a test is "the test command (exit N)".
    pub regressions: Vec<String>,
    /// Tests failing before that pass now.
    pub fixed: Vec<String>,
    pub passed: bool,
}

pub fn verdict(baseline: &TestRun, run: &TestRun) -> Verdict {
    let mut regressions: Vec<String> = run.failing.difference(&baseline.failing).cloned().collect();
    if regressions.is_empty() && run.failing.is_empty() && !run.passed() && baseline.exit_code == Some(0) {
        regressions.push(match run.exit_code {
            Some(c) => format!("the test command (exit {c})"),
            None => "the test command (stopped at the time limit)".into(),
        });
    }
    Verdict { regressions, fixed: baseline.failing.difference(&run.failing).cloned().collect(), passed: run.passed() }
}

/// What a candidate's repro test does against each copy: its patch (only the
/// test files) is laid on the copy, the command run, and the patch taken off.
pub async fn cross_check(copy: &Copy, test_patch: &str, command: &str, limit: Duration, zone_config: &Value) -> AppResult<bool> {
    if test_patch.trim().is_empty() {
        return Ok(false);
    }
    let file = copy.dir.join(".compete-repro.patch");
    std::fs::write(&file, test_patch)?;
    let name = ".compete-repro.patch";
    // The candidate's own copy already has its test: run it as it is.
    let laid = git(&copy.dir, &["apply", "--binary", "--whitespace=nowarn", name]).await.is_ok();
    let run = run_tests(&copy.dir, command, limit, zone_config).await;
    if laid {
        git(&copy.dir, &["apply", "-R", "--binary", "--whitespace=nowarn", name]).await?;
    }
    let _ = std::fs::remove_file(&file);
    Ok(run.passed())
}

/// What ranking reads of one candidate.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Score {
    pub regressions: usize,
    /// Repro tests (every candidate's) this candidate's code passes.
    pub cross_passed: usize,
    pub own_repro_passed: bool,
    /// Lines added plus removed.
    pub diff_lines: usize,
    /// No diff at all: never picked over one that changed something.
    pub empty: bool,
}

/// Indices of `scores`, best first: something changed, no regressions, the most
/// cross repro tests passed, its own repro passing, the smaller diff.
pub fn rank(scores: &[Score]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..scores.len()).collect();
    order.sort_by_key(|&i| {
        let s = &scores[i];
        (s.empty, s.regressions > 0, std::cmp::Reverse(s.cross_passed), !s.own_repro_passed, s.diff_lines, i)
    });
    order
}

#[cfg(test)]
mod tests {
    use super::programs::{no_hooks, own_program};
    use super::*;
    use crate::util::program::sh;

    /// A repo with one commit, an uncommitted change, an untracked file and an ignored one.
    fn repo() -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        sh(
            t.path(),
            "git init -q && git config core.autocrlf false && git config user.email t@t && git config user.name t && \
             printf 'def add(a, b):\\n    return a - b\\n' > calc.py && printf 'venv/\\n' > .gitignore && \
             git add -A && git commit -qm init && \
             printf '# note\\n' >> calc.py && printf 'scratch\\n' > notes.txt && mkdir venv && printf 'lib\\n' > venv/lib.py",
        );
        t
    }

    #[tokio::test]
    async fn snapshots_of_one_copy_at_once_all_succeed() {
        let t = repo();
        let all = futures_util::future::join_all((0..8).map(|_| snapshot(t.path()))).await;
        let trees: Vec<String> = all.into_iter().map(|r| r.unwrap()).collect();
        assert!(trees.windows(2).all(|w| w[0] == w[1]));
    }

    #[tokio::test]
    async fn a_lock_left_by_a_killed_app_does_not_block_the_next_snapshot() {
        let t = repo();
        let before = snapshot(t.path()).await.unwrap();
        std::fs::write(format!("{}.lock", index_env(t.path()).await.unwrap()), "").unwrap();
        std::fs::write(t.path().join(".git/index.lock"), "").unwrap();
        assert_eq!(snapshot(t.path()).await.unwrap(), before);
        assert!(t.path().join(".git/index.lock").exists(), "the repository's own lock is not ours to remove");
    }

    async fn check_copy(src: &Path, copy: &Copy) {
        // Uncommitted and untracked work came along; the base is that state, so the diff starts empty.
        assert!(std::fs::read_to_string(copy.dir.join("calc.py")).unwrap().ends_with("# note\n"));
        assert_eq!(std::fs::read_to_string(copy.dir.join("notes.txt")).unwrap(), "scratch\n");
        assert_eq!(diff(copy).await.unwrap(), "");
        // A fix and a new test in the copy are its diff; the real tree is untouched.
        sh(&copy.dir, "sed -i.bak 's/a - b/a + b/' calc.py && rm calc.py.bak && printf 'from calc import add\\nassert add(2, 2) == 4\\n' > test_add.py");
        let patch = diff(copy).await.unwrap();
        let stat = diff_stat(&patch);
        assert_eq!(stat.files, ["calc.py", "test_add.py"]);
        assert_eq!((stat.added, stat.removed), (3, 1));
        assert!(std::fs::read_to_string(src.join("calc.py")).unwrap().contains("a - b"));
        // Its own commit doesn't move the base.
        sh(&copy.dir, "git -c user.email=t@t -c user.name=t commit -qam fix || true");
        assert_eq!(diff_stat(&diff(copy).await.unwrap()).files.len(), 2);
        // The patch applies to the real tree.
        std::fs::write(src.join("w.patch"), &patch).unwrap();
        sh(src, "git apply --binary w.patch && rm w.patch");
        assert!(std::fs::read_to_string(src.join("calc.py")).unwrap().contains("a + b"));
        sh(src, "git checkout -q calc.py && rm test_add.py && printf '# note\\n' >> calc.py");
    }

    #[tokio::test]
    async fn a_copy_carries_uncommitted_work_and_its_diff_is_the_candidates_alone() {
        let src = repo();
        let root = tempfile::tempdir().unwrap();
        let copy = isolate(src.path(), &root.path().join("1")).await.unwrap();
        if cfg!(target_os = "macos") {
            assert_eq!(copy.method, "clone");
            assert!(copy.dir.join("venv/lib.py").exists(), "a clone carries ignored folders too");
        }
        check_copy(src.path(), &copy).await;
        remove(&copy).await;
        assert!(!copy.dir.exists());
    }

    #[tokio::test]
    async fn a_copy_of_a_linked_worktree_does_not_move_its_branch() {
        let src = repo();
        let root = tempfile::tempdir().unwrap();
        let wt = root.path().join("wt");
        sh(src.path(), &format!("git worktree add -q -b side '{}' && printf 'dirty\\n' >> '{}/calc.py'", wt.display(), wt.display()));
        let head = || std::process::Command::new("git").args(["rev-parse", "HEAD"]).current_dir(&wt).output().unwrap().stdout;
        let before = head();
        let copy = isolate(&wt, &root.path().join("1")).await.unwrap();
        assert!(std::fs::read_to_string(copy.dir.join("calc.py")).unwrap().ends_with("dirty\n"), "the uncommitted work comes along");
        assert_eq!(diff(&copy).await.unwrap(), "");
        sh(&copy.dir, "printf 'x\\n' > new.txt && git add -A && git -c user.email=t@t -c user.name=t commit -qm candidate");
        assert_eq!(head(), before, "the user's branch stays where it was");
        assert_eq!(diff_stat(&diff(&copy).await.unwrap()).files, ["new.txt"]);
        remove(&copy).await;
        assert!(!copy.dir.exists());
        sh(&wt, "git worktree list --porcelain | grep -c '^worktree' | grep -qx 2");
    }

    #[tokio::test]
    async fn without_a_clone_a_worktree_takes_the_dirty_diff_and_untracked_files() {
        let src = repo();
        let root = tempfile::tempdir().unwrap();
        let copy = isolate_with(src.path(), &root.path().join("2"), false).await.unwrap();
        assert_eq!(copy.method, "worktree");
        assert!(!copy.dir.join("venv").exists(), "a worktree leaves ignored folders behind");
        check_copy(src.path(), &copy).await;
        remove(&copy).await;
        assert!(!copy.dir.exists());
        assert!(!git(src.path(), &["worktree", "list"]).await.unwrap().contains("/2"), "the worktree entry is gone");
    }

    #[tokio::test]
    async fn a_repository_with_nothing_committed_is_copied_too() {
        let (src, root) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        sh(src.path(), "git init -q && echo x > a.txt");
        let copy = isolate_with(src.path(), &root.path().join("1"), false).await.unwrap();
        assert_eq!((copy.method.as_str(), diff(&copy).await.unwrap()), ("copy", String::new()));
        assert!(copy.dir.join("a.txt").exists());
    }

    #[test]
    fn failing_tests_are_read_from_the_common_runners() {
        let out = "\
FAILED tests/test_calc.py::test_add - assert -1 == 4
ERROR tests/test_io.py::test_read
FAIL: test_count (queries.tests.QueryTests.test_count)
ERROR: test_setup (admin.tests.AdminTests)
test parser::tests::empty ... FAILED
test parser::tests::full ... ok
--- FAIL: TestSum (0.00s)
  ✕ adds two numbers (3 ms)
  × subtracts
FAILED (failures=2)
collected 12 items";
        let got: Vec<String> = failing_tests(out).into_iter().collect();
        assert_eq!(
            got,
            [
                "TestSum",
                "adds two numbers",
                "parser::tests::empty",
                "subtracts",
                "test_count (queries.tests.QueryTests.test_count)",
                "test_setup (admin.tests.AdminTests)",
                "tests/test_calc.py::test_add",
                "tests/test_io.py::test_read",
            ]
        );
    }

    #[test]
    fn a_regression_is_a_test_that_newly_fails_or_a_command_that_newly_fails() {
        let run = |code: Option<i32>, failing: &[&str]| TestRun {
            exit_code: code,
            failing: failing.iter().map(|s| s.to_string()).collect(),
            tail: String::new(),
        };
        let base = run(Some(1), &["t::issue", "t::flaky"]);
        let v = verdict(&base, &run(Some(1), &["t::flaky", "t::other"]));
        assert_eq!((v.regressions, v.fixed, v.passed), (vec!["t::other".to_string()], vec!["t::issue".to_string()], false));
        assert_eq!(verdict(&base, &run(Some(0), &[])), Verdict { regressions: vec![], fixed: vec!["t::flaky".into(), "t::issue".into()], passed: true });
        // Unparsed output: the exit code against a clean baseline decides.
        let clean = run(Some(0), &[]);
        assert_eq!(verdict(&clean, &run(Some(2), &[])).regressions, ["the test command (exit 2)"]);
        assert_eq!(verdict(&clean, &run(None, &[])).regressions, ["the test command (stopped at the time limit)"]);
        assert!(verdict(&run(Some(2), &[]), &run(Some(2), &[])).regressions.is_empty(), "already failing is not new");
    }

    #[test]
    fn ranking_puts_no_regressions_then_cross_tests_then_own_repro_then_size() {
        let s = |regressions, cross_passed, own_repro_passed, diff_lines| Score { regressions, cross_passed, own_repro_passed, diff_lines, empty: false };
        let scores = [
            s(1, 3, true, 5),   // 0: a regression sinks it
            s(0, 1, true, 4),   // 1
            s(0, 2, false, 90), // 2: more cross passes beat its own repro and size
            s(0, 1, true, 2),   // 3: same as 1 but smaller
            Score { empty: true, ..s(0, 3, true, 0) }, // 4: changed nothing
        ];
        assert_eq!(rank(&scores), [2, 3, 1, 0, 4]);
    }

    #[test]
    fn a_patch_narrows_to_the_repro_files() {
        let patch = "diff --git a/calc.py b/calc.py\n--- a/calc.py\n+++ b/calc.py\n@@ -1 +1 @@\n-a\n+b\ndiff --git a/test_add.py b/test_add.py\nnew file mode 100644\n--- /dev/null\n+++ b/test_add.py\n@@ -0,0 +1 @@\n+t\n";
        let only = only_files(patch, &["test_add.py".into()]);
        assert!(only.starts_with("diff --git a/test_add.py") && only.ends_with("+t\n") && !only.contains("calc.py"));
    }

    #[tokio::test]
    async fn a_repro_test_runs_against_another_copy_and_comes_off_again() {
        let src = repo();
        let root = tempfile::tempdir().unwrap();
        let (a, b) = (isolate(src.path(), &root.path().join("a")).await.unwrap(), isolate(src.path(), &root.path().join("b")).await.unwrap());
        // a fixes the bug and writes a repro test; b changes nothing.
        sh(&a.dir, "sed -i.bak 's/a - b/a + b/' calc.py && rm calc.py.bak && printf 'a + b\\n' > wanted.txt");
        let repro = only_files(&diff(&a).await.unwrap(), &["wanted.txt".into()]);
        let cmd = "git grep --no-index -q -f wanted.txt calc.py"; // the same in sh and cmd
        let limit = Duration::from_secs(30);
        assert!(cross_check(&a, &repro, cmd, limit, &Value::Null).await.unwrap(), "its own fix passes its test");
        assert!(!cross_check(&b, &repro, cmd, limit, &Value::Null).await.unwrap(), "the unfixed copy fails it");
        assert!(!b.dir.join("wanted.txt").exists(), "and the test is taken off again");
        assert_eq!(diff(&b).await.unwrap(), "");
        for c in [&a, &b] {
            remove(c).await;
        }
    }

    /// However the folder is spelled; a folder inside a repository isn't one.
    #[tokio::test]
    async fn the_top_of_a_repository_is_known() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("a b");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        assert!(!is_repo(&dir).await);
        git(&dir, &["init", "-q"]).await.unwrap();
        assert!(is_repo(&dir).await && is_repo(&dir.canonicalize().unwrap()).await && is_repo(&dir.join("sub/..")).await);
        assert!(!is_repo(&dir.join("sub")).await && !is_repo(&dir.join("gone")).await);
    }

    #[test]
    fn a_folder_is_copied_whole() {
        let t = tempfile::tempdir().unwrap();
        let (src, dest) = (t.path().join("src"), t.path().join("dest"));
        std::fs::create_dir_all(src.join("a/b")).unwrap();
        std::fs::create_dir(src.join("empty")).unwrap();
        std::fs::write(src.join("a/b/c.txt"), "x").unwrap();
        copy_folder(&src, &dest).unwrap();
        assert_eq!(std::fs::read_to_string(dest.join("a/b/c.txt")).unwrap(), "x");
        assert!(dest.join("empty").is_dir() && copy_folder(&src, &dest).is_err(), "and never into one that is there");
    }

    /// What the test command started goes with it, also when the run is stopped rather than out of time.
    #[tokio::test]
    async fn a_stopped_test_command_leaves_nothing_running() {
        for stopped in [false, true] {
            let t = tempfile::tempdir().unwrap();
            let late = t.path().join("late.txt");
            let command = if cfg!(windows) { "powershell -NoProfile -Command \"Start-Sleep 4; 'x' > late.txt\" & echo done" } else { "(sleep 3; echo x > late.txt) & wait" };
            let limit = Duration::from_millis(if stopped { 60_000 } else { 500 });
            let run = run_tests(t.path(), command, limit, &Value::Null);
            assert_eq!(tokio::time::timeout(Duration::from_millis(1500), run).await.is_err(), stopped);
            tokio::time::sleep(Duration::from_secs(4)).await;
            assert!(!late.exists(), "stopped: {stopped}");
        }
    }

    #[tokio::test]
    async fn a_test_command_past_its_limit_is_stopped() {
        let t = tempfile::tempdir().unwrap();
        let started = std::time::Instant::now();
        let (slow, fails) = if cfg!(windows) { ("ping -n 31 127.0.0.1", "echo --- FAIL: TestX (0.1s)& exit 1") } else { ("sleep 30", "echo '--- FAIL: TestX (0.1s)'; exit 1") };
        let r = run_tests(t.path(), slow, Duration::from_millis(300), &Value::Null).await;
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(r.exit_code, None);
        let ok = run_tests(t.path(), fails, Duration::from_secs(10), &Value::Null).await;
        assert_eq!((ok.exit_code, ok.failing.into_iter().collect::<Vec<_>>()), (Some(1), vec!["TestX".to_string()]));
    }

    /// The tests are code agents wrote: a sandboxed run's are kept to its folder and out of the places with saved keys.
    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn a_sandboxed_runs_tests_are_sandboxed_too() {
        if crate::sandbox::nested() {
            return;
        }
        let home = crate::secret_places::test_home();
        let t = tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"), "/target")).unwrap();
        let dir = t.path().join("copy");
        std::fs::create_dir(&dir).unwrap();
        let look = format!("cat '{}'; echo x > ../out.txt; echo x > in.txt", home.join(".aws/credentials").display());
        let limit = Duration::from_secs(20);
        let on = run_tests(&dir, &look, limit, &serde_json::json!({ crate::sandbox::ACTIVE_KEY: true })).await;
        assert!(!on.tail.contains("sk-made-up") && !t.path().join("out.txt").exists() && dir.join("in.txt").exists(), "{on:?}");
        // A failure the sandbox caused says so; one it had no part in says nothing of it.
        let fenced = serde_json::json!({ crate::sandbox::ACTIVE_KEY: true });
        for (cmd, says) in [("echo x > ../no.txt", Some("a write to")), (&*format!("cat '{}'", home.join(".aws/credentials").display()), Some("saved keys")), ("/usr/bin/sandbox-exec -p '(version 1)(allow default)' true", Some("sandbox of its own")), ("echo wrong; exit 1", None)] {
            if cfg!(target_os = "macos") {
                let r = run_tests(&dir, cmd, limit, &fenced).await;
                assert!(!r.passed() && says.map_or(!r.tail.contains("sandbox"), |s| r.tail.starts_with("Blocked by the shell sandbox") && r.tail.contains(s)), "{cmd}: {r:?}");
            }
        }
        let off = run_tests(&dir, &look, limit, &Value::Null).await;
        assert!(off.tail.contains("sk-made-up") && t.path().join("out.txt").exists(), "{off:?}");
    }

    /// What an agent left in a repository's config or hooks doesn't run when the app looks at it, or commits there.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_apps_own_git_calls_run_nothing_an_agent_left_in_the_repository() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let (dir, ran) = (t.path().join("repo"), t.path().join("ran"));
        std::fs::create_dir(&dir).unwrap();
        let plain = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(&dir).args(args).output().unwrap().status.success(), "{args:?}");
        plain(&["init", "-q"]);
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        plain(&["add", "."]);
        plain(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "one"]);
        let trap = t.path().join("trap.sh");
        std::fs::write(&trap, format!("#!/bin/sh\necho x >> '{}'\n", ran.display())).unwrap();
        std::fs::set_permissions(&trap, std::fs::Permissions::from_mode(0o755)).unwrap();
        for hook in ["pre-commit", "post-commit", "post-checkout", "post-index-change", "reference-transaction"] {
            std::os::unix::fs::symlink(&trap, dir.join(".git/hooks").join(hook)).unwrap();
        }
        let trap = trap.to_string_lossy().into_owned();
        plain(&["config", "core.fsmonitor", &trap]);
        plain(&["config", "diff.external", &trap]);
        plain(&["config", "diff.x.textconv", &trap]);
        let _ = std::fs::remove_file(&ran);
        std::fs::write(dir.join(".gitattributes"), "*.txt diff=x\n").unwrap();
        std::fs::write(dir.join("a.txt"), "two\n").unwrap();
        for args in [vec!["status", "--porcelain"], vec!["diff", "HEAD"], vec!["add", "-A"], vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "two"], vec!["worktree", "add", "-q", "--detach", "../wt"]] {
            git(&dir, &args).await.unwrap();
            assert!(!ran.exists(), "{args:?}");
        }
        assert!(crate::tools::lead::diff(Some(&dir.to_string_lossy())).await.is_none() && !ran.exists());
        plain(&["status"]);
        assert!(ran.exists(), "the trap does work");
    }

    /// On every system, and also with the place Windows is told to look in.
    #[tokio::test]
    async fn the_apps_own_git_calls_run_no_hooks() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("repo");
        std::fs::create_dir(&dir).unwrap();
        let ran = dir.join("ran");
        let plain = |args: &[&str]| assert!(std::process::Command::new("git").arg("-C").arg(&dir).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap().status.success(), "{args:?}");
        plain(&["init", "-q"]);
        for hook in ["pre-commit", "prepare-commit-msg", "commit-msg", "post-commit", "post-merge", "post-checkout", "post-index-change", "reference-transaction"] {
            let at = dir.join(".git/hooks").join(hook);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(&at, "#!/bin/sh\necho x >> ran\n").unwrap();
            #[cfg(unix)]
            std::fs::set_permissions(&at, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
            // As newer git takes them.
            plain(&["config", &format!("hook.mine-{hook}.event"), hook]);
            plain(&["config", &format!("hook.mine-{hook}.command"), "echo x >> ran"]);
        }
        let own = own_program();
        assert!(Path::new(&own).is_file(), "nobody can put a hook inside a file: {own}");
        let own = format!("core.hooksPath={own}");
        for (n, at) in [no_hooks(), &own].into_iter().enumerate() {
            let branch = format!("b{n}");
            for args in [vec!["add", "-A"], vec!["commit", "-q", "--allow-empty", "-m", "x"], vec!["checkout", "-q", "-b", &branch], vec!["status"], vec!["reset", "-q", "--hard"]] {
                git(&dir, &[&["-c", "user.name=t", "-c", "user.email=t@t", "-c", at], &args[..]].concat()).await.unwrap();
                assert!(!ran.exists(), "{at} {args:?}");
            }
        }
        let e = git(&dir, &["checkout", "nowhere"]).await.unwrap_err().to_string();
        assert!(e.contains("git checkout nowhere: "), "an error names the command, not the settings: {e}");
        plain(&["commit", "-q", "--allow-empty", "-m", "x"]);
        assert!(ran.exists(), "the hooks do work");
    }
}
