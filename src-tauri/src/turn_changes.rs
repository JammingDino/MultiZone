//! Changed files by diff (0.22.1).
//!
//! Checkpoints only see the file tools, so a turn whose `shell_exec` ran
//! `cargo new` said it changed nothing. This compares the chat's folders before
//! and after the turn instead: `git status` against the state at turn start
//! where the folder is in a git repo, else a size + mtime snapshot. Both are
//! bounded (the search tools' `SKIP_DIRS`, a file cap, a time cap) and run on
//! the blocking pool. A rescan after each tool call that can write attributes a
//! change to the call that made it, so the UI can show it under that tool.
//!
//! The result is a `files_changed` event on the turn: what the transcript and
//! `GET /api/chats/:id/turn-changes` read back, with no table of its own.

use crate::diffs::{self, FileDiff};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// A folder with more files than this is listed as far as the cap and marked
/// truncated. The 2 s walk budget is what really bounds a scan (30k files
/// take ~0.3 s); this only caps memory on a home directory.
const MAX_FILES: usize = 300_000;
/// A git command that takes longer is killed and the scan is marked partly checked.
const GIT_LIMIT: Duration = Duration::from_secs(3);
const WALK_BUDGET: Duration = Duration::from_secs(2);
/// Per turn. An agent that generated ten thousand files gets the first 500.
/// A scan slower than this stops the per-tool-call rescans (see `Tracker::slow`).
const SLOW_SCAN: Duration = Duration::from_millis(300);
const MAX_LISTED: usize = 500;
/// Line counts are only worked out for files up to this size.
const COUNT_LINES_MAX: u64 = 1024 * 1024;
pub const EVENT_KIND: &str = "files_changed";

/// Size and mtime (ns), or `None` when nothing is there.
type Fp = Option<(u64, i128)>;

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    fp: Fp,
    /// Untracked or newly added in git — not in HEAD, so absent from the
    /// state before means it did not exist then. Always true for a snapshot.
    new: bool,
}

#[derive(Clone, Debug)]
enum Kind {
    /// `prefix` is the folder's path inside its repo (`git rev-parse --show-prefix`).
    Git { prefix: String },
    Snap,
}

#[derive(Clone, Debug)]
struct Root {
    dir: PathBuf,
    kind: Kind,
}

/// One folder at one moment. Keys are paths relative to the folder, with `/`.
/// For git only the dirty paths are held: a path missing from the map is clean.
#[derive(Clone, Debug, Default)]
struct State {
    files: HashMap<String, Entry>,
    head: Option<String>,
    truncated: bool,
    /// When the look began, on the files' own clock (ns).
    at: i128,
}

/// One file a turn changed, as the transcript lists it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChangedFile {
    /// Absolute.
    pub path: String,
    /// Relative to the chat folder it is in.
    pub display_path: String,
    /// `created` · `changed` · `deleted` — the words checkpoints use.
    pub change: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<usize>,
    /// The tool call after which the change first showed, when one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    /// The commit that holds the pre-turn contents (the file was clean then).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
}

// ── Scanning (blocking) ─────────────────────────────────────────────────────

fn git(dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let off = crate::compete::programs::look(dir, args).ok()?;
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(dir)
        .args(off.args(args, false))
        // Never take index.lock: the user's own git must not trip on us.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    run_within(cmd, GIT_LIMIT)
}

/// Run `cmd`, killing it if it takes longer than `limit`; `None` then, or on failure.
pub(crate) fn run_within(mut cmd: Command, limit: Duration) -> Option<Vec<u8>> {
    let mut child = cmd.stdout(Stdio::piped()).spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let deadline = Instant::now() + limit;
    let (read, done) = std::sync::mpsc::channel();
    // Never joined: something it started may hold the output open long after it ended.
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stdout, &mut buf);
        let _ = read.send(buf);
    });
    // Its output ends as it does: waited for, not asked after every few milliseconds.
    let Ok(out) = done.recv_timeout(limit) else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(1)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    status.success().then_some(out)
}

fn git_line(dir: &Path, args: &[&str]) -> Option<String> {
    git(dir, args).map(|o| String::from_utf8_lossy(&o).trim().to_string())
}

fn fingerprint(path: &Path) -> Fp {
    let m = std::fs::symlink_metadata(path).ok()?;
    let mtime = m
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as i128)
        .unwrap_or(0);
    Some((m.len(), mtime))
}

fn root_for(dir: &Path) -> Root {
    let kind = match git_line(dir, &["rev-parse", "--show-prefix"]) {
        // A folder the repo around it ignores whole (a repo of dotfiles in the home folder): its status never lists anything in it.
        Some(prefix)
            if !prefix.is_empty()
                && git(dir, &["check-ignore", "-q", "."]).is_some()
                && git(dir, &["ls-files", "--", "."]).is_some_and(|o| o.is_empty()) => Kind::Snap,
        Some(prefix) => Kind::Git { prefix },
        None => Kind::Snap,
    };
    Root { dir: dir.to_path_buf(), kind }
}

/// Every file under `dir/rel`, skipping dependency and VCS folders. Returns
/// whether it stopped early.
fn walk(dir: &Path, rel: &str, out: &mut HashMap<String, Entry>, deadline: Instant) -> bool {
    let mut stack = vec![rel.trim_end_matches('/').to_string()];
    while let Some(sub) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(if sub.is_empty() { dir.to_path_buf() } else { dir.join(&sub) }) else {
            continue;
        };
        for entry in rd.flatten() {
            if out.len() >= MAX_FILES || Instant::now() > deadline {
                return true;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let rel = if sub.is_empty() { name.clone() } else { format!("{sub}/{name}") };
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() {
                if !crate::tools::filesystem::SKIP_DIRS.contains(&name.as_str()) {
                    stack.push(rel);
                }
            } else {
                out.insert(rel, Entry { fp: fingerprint(&entry.path()), new: true });
            }
        }
    }
    false
}

/// Whether an untracked path lies under one of the search tools' `SKIP_DIRS`.
fn skipped_path(rel: &[u8]) -> bool {
    let rel = String::from_utf8_lossy(rel);
    rel.split('/').any(|c| crate::tools::filesystem::SKIP_DIRS.contains(&c))
}

fn scan(root: &Root) -> State {
    let deadline = Instant::now() + WALK_BUDGET;
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i128);
    let mut state = State { at, ..State::default() };
    match &root.kind {
        Kind::Snap => state.truncated = walk(&root.dir, "", &mut state.files, deadline),
        Kind::Git { prefix } => {
            state.head = git_line(&root.dir, &["rev-parse", "--verify", "-q", "HEAD"]);
            let out = git(
                &root.dir,
                &["status", "--porcelain=v1", "-z", "-uall", "--no-renames", "--ignore-submodules=all", "--", "."],
            );
            // None: timed out (or failed); report what we have as partly checked.
            state.truncated |= out.is_none();
            let out = out.unwrap_or_default();
            for rec in out.split(|b| *b == 0).filter(|r| r.len() > 3) {
                let code = &rec[..2];
                // Untracked dependency / build folders (not in .gitignore) are as noisy as in a snapshot walk.
                if code == b"??" && skipped_path(&rec[3..]) {
                    continue;
                }
                let Some(rel) = String::from_utf8_lossy(&rec[3..]).strip_prefix(prefix.as_str()).map(str::to_string)
                else {
                    continue;
                };
                if rel.ends_with('/') {
                    // An untracked repo inside this one (`cargo new` makes one):
                    // git lists only the folder, so list its files ourselves.
                    state.truncated |= walk(&root.dir, &rel, &mut state.files, deadline);
                } else {
                    let new = code == b"??" || code[0] == b'A';
                    let fp = fingerprint(&root.dir.join(&rel));
                    state.files.insert(rel, Entry { fp, new });
                }
                if state.files.len() >= MAX_FILES {
                    state.truncated = true;
                    break;
                }
            }
        }
    }
    state
}

/// Git's empty tree, the "before" of a repo's first commit.
/// shortcut: the SHA-1 one; a sha256 repo lists no first-commit files here, as before. Ask git for it if those appear.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// Paths a commit made during the turn changed, with git's A/M/D letter.
fn committed(root: &Root, a: &State, b: &State) -> HashMap<String, char> {
    let (Kind::Git { .. }, Some(h1)) = (&root.kind, &b.head) else {
        return HashMap::new();
    };
    let out = match &a.head {
        Some(h0) if h0 == h1 => return HashMap::new(),
        Some(h0) => git(&root.dir, &["diff", "--name-status", "-z", "--no-renames", "--relative", h0, h1, "--", "."]),
        // No commit at the start: everything in the first commits was added.
        None => git(&root.dir, &["diff", "--name-status", "-z", "--no-renames", "--relative", EMPTY_TREE, h1, "--", "."]),
    }
    .unwrap_or_default();
    let parts: Vec<String> =
        out.split(|b| *b == 0).filter(|p| !p.is_empty()).map(|p| String::from_utf8_lossy(p).to_string()).collect();
    parts.chunks(2).filter(|c| c.len() == 2).map(|c| (c[1].clone(), c[0].chars().next().unwrap_or('M'))).collect()
}

/// What changed between two states of one folder: `(relative path, change)`.
fn diff(root: &Root, a: &State, b: &State) -> Vec<(String, &'static str)> {
    let git = matches!(root.kind, Kind::Git { .. });
    let commits = committed(root, a, b);
    let mut paths: Vec<&String> = a.files.keys().chain(b.files.keys()).chain(commits.keys()).collect();
    paths.sort();
    paths.dedup();
    let mut out = Vec::new();
    for p in paths {
        let (before, after) = (a.files.get(p), b.files.get(p));
        if before == after && !commits.contains_key(p) {
            continue;
        }
        // The first look was cut short and missed it: last written before the turn, so not by the turn.
        if a.truncated && before.is_none() && !commits.contains_key(p) && after.and_then(|e| e.fp).is_some_and(|(_, mtime)| mtime < a.at) {
            continue;
        }
        // Dirty at the start, clean now and untouched on disk: the turn committed it, nothing more.
        if let (true, Some(e), None) = (git, before, after) {
            if e.fp.is_some() && e.fp == fingerprint(&root.dir.join(p)) {
                continue;
            }
        }
        // shortcut: a capped snapshot can't tell "deleted" from "past the cap",
        // so a truncated scan reports no deletions; raise MAX_FILES if that bites.
        if !git && after.is_none() && b.truncated {
            continue;
        }
        let existed = match before {
            Some(e) => e.fp.is_some(),
            // Clean at the start: it existed if HEAD had it.
            None => git && !after.is_some_and(|e| e.new) && commits.get(p) != Some(&'A'),
        };
        let exists = match after {
            Some(e) => e.fp.is_some(),
            None => git && commits.get(p) != Some(&'D') && root.dir.join(p).exists(),
        };
        let change = match (existed, exists) {
            (false, true) => "created",
            (true, false) => "deleted",
            (true, true) => "changed",
            (false, false) => continue,
        };
        out.push((p.clone(), change));
    }
    out
}

fn text_lines(bytes: &[u8]) -> Option<usize> {
    (!bytes.contains(&0)).then(|| String::from_utf8_lossy(bytes).lines().count())
}

pub(crate) fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// `git diff --numstat` against the turn's starting commit, for files that were
/// clean then — the commit is exactly their pre-turn contents.
fn numstat(root: &Root, head: &str, rels: &[String]) -> HashMap<String, (usize, usize)> {
    let mut out = HashMap::new();
    for batch in rels.chunks(100) {
        let mut args = vec!["diff", "--numstat", "-z", "--no-renames", "--relative", head, "--"];
        args.extend(batch.iter().map(String::as_str));
        let raw = git(&root.dir, &args).unwrap_or_default();
        for rec in raw.split(|b| *b == 0).filter(|r| !r.is_empty()) {
            let s = String::from_utf8_lossy(rec);
            let mut it = s.splitn(3, '\t');
            if let (Some(a), Some(r), Some(p)) = (it.next(), it.next(), it.next()) {
                if let (Ok(a), Ok(r)) = (a.parse(), r.parse()) {
                    out.insert(p.to_string(), (a, r));
                }
            }
        }
    }
    out
}

// ── The per-turn tracker ────────────────────────────────────────────────────

struct Tracker {
    /// The baseline scan took long enough that a rescan after every tool would cost more than it shows:
    /// calls are no longer credited with their files (the final diff is unaffected).
    slow: bool,
    roots: Vec<Root>,
    baseline: Vec<State>,
    last: Vec<State>,
    /// Absolute path → the tool call after which it first changed.
    by_call: HashMap<String, String>,
}

struct Turn {
    /// `None` until the first tool that can write takes the baseline: a turn with no such tool never walks the
    /// folder. Locked while that scan runs, so the tool waits for it.
    tracker: Arc<tokio::sync::Mutex<Option<Tracker>>>,
    dirs: Vec<String>,
    message_id: Mutex<Option<String>>,
    /// When the turn began: a file-tool write from before it isn't what its diff saw.
    started: std::time::Instant,
}

static TURNS: LazyLock<Mutex<HashMap<String, Arc<Turn>>>> = LazyLock::new(Default::default);

fn turn(turn_id: &str) -> Option<Arc<Turn>> {
    TURNS.lock().ok()?.get(turn_id).cloned()
}

/// The folders worth diffing: no home directory or filesystem root (a turn
/// must not walk a whole disk), and no folder inside another one listed.
fn usable_roots(dirs: Vec<String>) -> Vec<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from);
    let mut out: Vec<PathBuf> = Vec::new();
    let mut cands: Vec<PathBuf> = dirs
        .into_iter()
        .map(PathBuf::from)
        .filter(|p| p.is_dir() && p.parent().is_some() && Some(p) != home.as_ref())
        .collect();
    cands.sort_by_key(|p| p.components().count());
    for c in cands {
        if !out.iter().any(|o| c.starts_with(o)) {
            out.push(c);
        }
    }
    out
}

/// Start tracking a turn. Nothing is scanned yet: [`before_tool`] takes the baseline just before the first tool
/// that can write, so a turn that only reads or answers costs no walk, here or in [`finish`].
/// Also without folders (a chat with only its zone's): [`finish`] links the turn's undo to its answer.
///
/// Touches no disk: the folders are checked in the scan, off the runtime, since
/// a guarded folder's first stat can sit on a macOS permission prompt.
pub fn begin(turn_id: &str, dirs: Vec<String>) {
    if let Ok(mut map) = TURNS.lock() {
        let tracker = Arc::new(tokio::sync::Mutex::new(None));
        map.insert(turn_id.to_string(), Arc::new(Turn { tracker, dirs, message_id: Mutex::new(None), started: std::time::Instant::now() }));
    }
}

/// The first assistant message of the turn: where the transcript shows it.
pub fn note_message(turn_id: &str, message_id: &str) {
    if let Some(t) = turn(turn_id) {
        if let Ok(mut m) = t.message_id.lock() {
            m.get_or_insert_with(|| message_id.to_string());
        }
    }
}

/// Take the baseline (once) before a tool that can write runs.
pub async fn before_tool(turn_id: &str) {
    let Some(t) = turn(turn_id) else { return };
    let mut guard = t.tracker.lock().await;
    if guard.is_some() {
        return;
    }
    // A folder macOS is still asking about is left out: reading it would hold the tool until the prompt is answered.
    let mut dirs = Vec::new();
    for d in &t.dirs {
        if crate::util::folder_read::probe(Path::new(d)).await {
            dirs.push(d.clone());
        }
    }
    let scanned = tokio::task::spawn_blocking(move || {
        let started = Instant::now();
        let roots: Vec<Root> = usable_roots(dirs).iter().map(|d| root_for(d)).collect();
        let states: Vec<State> = roots.iter().map(scan).collect();
        (roots, states, started.elapsed())
    })
    .await;
    if let Ok((roots, states, took)) = scanned {
        let slow = took > SLOW_SCAN;
        *guard = Some(Tracker { slow, roots, baseline: states.clone(), last: states, by_call: HashMap::new() });
    }
}

/// Rescan after a tool that can write, crediting what changed to `call_id`.
pub async fn after_tool(turn_id: &str, call_id: &str) {
    let Some(t) = turn(turn_id) else { return };
    let mut guard = t.tracker.lock().await;
    let Some(tr) = guard.as_mut().filter(|tr| !tr.slow) else { return };
    let roots = tr.roots.clone();
    let last = std::mem::take(&mut tr.last);
    let scanned = tokio::task::spawn_blocking(move || {
        let now: Vec<State> = roots.iter().map(scan).collect();
        let changed: Vec<String> = roots
            .iter()
            .zip(last.iter().zip(now.iter()))
            .flat_map(|(r, (a, b))| diff(r, a, b).into_iter().map(|(p, _)| slash(&r.dir.join(p))).collect::<Vec<_>>())
            .collect();
        (now, changed)
    })
    .await;
    let Ok((now, changed)) = scanned else { return };
    tr.last = now;
    for p in changed {
        tr.by_call.entry(p).or_insert_with(|| call_id.to_string());
    }
}

/// End the turn: the final diff against the baseline, recorded as the turn's
/// `files_changed` event. Returns what it recorded.
pub async fn finish(
    db: &SqlitePool,
    chat_id: &str,
    turn_id: &str,
    zone_id: Option<&str>,
) -> Vec<ChangedFile> {
    let Some(t) = TURNS.lock().ok().and_then(|mut m| m.remove(turn_id)) else {
        return Vec::new();
    };
    let message_id = t.message_id.lock().ok().and_then(|m| m.clone());
    if let Some(m) = &message_id {
        crate::checkpoints::link_ended(db, chat_id, turn_id, m).await;
    }
    let Some(tr) = t.tracker.lock().await.take() else { return Vec::new() };
    let Ok((mut files, truncated)) = tokio::task::spawn_blocking(move || final_changes(tr)).await else {
        return Vec::new();
    };
    // Files a file tool changed but no line count could come from git or the
    // file itself: the checkpoint holds their pre-turn bytes.
    for f in files.iter_mut().filter(|f| f.added.is_none() && f.change != "created") {
        if let Some(before) = crate::checkpoints::pre_turn_bytes(db, turn_id, &f.path).await {
            let after = if f.change == "deleted" { None } else { crate::own_data::read(Path::new(&f.path)).ok() };
            if let Some((a, r)) = line_delta(before.as_deref(), after.as_deref()) {
                f.added = Some(a);
                f.removed = Some(r);
            }
        }
    }
    // Another session's agent writing in the same folder shows up in the diff;
    // its own sub-agents' writes are this turn's work and stay, and so does a
    // file this turn (or one of its sub-agents) changed before the other chat wrote it.
    let mut mine = Vec::with_capacity(files.len());
    let mut root: Option<String> = None;
    for f in files {
        let path = Path::new(&f.path);
        if let Some(w) = crate::tools::filesystem::foreign_writer(path, chat_id, t.started) {
            if crate::checkpoints::turn_covers(db, turn_id, &f.path).await {
                mine.push(f);
                continue;
            }
            if root.is_none() {
                root = Some(crate::tools::teamwork::session_root(db, chat_id).await.unwrap_or_else(|_| chat_id.to_string()));
            }
            let mut ours = false;
            for c in std::iter::once(w).chain(crate::tools::filesystem::writers_since(path, t.started)) {
                let r = crate::tools::teamwork::session_root(db, &c).await.unwrap_or(c);
                if Some(&r) == root.as_ref() {
                    ours = true;
                    break;
                }
            }
            if !ours {
                continue;
            }
        }
        mine.push(f);
    }
    let files = mine;
    if files.is_empty() {
        return files;
    }
    let n = files.len();
    crate::events::record(
        db,
        chat_id,
        Some(turn_id),
        zone_id,
        EVENT_KIND,
        format!("Changed {n} file{}", if n == 1 { "" } else { "s" }),
        Some(serde_json::json!({ "messageId": message_id, "files": files, "truncated": truncated })),
    )
    .await;
    files
}

/// The changed files of a turn the app did not finish, from its checkpoint
/// (0.22): the in-memory tracker died with the app, but every file a file tool
/// changed is in the checkpoint with what it held before. Recorded on that
/// turn as its `files_changed`, once, when it is resumed. Files a command
/// changed before the crash are not in the checkpoint and stay unlisted.
pub async fn record_from_checkpoint(db: &SqlitePool, chat_id: &str, turn_id: &str) -> Vec<ChangedFile> {
    let already: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM session_events WHERE turn_id = ?1 AND kind = ?2")
        .bind(turn_id)
        .bind(EVENT_KIND)
        .fetch_one(db)
        .await
        .unwrap_or(1);
    if already > 0 {
        return Vec::new();
    }
    crate::checkpoints::link_cut_off(db, Some(turn_id)).await;
    let rows: Vec<(String, String, i64, Option<String>)> = sqlx::query_as(
        "SELECT f.path, f.display_path, f.existed, c.message_id FROM checkpoint_files f
           JOIN checkpoints c ON c.id = f.checkpoint_id
          WHERE c.chat_id = ?1 AND c.turn_id = ?2 AND f.mode IS NOT 16384
          ORDER BY f.display_path, c.created_at, f.rowid", // not the folders it made (`checkpoints::FOLDER`)
    )
    .bind(chat_id)
    .bind(turn_id)
    .fetch_all(db)
    .await
    .unwrap_or_default();
    let message_id = rows.iter().find_map(|r| r.3.clone());
    let mut files = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (path, display_path, existed, _) in rows {
        // Each zone of a multi-zone turn has its own checkpoint; the first holds the pre-turn state.
        // One that is encrypted still (it doesn't open any more) names no file.
        if crate::chat_lock::seal::is_sealed(&path) || !seen.insert(path.clone()) {
            continue;
        }
        let exists = Path::new(&path).exists();
        let change = match (existed != 0, exists) {
            (false, true) => "created",
            (true, false) => "deleted",
            (true, true) => "changed",
            (false, false) => continue,
        };
        let before = crate::checkpoints::pre_turn_bytes(db, turn_id, &path).await;
        let after = if exists { crate::own_data::read(Path::new(&path)).ok() } else { None };
        let (added, removed) = match before {
            Some(b) => line_delta(b.as_deref(), after.as_deref()).map_or((None, None), |(a, r)| (Some(a), Some(r))),
            None => (None, None),
        };
        files.push(ChangedFile { path, display_path, change: change.into(), added, removed, tool_call_id: None, base: None });
    }
    if !files.is_empty() {
        let n = files.len();
        crate::events::record(
            db,
            chat_id,
            Some(turn_id),
            None,
            EVENT_KIND,
            format!("Changed {n} file{} before MultiZone closed", if n == 1 { "" } else { "s" }),
            Some(serde_json::json!({ "messageId": message_id, "files": files, "truncated": false })),
        )
        .await;
    }
    files
}

fn line_delta(before: Option<&[u8]>, after: Option<&[u8]>) -> Option<(usize, usize)> {
    let text = |b: Option<&[u8]>| -> Option<String> {
        match b {
            None => Some(String::new()),
            Some(b) if b.len() as u64 <= COUNT_LINES_MAX && !b.contains(&0) => Some(String::from_utf8_lossy(b).into()),
            Some(_) => None,
        }
    };
    let d = diffs::file_diff("", "", Some(&text(before)?), &text(after)?);
    Some((d.added, d.removed))
}

fn final_changes(tr: Tracker) -> (Vec<ChangedFile>, bool) {
    let mut files = Vec::new();
    let mut truncated = false;
    for (i, root) in tr.roots.iter().enumerate() {
        let a = &tr.baseline[i];
        let b = scan(root);
        truncated |= a.truncated || b.truncated;
        let mut changes = diff(root, a, &b);
        // Before each is read and counted: in order, so these are the ones that will be listed.
        if changes.len() > MAX_LISTED {
            changes.truncate(MAX_LISTED);
            truncated = true;
        }
        // Clean at the start, so the starting commit is the pre-turn content.
        let from_head: Vec<String> = match &a.head {
            Some(_) => changes
                .iter()
                .filter(|(p, c)| *c != "created" && !a.files.contains_key(p))
                .map(|(p, _)| p.clone())
                .collect(),
            None => Vec::new(),
        };
        let stats = a.head.as_deref().map(|h| numstat(root, h, &from_head)).unwrap_or_default();
        for (rel, change) in changes {
            let abs = root.dir.join(&rel);
            let path = slash(&abs);
            let (mut added, mut removed) = stats.get(&rel).map(|(a, r)| (Some(*a), Some(*r))).unwrap_or((None, None));
            if change == "created" {
                let small = std::fs::metadata(&abs).is_ok_and(|m| m.len() <= COUNT_LINES_MAX);
                if let Some(n) = small.then(|| crate::own_data::read(&abs).ok()).flatten().and_then(|b| text_lines(&b)) {
                    (added, removed) = (Some(n), Some(0));
                }
            }
            files.push(ChangedFile {
                tool_call_id: tr.by_call.get(&path).cloned(),
                base: from_head.contains(&rel).then(|| a.head.clone()).flatten(),
                path,
                display_path: rel,
                change: change.to_string(),
                added,
                removed,
            });
        }
    }
    files.sort_by(|a, b| a.display_path.cmp(&b.display_path));
    if files.len() > MAX_LISTED {
        files.truncate(MAX_LISTED);
        truncated = true;
    }
    (files, truncated)
}

// ── Reading it back ─────────────────────────────────────────────────────────

/// One turn's changed files, addressed by the message the transcript shows it on.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnChanges {
    pub turn_id: String,
    pub message_id: Option<String>,
    pub zone_id: Option<String>,
    pub created_at: i64,
    pub files: Vec<ChangedFile>,
    /// A folder was too big to scan whole, or the turn changed more than 500 files.
    pub truncated: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Detail {
    message_id: Option<String>,
    #[serde(default)]
    files: Vec<ChangedFile>,
    #[serde(default)]
    truncated: bool,
}

/// Every turn in the chat that changed files, newest first.
pub async fn list(db: &SqlitePool, chat_id: &str) -> AppResult<Vec<TurnChanges>> {
    let rows: Vec<(Option<String>, Option<String>, Option<String>, i64)> = sqlx::query_as(
        "SELECT turn_id, zone_id, detail, created_at FROM session_events
          WHERE chat_id = ?1 AND kind = ?2 ORDER BY created_at DESC, rowid DESC",
    )
    .bind(chat_id)
    .bind(EVENT_KIND)
    .fetch_all(db)
    .await?;
    let mut turns: Vec<TurnChanges> = rows
        .into_iter()
        .filter_map(|(turn_id, zone_id, detail, created_at)| {
            let d: Detail = serde_json::from_str(detail.as_deref()?).ok()?;
            Some(TurnChanges {
                turn_id: turn_id?,
                message_id: d.message_id,
                zone_id,
                created_at,
                files: d.files,
                truncated: d.truncated,
            })
        })
        .collect();
    as_shown(db, chat_id, &mut turns).await?;
    Ok(turns)
}

/// An older chat's doubled ids are shown as ones of their own (`own_row_ids`): each file goes by the id its call is shown
/// with. Only where one call of the turn had the saved id: among several, nothing says which wrote the file.
async fn as_shown(db: &SqlitePool, chat_id: &str, turns: &mut [TurnChanges]) -> AppResult<()> {
    use crate::commands::messages::{has_shared_ids, row_call_ids, saved_and_shown};
    if turns.iter().all(|t| t.files.iter().all(|f| f.tool_call_id.is_none())) || !has_shared_ids(db, chat_id).await? {
        return Ok(());
    }
    let (saved, shown) = saved_and_shown(db, chat_id).await?;
    for t in turns {
        let Some(at) = saved.iter().position(|m| Some(&m.id) == t.message_id.as_ref()) else { continue };
        let mut ids: HashMap<String, Vec<String>> = HashMap::new();
        for (was, is) in saved[at..].iter().zip(&shown[at..]).take_while(|(m, _)| m.role != "user") {
            if was.zone_id != saved[at].zone_id || was.consult_id != saved[at].consult_id {
                continue;
            }
            for (was, is) in row_call_ids(was).into_iter().zip(row_call_ids(is)) {
                ids.entry(was).or_default().push(is);
            }
        }
        for f in &mut t.files {
            if let Some([one]) = f.tool_call_id.as_ref().and_then(|id| ids.get(id)).map(Vec::as_slice) {
                f.tool_call_id = Some(one.clone());
            }
        }
    }
    Ok(())
}

/// The diff of one file a turn changed, against what it held before the turn:
/// the checkpoint's copy when a file tool touched it, else the starting commit
/// for a file that was clean in git, else nothing (a created file shows whole).
/// Only files the turn recorded can be read here.
pub async fn file_diff(db: &SqlitePool, chat_id: &str, turn_id: &str, path: &str) -> AppResult<FileDiff> {
    let file = list(db, chat_id)
        .await?
        .into_iter()
        .filter(|t| t.turn_id == turn_id)
        .flat_map(|t| t.files)
        .find(|f| f.path == path)
        .ok_or_else(|| AppError::NotFound(format!("{path} is not a file that turn changed")))?;
    let before: Option<Vec<u8>> = match crate::checkpoints::pre_turn_bytes(db, turn_id, path).await {
        Some(b) => b,
        None => match &file.base {
            Some(sha) => {
                let p = PathBuf::from(path);
                // Its own folder may have gone with it.
                let Some(dir) = p.ancestors().skip(1).find(|d| d.is_dir()).map(Path::to_path_buf) else { return Err(AppError::NotFound(path.into())) };
                let spec = format!("{sha}:./{}", slash(p.strip_prefix(&dir).unwrap_or(&p)));
                let held = tokio::task::spawn_blocking(move || {
                    let held = git(&dir, &["show", &spec])?;
                    let crlf = |b: &[u8]| b.windows(2).any(|w| w == b"\r\n");
                    // Git may keep a file with other line endings than it writes out (Windows): compare like with like.
                    if !crlf(&held) && crate::own_data::read(&p).is_ok_and(|now| crlf(&now)) {
                        return git(&dir, &["cat-file", "--filters", &spec]).or(Some(held));
                    }
                    Some(held)
                })
                .await
                .ok()
                .flatten();
                if held.is_none() {
                    return Ok(diffs::summary_diff(path, &file.display_path, &file.change, "git could not give the earlier version"));
                }
                held
            }
            None if file.change == "created" => None,
            None => {
                return Ok(diffs::summary_diff(
                    path,
                    &file.display_path,
                    &file.change,
                    "the earlier version wasn't kept — it changed outside the file tools, in a folder without git",
                ))
            }
        },
    };
    let after = if file.change == "deleted" { None } else { crate::own_data::read(Path::new(path)).ok() };
    let as_text = |b: &Vec<u8>| (!b.contains(&0)).then(|| String::from_utf8_lossy(b).into_owned());
    let before_text = match &before {
        Some(b) => match as_text(b) {
            Some(t) => Some(t),
            None => return Ok(diffs::binary_diff(path, &file.display_path, &file.change)),
        },
        None => None,
    };
    let after_text = match &after {
        Some(b) => match as_text(b) {
            Some(t) => t,
            None => return Ok(diffs::binary_diff(path, &file.display_path, &file.change)),
        },
        None => String::new(),
    };
    let mut d = diffs::file_diff(path, &file.display_path, before_text.as_deref(), &after_text);
    if file.change == "deleted" {
        d.change = "delete".into();
    }
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, rel: &str, body: &str) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    fn sh(dir: &Path, args: &[&str]) {
        let ok = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap().status.success();
        assert!(ok, "git {args:?}");
    }

    fn changes(root: &Root, a: &State) -> Vec<(String, &'static str)> {
        diff(root, a, &scan(root))
    }

    /// Without git: a snapshot sees created, changed and deleted files, and
    /// never walks into `node_modules` or `target`.
    #[test]
    fn a_snapshot_folder_sees_every_kind_of_change() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        write(d, "keep.txt", "same");
        write(d, "edit.txt", "one\n");
        write(d, "gone.txt", "x");
        let root = Root { dir: d.to_path_buf(), kind: Kind::Snap };
        let a = scan(&root);
        write(d, "edit.txt", "one\ntwo\n");
        std::fs::remove_file(d.join("gone.txt")).unwrap();
        write(d, "hello/src/main.rs", "fn main() {}\n");
        write(d, "hello/target/debug/x", "bin");
        write(d, "node_modules/a/index.js", "x");
        assert_eq!(
            changes(&root, &a),
            vec![
                ("edit.txt".to_string(), "changed"),
                ("gone.txt".to_string(), "deleted"),
                ("hello/src/main.rs".to_string(), "created"),
            ]
        );
    }

    /// In a git repo: a file dirty before the turn and untouched by it is not
    /// listed; a nested repo `cargo new` made has its files listed; a commit
    /// made during the turn still counts; ignored files never do.
    #[test]
    fn a_git_folder_is_diffed_against_the_turn_start() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        sh(d, &["init", "-q"]);
        sh(d, &["config", "user.email", "t@t"]);
        sh(d, &["config", "user.name", "t"]);
        write(d, ".gitignore", "out/\n");
        write(d, "a.txt", "a\n");
        write(d, "b.txt", "b\n");
        write(d, "c.txt", "c\n");
        sh(d, &["add", "-A"]);
        sh(d, &["commit", "-qm", "init"]);
        write(d, "dirty.txt", "already here\n"); // untracked before the turn
        write(d, "b.txt", "b edited before the turn\n");

        let root = root_for(d);
        assert!(matches!(root.kind, Kind::Git { .. }));
        let a = scan(&root);

        write(d, "a.txt", "a\nmore\n");
        std::fs::remove_file(d.join("c.txt")).unwrap();
        write(d, "hello/Cargo.toml", "[package]\n");
        write(d, "hello/src/main.rs", "fn main() {}\n");
        sh(&d.join("hello"), &["init", "-q"]);
        write(d, "out/build.log", "ignored");
        write(d, "committed.txt", "new\n");
        sh(d, &["add", "committed.txt"]);
        sh(d, &["commit", "-qm", "during the turn"]);

        let got = changes(&root, &a);
        assert_eq!(
            got,
            vec![
                ("a.txt".to_string(), "changed"),
                ("c.txt".to_string(), "deleted"),
                ("committed.txt".to_string(), "created"),
                ("hello/Cargo.toml".to_string(), "created"),
                ("hello/src/main.rs".to_string(), "created"),
            ]
        );

        // Line counts come from the starting commit for files clean then.
        let stats = numstat(&root, a.head.as_deref().unwrap(), &["a.txt".to_string(), "c.txt".to_string()]);
        assert_eq!(stats.get("a.txt"), Some(&(1, 0)));
        assert_eq!(stats.get("c.txt"), Some(&(0, 1)));
    }

    /// A turn that only commits work already there before it changed no file:
    /// the edit and the new file were the user's, made before the turn.
    #[test]
    fn committing_changes_made_before_the_turn_is_not_a_change() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        sh(d, &["init", "-q"]);
        sh(d, &["config", "user.email", "t@t"]);
        sh(d, &["config", "user.name", "t"]);
        write(d, "a.txt", "a\n");
        sh(d, &["add", "-A"]);
        sh(d, &["commit", "-qm", "init"]);
        write(d, "a.txt", "a edited before the turn\n");
        write(d, "new.txt", "made before the turn\n");

        let root = root_for(d);
        let a = scan(&root);
        sh(d, &["add", "-A"]);
        sh(d, &["commit", "-qm", "the turn commits the user's work"]);
        assert_eq!(changes(&root, &a), vec![]);

        // An edit on top of the commit still shows.
        write(d, "a.txt", "a edited before the turn\nand during it\n");
        assert_eq!(changes(&root, &a), vec![("a.txt".to_string(), "changed")]);
    }

    fn repo(d: &Path) {
        for args in [&["init", "-q"][..], &["config", "user.email", "t@t"], &["config", "user.name", "t"], &["config", "core.autocrlf", "false"]] {
            sh(d, args);
        }
    }

    async fn turn_of(d: &Path, id: &str, work: impl FnOnce()) -> (SqlitePool, Vec<ChangedFile>) {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        begin(id, vec![slash(d)]);
        before_tool(id).await;
        work();
        let files = finish(&db, "c", id, None).await;
        (db, files)
    }

    #[tokio::test]
    async fn a_file_deleted_with_its_folder_still_shows_what_it_held() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        repo(d);
        write(d, "sub/deep/a.txt", "one\ntwo\n");
        sh(d, &["add", "-A"]);
        sh(d, &["commit", "-qm", "init"]);
        let (db, files) = turn_of(d, "tdel", || std::fs::remove_dir_all(d.join("sub")).unwrap()).await;
        let got = file_diff(&db, "c", "tdel", &files[0].path).await.unwrap();
        assert_eq!((got.change.as_str(), got.removed, got.note), ("delete", 2, None));
    }

    /// A chat with only its zone's folders: nothing to compare, and its stopped answer is still the one its undo belongs to.
    #[tokio::test]
    async fn a_turn_without_folders_of_its_own_still_links_its_undo() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO checkpoints (id, chat_id, turn_id, created_at, label) VALUES ('cp', 'c', 't-zone-only', 0, 'write')").execute(&db).await.unwrap();
        begin("t-zone-only", vec![]);
        before_tool("t-zone-only").await;
        note_message("t-zone-only", "m");
        after_tool("t-zone-only", "call").await;
        assert!(finish(&db, "c", "t-zone-only", None).await.is_empty());
        assert_eq!(sqlx::query_scalar::<_, Option<String>>("SELECT message_id FROM checkpoints").fetch_one(&db).await.unwrap().as_deref(), Some("m"));
    }

    #[tokio::test]
    async fn line_endings_git_changes_on_the_way_out_are_not_the_turns() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        repo(d);
        write(d, "sub/a.txt", "one\ntwo\nthree\n");
        sh(d, &["add", "-A"]);
        sh(d, &["commit", "-qm", "init"]);
        sh(d, &["config", "core.autocrlf", "true"]);
        std::fs::remove_file(d.join("sub/a.txt")).unwrap();
        sh(d, &["checkout", "--", "sub/a.txt"]);
        assert_eq!(std::fs::read(d.join("sub/a.txt")).unwrap(), b"one\r\ntwo\r\nthree\r\n");
        let (db, files) = turn_of(d, "tcrlf", || write(d, "sub/a.txt", "one\r\nTWO\r\nthree\r\n")).await;
        let got = file_diff(&db, "c", "tcrlf", &files[0].path).await.unwrap();
        assert_eq!((got.added, got.removed), (1, 1));
        assert_eq!((files[0].added, files[0].removed), (Some(1), Some(1)));
    }

    #[tokio::test]
    async fn a_folder_its_enclosing_repo_ignores_still_lists_its_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        repo(d);
        write(d, ".gitignore", "*\n");
        write(d, "project/a.txt", "a\n");
        let p = d.join("project");
        let (_, files) = turn_of(&p, "tign", || { write(&p, "a.txt", "a\nb\n"); write(&p, "new.txt", "n\n") }).await;
        assert_eq!(files.iter().map(|f| (f.display_path.as_str(), f.change.as_str())).collect::<Vec<_>>(), [("a.txt", "changed"), ("new.txt", "created")]);
    }

    /// Opening a named pipe waits for someone to write to it.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn a_named_pipe_does_not_hold_the_turn() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path().to_path_buf();
        let run = async {
            let (db, files) = turn_of(&d, "tpipe", || assert!(Command::new("mkfifo").arg(d.join("pipe")).status().unwrap().success())).await;
            let _ = file_diff(&db, "c", "tpipe", &files[0].path).await.unwrap();
        };
        // A reader stuck on the pipe never ends, so a long limit tells it from a busy machine just as well.
        let ended = tokio::time::timeout(Duration::from_secs(60), run).await.is_ok();
        // Lets a reader that is stuck go, so the test itself ends.
        let _ = std::fs::OpenOptions::new().read(true).write(true).open(d.join("pipe"));
        assert!(ended);
    }

    #[test]
    fn a_turn_that_makes_thousands_of_files_reads_only_those_it_lists() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        let root = Root { dir: d.to_path_buf(), kind: Kind::Snap };
        let a = scan(&root);
        for i in 0..MAX_LISTED + 20 {
            write(d, &format!("f{i:05}"), "x\n");
        }
        let (files, truncated) = final_changes(Tracker { slow: false, roots: vec![root], baseline: vec![a.clone()], last: vec![a], by_call: HashMap::new() });
        assert_eq!((files.len(), truncated, files[0].display_path.as_str()), (MAX_LISTED, true, "f00000"));
    }

    /// A repo with no commits yet: files the turn makes count, whether it
    /// leaves them untracked or makes the first commit with them.
    #[test]
    fn a_repo_with_no_commits_still_sees_the_turns_files() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        sh(d, &["init", "-q"]);
        sh(d, &["config", "user.email", "t@t"]);
        sh(d, &["config", "user.name", "t"]);
        write(d, "before.txt", "already here\n");
        let root = root_for(d);
        let a = scan(&root);
        assert!(a.head.is_none());

        write(d, "loose.txt", "x\n");
        assert_eq!(changes(&root, &a), vec![("loose.txt".to_string(), "created")]);

        write(d, "kept.txt", "y\n");
        sh(d, &["add", "before.txt", "kept.txt"]);
        sh(d, &["commit", "-qm", "first"]);
        assert_eq!(
            changes(&root, &a),
            vec![("kept.txt".to_string(), "created"), ("loose.txt".to_string(), "created")]
        );
    }

    /// A folder inside another listed one is not scanned twice, and a home
    /// directory is never scanned at all.
    #[test]
    fn nested_and_home_roots_are_dropped() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        std::fs::create_dir_all(d.join("sub")).unwrap();
        let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).unwrap();
        let got = usable_roots(vec![slash(&d.join("sub")), slash(d), home, "/does/not/exist".into()]);
        assert_eq!(got, vec![PathBuf::from(slash(d))]);
    }

    /// The tracker end to end: a change made by a "tool" is credited to it,
    /// the finished turn is one event, and it reads back over `list`.
    #[tokio::test]
    async fn a_turn_records_its_changes_with_the_call_that_made_them() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path().to_path_buf();
        write(&d, "old.txt", "x\n");

        begin("t1", vec![slash(&d)]);
        note_message("t1", "m1");
        note_message("t1", "m2");
        before_tool("t1").await;
        crate::checkpoints::capture(&db, "c1", "t1", Some("z"), "write", &serde_json::json!({ "path": slash(&d.join("proj/main.rs")) }), None).await.unwrap();
        write(&d, "proj/main.rs", "a\nb\n");
        after_tool("t1", "call_1").await;
        let files = finish(&db, "c1", "t1", None).await;
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].tool_call_id.as_deref(), Some("call_1"));
        assert_eq!((files[0].added, files[0].removed), (Some(2), Some(0)));

        let back = list(&db, "c1").await.unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].message_id.as_deref(), Some("m1"));
        assert_eq!(back[0].files, files);
        // Stopped before another step of it was saved: its undo is on its message all the same.
        assert_eq!(crate::checkpoints::list_for_chat(&db, "c1").await.unwrap()[0].message_id.as_deref(), Some("m1"));

        let d = file_diff(&db, "c1", "t1", &files[0].path).await.unwrap();
        assert_eq!((d.change.as_str(), d.added), ("create", 2));
        assert!(file_diff(&db, "c1", "t1", "/etc/passwd").await.is_err());
    }

    /// A turn that ran no tool able to write never walks the folder: a change made behind its back is not
    /// looked for (and costs nothing), while one made after its first writing tool is.
    #[tokio::test]
    async fn a_turn_with_no_write_tool_scans_nothing() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path().to_path_buf();
        begin("t6", vec![slash(&d)]);
        assert!(turn("t6").unwrap().tracker.lock().await.is_none());
        write(&d, "late.txt", "x\n");
        assert!(finish(&db, "c6", "t6", None).await.is_empty());

        begin("t7", vec![slash(&d)]);
        before_tool("t7").await;
        write(&d, "now.txt", "x\n");
        let files = finish(&db, "c7", "t7", None).await;
        assert_eq!(files.iter().map(|f| f.display_path.as_str()).collect::<Vec<_>>(), vec!["now.txt"]);
    }

    /// In a git repo an untracked `node_modules` is not listed, but a tracked file under a skipped name still is.
    #[test]
    fn a_git_scan_prunes_untracked_heavy_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        sh(d, &["init", "-q"]);
        write(d, "build/keep.txt", "a");
        sh(d, &["add", "."]);
        sh(d, &["-c", "user.email=a@b", "-c", "user.name=n", "commit", "-qm", "i"]);
        write(d, "build/keep.txt", "b");
        write(d, "node_modules/x/index.js", "x");
        write(d, "src/new.rs", "x");
        let s = scan(&root_for(d));
        let mut keys: Vec<_> = s.files.keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, vec!["build/keep.txt", "src/new.rs"]);
    }

    /// A file another chat wrote during the turn (the change a refused edit
    /// conflicted with) is not this turn's; one this chat wrote is.
    #[tokio::test]
    async fn another_chats_write_during_the_turn_is_not_listed() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path().to_path_buf();
        write(&d, "shared.txt", "x\n");

        begin("t2", vec![slash(&d)]);
        before_tool("t2").await;
        write(&d, "shared.txt", "theirs\n");
        crate::tools::filesystem::note_written("other-chat", &d.join("shared.txt"), b"theirs\n");
        write(&d, "mine.txt", "ours\n");
        crate::tools::filesystem::note_written("c2", &d.join("mine.txt"), b"ours\n");
        after_tool("t2", "call_1").await;
        let files = finish(&db, "c2", "t2", None).await;
        assert_eq!(files.iter().map(|f| f.display_path.as_str()).collect::<Vec<_>>(), ["mine.txt"]);
    }

    /// A file this turn changed stays listed when another chat wrote it after:
    /// the turn's change is still in it.
    #[tokio::test]
    async fn a_file_this_turn_changed_stays_listed_after_another_chat_writes_it() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::grants::strip_verbatim(&tmp.path().canonicalize().unwrap());
        let file = d.join("both.txt");
        let args = serde_json::json!({ "path": file.to_string_lossy() });

        begin("t3", vec![slash(&d)]);
        before_tool("t3").await;
        crate::checkpoints::capture(&db, "c3", "t3", None, "write", &args, None).await.unwrap();
        write(&d, "both.txt", "ours\n");
        crate::tools::filesystem::note_written("c3", &file, b"ours\n");
        crate::checkpoints::record_after(&db, "c3", "t3", None, "write", &args, None).await.unwrap();
        write(&d, "both.txt", "ours\ntheirs\n");
        crate::tools::filesystem::note_written("other-chat-3", &file, b"ours\ntheirs\n");
        after_tool("t3", "call_1").await;
        let files = finish(&db, "c3", "t3", None).await;
        assert_eq!(files.iter().map(|f| f.display_path.as_str()).collect::<Vec<_>>(), ["both.txt"]);
    }

    /// A command that turns a file back into bytes another chat wrote before
    /// the turn began made this turn's change: it stays listed.
    /// A folder macOS is asking about (simulated by the probe seam) is not read before a tool: that read would hold the tool until the prompt is answered.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_folder_that_does_not_answer_is_left_out() {
        let (guarded, open) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let blocked = crate::util::folder_read::seam::block(guarded.path());
        begin("t-guarded", vec![guarded.path().to_string_lossy().into(), open.path().to_string_lossy().into()]);
        let t = Instant::now();
        before_tool("t-guarded").await;
        assert!(t.elapsed() < Duration::from_secs(4), "took {:?}", t.elapsed());
        let turn = turn("t-guarded").unwrap();
        let roots: Vec<PathBuf> = turn.tracker.lock().await.as_ref().unwrap().roots.iter().map(|r| r.dir.clone()).collect();
        assert_eq!(roots, [open.path()]);
        drop(blocked);
        TURNS.lock().unwrap().remove("t-guarded");
    }

    #[tokio::test]
    async fn a_command_restoring_another_chats_earlier_bytes_stays_listed() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::grants::strip_verbatim(&tmp.path().canonicalize().unwrap());
        write(&d, "old.txt", "theirs\n");
        crate::tools::filesystem::note_written("other-chat-4", &d.join("old.txt"), b"theirs\n");
        write(&d, "old.txt", "edited by hand\n");

        begin("t4", vec![slash(&d)]);
        before_tool("t4").await;
        write(&d, "old.txt", "theirs\n"); // e.g. `git checkout old.txt`, no checkpoint
        after_tool("t4", "call_1").await;
        let files = finish(&db, "c4", "t4", None).await;
        assert_eq!(files.iter().map(|f| f.display_path.as_str()).collect::<Vec<_>>(), ["old.txt"]);
    }

    /// A file the turn's own sub-agent wrote stays listed when another
    /// session's chat writes over it after.
    #[tokio::test]
    async fn a_file_the_turns_sub_agent_wrote_stays_listed_after_another_session_writes_it() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z5','Z','m',0,0)")
            .execute(&db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c5','t',0,0)").execute(&db).await.unwrap();
        sqlx::query(
            "INSERT INTO chats (id, title, parent_chat_id, initiated_by_zone_id, created_at, updated_at)
             VALUES ('c5-sub','s','c5','z5',0,0)",
        )
        .execute(&db)
        .await
        .unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let d = crate::grants::strip_verbatim(&tmp.path().canonicalize().unwrap());
        let file = d.join("both.txt");

        begin("t5", vec![slash(&d)]);
        before_tool("t5").await;
        write(&d, "both.txt", "sub\n");
        crate::tools::filesystem::note_written("c5-sub", &file, b"sub\n");
        write(&d, "both.txt", "sub\nother\n");
        crate::tools::filesystem::note_written("other-chat-5", &file, b"sub\nother\n");
        after_tool("t5", "call_1").await;
        let files = finish(&db, "c5", "t5", None).await;
        assert_eq!(files.iter().map(|f| f.display_path.as_str()).collect::<Vec<_>>(), ["both.txt"]);
    }

    /// 30k files, plain and in git: a shell-made file, an edit and a delete are all
    /// seen, with no truncation, and the scan stays fast.
    #[test]
    fn a_30k_file_folder_is_scanned_whole() {
        for git_repo in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let d = tmp.path();
            for i in 0..30_000 {
                write(d, &format!("d{}/f{i}.txt", i % 300), "x\n");
            }
            if git_repo {
                sh(d, &["init", "-q"]);
                sh(d, &["add", "."]);
                sh(d, &["-c", "user.email=a@b", "-c", "user.name=n", "commit", "-qm", "i"]);
            }
            let root = root_for(d);
            let t = Instant::now();
            let a = scan(&root);
            eprintln!("git={git_repo} scan {:?}", t.elapsed());
            write(d, "d1/f1.txt", "x\ny\n");
            std::fs::remove_file(d.join("d2/f2.txt")).unwrap();
            write(d, "made-by-shell.txt", "new");
            let t = Instant::now();
            let b = scan(&root);
            eprintln!("git={git_repo} rescan {:?}", t.elapsed());
            assert!(!a.truncated && !b.truncated);
            let mut got = diff(&root, &a, &b);
            got.sort();
            assert_eq!(
                got,
                vec![
                    ("d1/f1.txt".to_string(), "changed"),
                    ("d2/f2.txt".to_string(), "deleted"),
                    ("made-by-shell.txt".to_string(), "created"),
                ]
            );
        }
    }

    /// A command past its limit is killed and gives `None` at once.
    #[test]
    fn a_slow_command_is_killed_at_its_limit() {
        // Windows has neither `sleep` nor an `echo` of its own.
        let (slow, says): (&[&str], &[&str]) = if cfg!(windows) { (&["ping", "-n", "31", "127.0.0.1"], &["cmd", "/C", "echo hi"]) } else { (&["sleep", "30"], &["echo", "hi"]) };
        let command = |a: &[&str]| {
            let mut c = Command::new(a[0]);
            c.args(&a[1..]);
            c
        };
        let t = Instant::now();
        assert!(run_within(command(slow), Duration::from_millis(200)).is_none());
        assert!(t.elapsed() < Duration::from_secs(3));
        assert_eq!(run_within(command(says), Duration::from_secs(5)).unwrap().trim_ascii_end(), b"hi");
    }

    /// A command that leaves a child holding its output (a git hook's helper) ended, but its output never did.
    #[cfg(unix)]
    #[test]
    fn a_command_whose_child_keeps_the_output_open_is_given_up_on() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "echo hi; sleep 6 &"]);
        let began = Instant::now();
        let _ = run_within(cmd, Duration::from_millis(500));
        assert!(began.elapsed() < Duration::from_secs(3), "{:?}", began.elapsed());
        let mut cmd = Command::new("echo");
        cmd.arg("hi");
        assert_eq!(run_within(cmd, Duration::from_secs(5)).as_deref(), Some(&b"hi\n"[..]));
    }

    /// The first look was cut short (a slow disk, a huge folder), so it missed files that were there:
    /// one last written before the turn is the user's, not the turn's.
    #[test]
    fn files_the_first_look_missed_are_not_the_turns() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        write(d, "users.txt", "x");
        std::thread::sleep(Duration::from_millis(20));
        let root = Root { dir: d.to_path_buf(), kind: Kind::Snap };
        let mut a = scan(&root);
        a.files.clear();
        a.truncated = true;
        std::thread::sleep(Duration::from_millis(20));
        write(d, "turns.txt", "y");
        assert_eq!(changes(&root, &a), vec![("turns.txt".to_string(), "created")]);
    }
}

#[cfg(test)]
mod shown_id_tests {
    /// Two turns that each called "call_0": the second's file goes by the id its card is shown with.
    #[tokio::test]
    async fn a_file_goes_by_the_id_its_call_is_shown_with() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        let call = r#"[{"id":"call_0","type":"function","function":{"name":"file_system","arguments":"{}"}}]"#;
        for (i, (id, role)) in [("u1", "user"), ("a1", "assistant"), ("u2", "user"), ("a2", "assistant")].into_iter().enumerate() {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, tool_calls, created_at) VALUES (?1, 'c', ?2, '[]', ?3, ?4)")
                .bind(id).bind(role).bind((role == "assistant").then_some(call)).bind(i as i64)
                .execute(&db).await.unwrap();
        }
        for turn in ["1", "2"] {
            let detail = serde_json::json!({ "messageId": format!("a{turn}"), "files": [{ "path": "/x", "displayPath": "x", "change": "changed", "toolCallId": "call_0" }] });
            crate::events::record(&db, "c", Some(turn), None, super::EVENT_KIND, "Changed 1 file", Some(detail)).await;
        }
        let mut got: Vec<_> = super::list(&db, "c").await.unwrap().into_iter().map(|t| (t.turn_id, t.files[0].tool_call_id.clone().unwrap())).collect();
        got.sort();
        assert_eq!(got, [("1".to_string(), "call_0".to_string()), ("2".to_string(), "call_a2_0".to_string())]);
    }
}
