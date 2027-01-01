//! Review before apply (0.10.2) — seeing a change before agreeing to it.
//!
//! 0.10.x's premise is that approving an edit should not mean living with it.
//! Checkpoints handle the half of that which comes *after* the change;
//! this module handles the half that comes before. Three things live here:
//!
//! - **Preview.** What a pending `write` / `edit` would actually do,
//!   as a diff. Until now the approval prompt showed the tool's raw arguments —
//!   for a whole-file write, a wall of proposed content, which is the form in
//!   which a change is hardest to judge.
//! - **Narrowing.** A user who wants three of four hunks gets three of four
//!   hunks: the call still runs, with arguments rewritten to the content they
//!   agreed to. Per-hunk approval that only *recorded* a preference would be a
//!   worse lie than not offering it.
//! - **The review queue.** A mode where a zone's writes stage instead of
//!   landing, and the user applies the batch after reading it. Staged content
//!   is what `read` serves back to the model, so an agent that stages three
//!   edits to one file is working against its own last version rather than
//!   silently against the stale disk.

use crate::commands::{new_id, now_ts};
use crate::diffs::{self, FileDiff};
use crate::error::{AppError, AppResult};
use crate::tools::filesystem::{checked_path, resolve_path, shown};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The tools a review can be shown for. Deliberately the two content-writing
/// tools and not every mutating one: a rename or a delete has no diff, and
/// asking "which hunks of this deletion do you accept" is nonsense.
pub fn is_reviewable(name: &str) -> bool {
    matches!(name, "write" | "edit")
}

/// What a pending call would leave on disk, resolved against the same working
/// directory the tool itself will use.
pub struct Proposal {
    pub path: PathBuf,
    /// The path as the model wrote it.
    pub display: String,
    /// The current contents, or `None` when nothing is there yet.
    pub before: Option<String>,
    pub after: String,
}

/// Read a path as text, distinguishing "not there" from "not text".
enum Current {
    Absent,
    Text(String),
    Binary,
}

fn read_current(path: &Path) -> Current {
    let bytes = match crate::tools::filesystem::read_whole(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Current::Absent,
        // There, but not to be shown: the tool says why it will not touch it.
        Err(_) => return Current::Binary,
    };
    // A NUL byte in the first block is the same heuristic every diff tool uses,
    // and it is right about the files that matter (images, archives, binaries).
    if bytes.iter().take(8000).any(|b| *b == 0) {
        return Current::Binary;
    }
    match String::from_utf8(bytes) {
        Ok(s) => Current::Text(s),
        Err(_) => Current::Binary,
    }
}

fn hash(s: &str) -> String {
    Sha256::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Work out what a call would write, taking any staged version of the file as
/// the base rather than the disk — otherwise a second edit in review-queue mode
/// would be computed against content the model has already superseded.
///
/// One proposal per file: an `edit` may change several as one (0.23.3).
pub async fn proposal(
    db: &SqlitePool,
    chat_id: &str,
    name: &str,
    args: &Value,
    zone_config: &Value,
    project_dir: Option<&str>,
) -> Option<Result<Vec<Proposal>, String>> {
    if !is_reviewable(name) {
        return None;
    }
    let groups = match name {
        "edit" => crate::tools::filesystem::edit_groups(args),
        _ => vec![(args.get("path").and_then(|v| v.as_str())?.trim().to_string(), args.clone())],
    };
    let multi = groups.len() > 1;
    let mut out = Vec::with_capacity(groups.len());
    for (display, call) in groups {
        if display.is_empty() {
            return None;
        }
        let label = |why: String| if multi && why != "binary" { format!("files[{display}].{why}") } else { why };
        match one_proposal(db, chat_id, name, display.clone(), &call, zone_config, project_dir).await {
            Ok(p) => out.push(p),
            Err(why) => return Some(Err(label(why))),
        }
    }
    Some(Ok(out))
}

async fn one_proposal(
    db: &SqlitePool,
    chat_id: &str,
    name: &str,
    display: String,
    args: &Value,
    zone_config: &Value,
    project_dir: Option<&str>,
) -> Result<Proposal, String> {
    // The path the tool itself would open, or its refusal: `key_guard` leaves one outside the chat's folders to that.
    let path = checked_path(&display, zone_config, project_dir)
        .map_err(|e| serde_json::from_str::<Value>(&e).ok().and_then(|v| Some(v["error"].as_str()?.to_string())).unwrap_or(e))?;
    let display = shown(&display, &path, project_dir);
    let base = match staged_content(db, chat_id, &path).await {
        Some(text) => Current::Text(text),
        None => read_current(&path),
    };
    match name {
        "write" => {
            let after = args.get("content").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let before = match base {
                Current::Absent => None,
                Current::Text(s) => Some(s),
                Current::Binary => return Err("binary".into()),
            };
            let after = before.as_deref().map(|b| crate::tools::filesystem::in_its_lines(b, &after).into_owned()).unwrap_or(after);
            Ok(Proposal { path, display, before, after })
        }
        _ => {
            let current = match base {
                Current::Text(s) => s,
                Current::Absent => return Err("the file does not exist yet".into()),
                Current::Binary => return Err("binary".into()),
            };
            // Resolved by the tool's own function rather than a second copy of
            // the rule: the diff shown here is the one that will land, down to
            // the tolerant match and the re-indentation. A refusal is surfaced
            // in the tool's own words, so the user isn't asked to approve
            // something that cannot work.
            let text = current.strip_prefix('\u{feff}').unwrap_or(&current); // the tool matches without the mark and puts it back
            let r = crate::tools::filesystem::resolve_edit_args(text, args)?;
            let after = if text.len() < current.len() { format!("\u{feff}{}", r.updated) } else { r.updated };
            Ok(Proposal { path, display, before: Some(current), after })
        }
    }
}

/// The diff an approval prompt shows for a pending call, or `None` when the
/// tool isn't one with a reviewable change. A change to several files is one
/// diff whose hunks each name their file.
pub async fn preview(
    db: &SqlitePool,
    chat_id: &str,
    name: &str,
    arguments: &str,
    zone_config: &Value,
    project_dir: Option<&str>,
) -> AppResult<Option<FileDiff>> {
    let args: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
    let Some(result) = proposal(db, chat_id, name, &args, zone_config, project_dir).await else {
        return Ok(None);
    };
    let display = args.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let path = checked_path(&display, zone_config, project_dir).unwrap_or_else(|_| resolve_path(&display, project_dir)).to_string_lossy().to_string();

    Ok(Some(match result {
        Err(why) if why == "binary" => diffs::binary_diff(&path, &display, "modify"),
        Err(why) => diffs::summary_diff(&path, &display, "modify", &why),
        Ok(ps) if ps.len() == 1 => {
            let p = &ps[0];
            diffs::file_diff(&p.path.to_string_lossy(), &p.display, p.before.as_deref(), &p.after)
        }
        Ok(ps) => {
            let mut all = diffs::file_diff(&path, &format!("{} files", ps.len()), Some(""), "");
            for p in &ps {
                let d = diffs::file_diff(&p.path.to_string_lossy(), &p.display, p.before.as_deref(), &p.after);
                all.added += d.added;
                all.removed += d.removed;
                for mut h in d.hunks {
                    h.index = all.hunks.len();
                    h.file = Some(p.display.clone());
                    all.hunks.push(h);
                }
            }
            all.change = "modify".into();
            all.note = None;
            all
        }
    }))
}

/// Rewrite a call's arguments so it writes only the hunks the user took.
///
/// The tool name is deliberately left alone — history, checkpoints and the
/// usage counters all key on it, and a call that changed identity between
/// approval and execution would be unreadable afterwards. For `edit` that
/// means expressing the narrowed result as a replacement of the whole current
/// text, which is exactly what it is — one block per file of the change, with
/// `hunks` numbered across the files in order as [`preview`] numbers them.
pub fn narrow_arguments(name: &str, args: &Value, ps: &[Proposal], hunks: &[usize]) -> Value {
    let selected: HashSet<usize> = hunks.iter().copied().collect();
    let mut offset = 0;
    let mut blocks = Vec::new();
    let mut narrowed_one = String::new();
    for p in ps {
        let before = p.before.clone().unwrap_or_default();
        let all = diffs::diff_hunks(&before, &p.after);
        let mine: HashSet<usize> =
            (0..all.len()).filter(|i| selected.contains(&(i + offset))).collect();
        offset += all.len();
        let narrowed = diffs::apply_hunks(&before, &p.after, &all, &mine);
        if narrowed != before {
            blocks.push(json!({ "path": p.display, "old_text": before, "new_text": narrowed }));
        }
        narrowed_one = narrowed;
    }

    let mut out = args.clone();
    match name {
        "write" => {
            out["content"] = json!(narrowed_one);
        }
        "edit" if ps.len() > 1 => {
            out["edits"] = json!(blocks);
        }
        "edit" => {
            // Its one file may have been named only on the `edits` blocks dropped below.
            if let Some(p) = ps.first() {
                out["path"] = json!(p.display);
            }
            out["old_text"] = json!(ps.first().and_then(|p| p.before.clone()).unwrap_or_default());
            out["new_text"] = json!(narrowed_one);
            // The whole-text pair above *is* the narrowed change; a leftover
            // `edits` list would be applied instead of it.
            if let Some(o) = out.as_object_mut() {
                o.remove("edits");
                o.remove("replace_all");
            }
        }
        _ => {}
    }
    out
}

// ─── The review queue ─────────────────────────────────────────────────────────

/// Whether writes in this app stage for review instead of landing.
///
/// App-level rather than per-zone: "I want to read every edit before it lands"
/// is a statement about how the user works, not about one zone, and a mode that
/// applied to some zones and not others would make "did that land?" a question
/// with no reliable answer.
pub async fn queue_enabled(db: &SqlitePool) -> bool {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?1")
        .bind("app_settings")
        .fetch_optional(db)
        .await
        .ok()
        .flatten();
    raw.and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("reviewQueue").and_then(|b| b.as_bool()))
        .unwrap_or(false)
}

/// Normalised absolute key, matching the checkpoint store's so the same file
/// named three ways is one row. By its real path: a link put in its place later is another file ([`moved`]).
fn key(path: &Path) -> String {
    key_text(&crate::own_data::real(path), cfg!(windows))
}

fn key_text(real: &Path, windows: bool) -> String {
    let s = crate::grants::strip_verbatim(real).to_string_lossy().replace('\\', "/");
    if windows { s.to_lowercase() } else { s }
}

/// The stored path leads somewhere else than it says: a folder on the way, or the file, has become a link since it was queued. A change
/// queued before real paths were stored reads the same if its project was opened through a link: where that led isn't known, so it doesn't pass.
fn moved(path: &str) -> bool {
    Path::new(path).is_symlink() || key(Path::new(path)) != path
}

/// The staged content for a path in this chat, if any. This is what makes the
/// queue usable by an agent rather than merely visible to a user: a `read`
/// after a staged write returns what the model wrote, not the stale disk.
pub async fn staged_content(db: &SqlitePool, chat_id: &str, path: &Path) -> Option<String> {
    sqlx::query_scalar(
        "SELECT content FROM staged_edits
          WHERE chat_id = ?1 AND path = ?2 AND applied_at IS NULL AND discarded_at IS NULL",
    )
    .bind(chat_id)
    .bind(key(path))
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
}

/// A reviewable call in review mode: staged, or refused. It never falls
/// through to the tool, which would write straight to disk past the queue —
/// e.g. an edit that no longer matches the staged version but still matches
/// the file on disk, or a write over a binary file.
pub async fn stage_call(
    db: &SqlitePool,
    chat_id: &str,
    zone_id: Option<&str>,
    name: &str,
    args: &Value,
    zone_config: &Value,
    project_dir: Option<&str>,
) -> AppResult<String> {
    let why = match proposal(db, chat_id, name, args, zone_config, project_dir).await {
        Some(Ok(p)) => return stage(db, chat_id, zone_id, name, &p).await,
        Some(Err(why)) if why == "binary" => "the file is binary, and review mode can only queue text changes".to_string(),
        Some(Err(why)) => why,
        None => "a path is required".to_string(),
    };
    Ok(json!({
        "error": format!("{}. Review mode is on, so nothing was written; this change is checked against your queued version of the file (read it to see it).", why.trim_end_matches('.')),
    })
    .to_string())
}

/// Stage a write instead of performing it, and tell the model what happened.
///
/// The tool result is honest about the state of the world — the model is told
/// the change is queued and not yet on disk, so it doesn't report to the user
/// that a file has been written when it hasn't. The files of one call share a
/// `change_id`, so they are applied or discarded together.
pub async fn stage(
    db: &SqlitePool,
    chat_id: &str,
    zone_id: Option<&str>,
    name: &str,
    ps: &[Proposal],
) -> AppResult<String> {
    let change_id = (ps.len() > 1).then(new_id);
    let (mut added, mut removed) = (0, 0);
    for p in ps {
        let k = key(&p.path);
        // The hash of what was on disk when this was staged, so applying it can
        // tell "nothing has moved" from "somebody edited the file meanwhile".
        // A second version is built on the first, so it is the disk the first one saw that counts.
        let queued: Option<(i64, Option<String>)> = sqlx::query_as(
            "SELECT existed, disk_hash FROM staged_edits WHERE chat_id = ?1 AND path = ?2 AND applied_at IS NULL AND discarded_at IS NULL",
        )
        .bind(chat_id)
        .bind(&k)
        .fetch_optional(db)
        .await?;
        let (existed, disk_hash) = queued.unwrap_or_else(|| {
            (std::fs::metadata(&p.path).is_ok() as i64, std::fs::read_to_string(&p.path).ok().map(|s| hash(&s)))
        });

        // One row per path per chat: a second staged edit to the same file replaces
        // the first, because the proposal was computed on top of it. Keeping both
        // would offer the user a choice between two versions of which only the
        // newest is coherent.
        let mut tx = db.begin_with(crate::db::WRITE).await?;
        sqlx::query("DELETE FROM staged_edits WHERE chat_id = ?1 AND path = ?2 AND applied_at IS NULL AND discarded_at IS NULL")
            .bind(chat_id)
            .bind(&k)
            .execute(&mut *tx)
            .await?;

        sqlx::query(
            "INSERT INTO staged_edits
               (id, chat_id, zone_id, path, display_path, tool, existed, disk_hash, content, created_at, change_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        )
        .bind(new_id())
        .bind(chat_id)
        .bind(zone_id)
        .bind(&k)
        .bind(&p.display)
        .bind(name)
        .bind(existed)
        .bind(&disk_hash)
        .bind(&p.after)
        .bind(now_ts())
        .bind(&change_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;

        let diff = diffs::file_diff(&k, &p.display, p.before.as_deref(), &p.after);
        added += diff.added;
        removed += diff.removed;
    }
    let paths: Vec<&str> = ps.iter().map(|p| p.display.as_str()).collect();
    Ok(json!({
        "staged": true,
        "path": paths.join(", "),
        "lines_added": added,
        "lines_removed": removed,
        "note": "Review mode is on: this change is queued for the user to review and \
                 has NOT been written to disk. Carry on as if it had — reading this \
                 file returns your staged version — but do not tell the user the file \
                 has been written. Say the change is waiting for their review.",
    })
    .to_string())
}

/// A queued change, with its diff computed at read time so a file edited since
/// staging reads as diverged now rather than as it did then.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StagedEdit {
    pub id: String,
    pub chat_id: String,
    pub zone_id: Option<String>,
    pub path: String,
    pub display_path: String,
    pub tool: String,
    pub created_at: i64,
    /// The file has changed on disk since this was staged, so applying it would
    /// discard that edit.
    pub diverged: bool,
    pub diff: FileDiff,
    /// Shared by the files of one multi-file change, which apply and discard together.
    pub change_id: Option<String>,
}

pub async fn list(db: &SqlitePool, chat_id: &str) -> AppResult<Vec<StagedEdit>> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(String, String, Option<String>, String, String, String, i64, Option<String>, String, Option<String>)> =
        sqlx::query_as(
            "SELECT id, chat_id, zone_id, path, display_path, tool, created_at, disk_hash, content, change_id
               FROM staged_edits WHERE chat_id = ?1 AND applied_at IS NULL AND discarded_at IS NULL
              ORDER BY created_at ASC",
        )
        .bind(chat_id)
        .fetch_all(db)
        .await?;

    let mut out = Vec::with_capacity(rows.len());
    for (id, chat_id, zone_id, path, display_path, tool, created_at, disk_hash, content, change_id) in rows {
        let moved = moved(&path);
        let current = if moved { None } else { std::fs::read_to_string(&path).ok() };
        let diverged = moved || diverged(&disk_hash, &path);
        let diff = diffs::file_diff(&path, &display_path, current.as_deref(), &content);
        out.push(StagedEdit {
            id,
            chat_id,
            zone_id,
            path,
            display_path,
            tool,
            created_at,
            diverged,
            diff,
            change_id,
        });
    }
    Ok(out)
}

/// What applying a staged edit did.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyOutcome {
    pub id: String,
    pub display_path: String,
    /// `applied` · `conflict` · `failed`.
    pub outcome: String,
    pub detail: Option<String>,
}

/// Write a staged edit to disk, optionally only the hunks the user took.
///
/// A file that changed on disk since staging is reported as a conflict and left
/// exactly as found unless `force` — the same rule the revert path follows, for
/// the same reason: discarding the user's own edit is the one failure this
/// whole release exists to prevent.
///
/// The write is checkpointed, so an applied batch is revertible like any turn.
///
/// The files of one change (a multi-file `edit`) go together: one that moved
/// holds them all back, and applying any applies the rest. `hunks` narrows
/// only the named file.
pub async fn apply(
    db: &SqlitePool,
    id: &str,
    hunks: Option<&[usize]>,
    force: bool,
) -> AppResult<ApplyOutcome> {
    Ok(apply_change(db, id, hunks, force).await?.remove(0))
}

/// Where a staged edit stands: 404 if it was never staged (or was replaced by a
/// later one), 409 "already applied" / "already discarded" once it is settled.
async fn require_queued(db: &SqlitePool, id: &str) -> AppResult<()> {
    let row: Option<(bool, bool)> =
        sqlx::query_as("SELECT applied_at IS NOT NULL, discarded_at IS NOT NULL FROM staged_edits WHERE id = ?1")
            .bind(id)
            .fetch_optional(db)
            .await?;
    match row {
        None => Err(AppError::NotFound(format!("staged edit {id}"))),
        Some((true, _)) => Err(AppError::Conflict("already applied".into())),
        Some((_, true)) => Err(AppError::Conflict("already discarded".into())),
        Some(_) => Ok(()),
    }
}

/// [`apply`], with one outcome per file of the change, the named file first,
/// so apply-all can report every file by what happened to it.
pub async fn apply_change(
    db: &SqlitePool,
    id: &str,
    hunks: Option<&[usize]>,
    force: bool,
) -> AppResult<Vec<ApplyOutcome>> {
    require_queued(db, id).await?;
    let siblings: Vec<(String, String, Option<String>, String)> = sqlx::query_as(
        "SELECT id, path, disk_hash, display_path FROM staged_edits
          WHERE applied_at IS NULL AND discarded_at IS NULL AND change_id IS NOT NULL
            AND change_id = (SELECT change_id FROM staged_edits WHERE id = ?1)
          ORDER BY created_at ASC",
    )
    .bind(id)
    .fetch_all(db)
    .await?;
    // "Apply anyway" is for a file someone edited, never for another file than the one that was looked at.
    let (own, own_name): (String, String) = sqlx::query_as("SELECT path, display_path FROM staged_edits WHERE id = ?1").bind(id).fetch_one(db).await?;
    ensure_readable(&own)?;
    if let Some(path) = std::iter::once(&own).chain(siblings.iter().map(|s| &s.1)).find(|p| moved(p)) {
        let detail = format!("{path} leads to another file: a link has taken its place since this change was queued, or it was queued before an update of the app. Nothing was written. Discard the change and ask for it again.");
        let rest = siblings.iter().filter(|s| s.0 != id).map(|s| (s.0.as_str(), &s.3));
        return Ok(std::iter::once((id, &own_name)).chain(rest)
            .map(|(sid, name)| ApplyOutcome { id: sid.into(), display_path: name.clone(), outcome: "failed".into(), detail: Some(detail.clone()) })
            .collect());
    }
    if !force {
        if let Some((_, path, _, _)) = siblings.iter().find(|(_, path, h, _)| diverged(h, path)) {
            let detail = format!(
                "{path} changed on disk after this change was queued — applying would discard \
                 that change, so none of the change's files were written"
            );
            // Every file of the change, the named one first, each held back by the one that moved.
            let (named, rest): (Vec<_>, Vec<_>) = siblings.iter().partition(|s| s.0 == id);
            return Ok(named
                .into_iter()
                .chain(rest)
                .map(|(sid, _, _, dp)| ApplyOutcome { id: sid.clone(), display_path: dp.clone(), outcome: "conflict".into(), detail: Some(detail.clone()) })
                .collect());
        }
    }
    let out = apply_row(db, id, hunks, force).await?;
    let applied = out.outcome == "applied";
    let mut all = vec![out];
    if applied {
        for (sid, _, _, _) in siblings.iter().filter(|(sid, _, _, _)| sid != id) {
            // shortcut: a sibling that fails to write here leaves the change half applied; the checkpoint restores it.
            all.push(apply_row(db, sid, None, force).await?);
        }
    }
    Ok(all)
}

/// Not a value still encrypted under its chat's lock: that must never reach the user's file.
fn ensure_readable(v: &str) -> AppResult<()> {
    match crate::chat_lock::seal::is_sealed(v) {
        true => Err(AppError::Invalid(crate::chat_lock::LOCKED_MESSAGE.into())),
        false => Ok(()),
    }
}

/// The file changed on disk since it was staged with `disk_hash`.
fn diverged(disk_hash: &Option<String>, path: &str) -> bool {
    match (disk_hash, std::fs::read_to_string(path)) {
        (Some(h), Ok(c)) => hash(&c) != *h,
        (Some(_), Err(_)) | (None, Ok(_)) => true,
        // Only no file at all is as it was: one that isn't text is somebody's.
        (None, Err(e)) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

async fn apply_row(
    db: &SqlitePool,
    id: &str,
    hunks: Option<&[usize]>,
    force: bool,
) -> AppResult<ApplyOutcome> {
    let row: Option<(String, String, String, Option<String>, String, Option<String>)> =
        sqlx::query_as(
            "SELECT chat_id, path, display_path, disk_hash, content, zone_id
               FROM staged_edits WHERE id = ?1 AND applied_at IS NULL AND discarded_at IS NULL",
        )
        .bind(id)
        .fetch_optional(db)
        .await?;
    let Some((chat_id, path, display_path, disk_hash, content, zone_id)) = row else {
        return Ok(ApplyOutcome {
            id: id.to_string(),
            display_path: String::new(),
            outcome: "failed".into(),
            detail: Some("no longer queued".into()),
        });
    };

    ensure_readable(&path)?;
    ensure_readable(&content)?;
    let current = std::fs::read_to_string(&path).ok();
    if !force {
        if diverged(&disk_hash, &path) {
            return Ok(ApplyOutcome {
                id: id.to_string(),
                display_path,
                outcome: "conflict".into(),
                detail: Some(
                    "the file changed on disk after this was queued — applying would \
                     discard that change"
                        .into(),
                ),
            });
        }
    }

    let final_content = match hunks {
        Some(sel) => {
            let before = current.clone().unwrap_or_default();
            let all = diffs::diff_hunks(&before, &content);
            // An index past the end used to be dropped, so `[7]` on a new file wrote it empty.
            if let Some(bad) = sel.iter().find(|&&i| i >= all.len()) {
                return Err(AppError::Invalid(format!("this change has {} hunk(s), so there is no hunk {bad}", all.len())));
            }
            if sel.is_empty() {
                return Err(AppError::Invalid("no hunks chosen: pick at least one, or discard the change".into()));
            }
            diffs::apply_hunks(&before, &content, &all, &sel.iter().copied().collect())
        }
        None => content,
    };

    // Applying from the queue is a user action rather than a turn, so it gets a
    // checkpoint of its own — the transcript's "revert" is per turn, and a batch
    // the user applied by hand deserves the same way back.
    let turn = format!("review-{id}");
    let to = crate::checkpoints::named(&path, &display_path);
    let changes = crate::checkpoints::literal("write", &json!({ "path": to.to_string_lossy() }), None);
    // Also when it can't be written: a file that is as it was is no change to undo.
    let write = crate::checkpoints::step(move || {
        if let Some(parent) = to.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        crate::util::atomic::write(&to, final_content.as_bytes())
    });
    let (written, _) = crate::checkpoints::around(db, &chat_id, &turn, zone_id.as_deref(), "write", changes, write).await;
    if let Err(e) = written {
        return Ok(ApplyOutcome {
            id: id.to_string(),
            display_path,
            outcome: "failed".into(),
            detail: Some(e.to_string()),
        });
    }

    sqlx::query("UPDATE staged_edits SET applied_at = ?1 WHERE id = ?2")
        .bind(now_ts())
        .bind(id)
        .execute(db)
        .await?;

    Ok(ApplyOutcome {
        id: id.to_string(),
        display_path,
        outcome: "applied".into(),
        detail: None,
    })
}

/// Drop a staged edit without writing it.
/// The other files of the same change go with it.
/// Discarding one already discarded did what was asked (Ok); one already applied
/// is 409, since its file was written.
pub async fn discard(db: &SqlitePool, id: &str) -> AppResult<()> {
    match require_queued(db, id).await {
        Err(AppError::Conflict(m)) if m == "already discarded" => return Ok(()),
        r => r?,
    }
    sqlx::query(
        "UPDATE staged_edits SET discarded_at = ?2 WHERE applied_at IS NULL AND discarded_at IS NULL AND (id = ?1 OR (change_id IS NOT NULL
           AND change_id = (SELECT change_id FROM staged_edits WHERE id = ?1)))",
    )
        .bind(id)
        .bind(now_ts())
        .execute(db)
        .await?;
    Ok(())
}

/// The chats with changes queued, of those the caller may read: which of a board's many cards to ask about, in one go.
pub async fn chats_waiting(db: &SqlitePool) -> AppResult<Vec<String>> {
    let chats: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT e.chat_id FROM staged_edits e JOIN chats c ON c.id = e.chat_id
          WHERE e.applied_at IS NULL AND e.discarded_at IS NULL AND c.deleting_at IS NULL",
    )
    .fetch_all(db)
    .await?;
    crate::chat_lock::of_open_chats(db, chats, |c| c).await
}

/// Every queued edit in a chat, oldest first — the order they were proposed in,
/// which is the order they have to be applied in when they build on each other.
/// One id per change: applying or discarding it takes the change's other files.
pub async fn ids_for_chat(db: &SqlitePool, chat_id: &str) -> AppResult<Vec<String>> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT id, MIN(created_at) FROM staged_edits WHERE chat_id = ?1 AND applied_at IS NULL AND discarded_at IS NULL
          GROUP BY COALESCE(change_id, id) ORDER BY 2 ASC",
    )
    .bind(chat_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|(id, _)| id).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&pool).await.unwrap();
        pool
    }

    fn workspace(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "mz_review_{tag}_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn anywhere() -> Value {
        json!({ "file_system": { "allowed_roots": [std::env::temp_dir()] } })
    }

    /// With the queue on, a write outside the chat's folders (a key, say) was staged and could be read back, and a near miss quoted the file.
    #[tokio::test]
    async fn a_file_outside_the_chats_folders_is_not_staged_quoted_or_shown() {
        let (dir, db) = (workspace("outside"), pool().await);
        let key = crate::secret_places::test_home().join(".aws/credentials");
        for (name, args) in [
            ("write", json!({ "path": key, "content": "x" })), ("edit", json!({ "path": key, "old_text": "sk-made-up", "new_text": "x" })),
            ("edit", json!({ "path": key, "old_text": "sk-made-uq", "new_text": "x" })), ("edit", json!({ "path": "a.txt", "edits": [{ "path": key, "old_text": "sk-made-uq", "new_text": "x" }] })),
        ] {
            let out = stage_call(&db, "c", None, name, &args, &json!({}), Some(&dir.to_string_lossy())).await.unwrap();
            assert!(out.contains("outside the project directory") && !out.contains("k-made-up"), "{out}");
            let d = preview(&db, "c", name, &args.to_string(), &json!({}), Some(&dir.to_string_lossy())).await.unwrap().unwrap();
            assert!(!format!("{d:?}").contains("k-made-up"), "{d:?}");
        }
        assert!(list(&db, "c").await.unwrap().is_empty());
        stage_call(&db, "c", None, "write", &json!({ "path": "a.txt", "content": "x" }), &json!({}), Some(&dir.to_string_lossy())).await.unwrap();
        assert_eq!(list(&db, "c").await.unwrap().len(), 1);
    }

    /// The prompt shows a diff, not a wall of proposed content — the whole
    /// point of the release.
    #[tokio::test]
    async fn a_pending_write_previews_as_a_diff() {
        let dir = workspace("preview");
        let db = pool().await;
        let file = dir.join("config.toml");
        std::fs::write(&file, "name = \"old\"\nport = 8080\n").unwrap();

        let args = json!({
            "path": file.to_string_lossy(),
            "content": "name = \"new\"\nport = 8080\n",
        });
        let d = preview(&db, "c", "write", &args.to_string(), &anywhere(), None)
            .await
            .unwrap()
            .unwrap();

        assert_eq!(d.change, "modify");
        assert_eq!(d.added, 1);
        assert_eq!(d.removed, 1);
        assert_eq!(d.hunks.len(), 1);

        std::fs::write(&file, "name = \"old\"\r\nport = 8080\r\n").unwrap();
        let d = preview(&db, "c", "write", &args.to_string(), &anywhere(), None).await.unwrap().unwrap();
        assert_eq!((d.added, d.removed), (1, 1), "a file with Windows line ends keeps them");
        std::fs::write(&file, "\u{feff}name = \"old\"\nport = 8080\n").unwrap();
        let args = json!({ "path": file.to_string_lossy(), "content": "name = \"old\"\nport = 80\n" }).to_string();
        let d = preview(&db, "c", "write", &args, &anywhere(), None).await.unwrap().unwrap();
        assert_eq!((d.added, d.removed), (1, 1), "and one with a byte order mark keeps that, so its first line is no change");
        let args = json!({ "path": file.to_string_lossy(), "old_text": "  name = \"old\"\n", "new_text": "  name = \"new\"\n" }).to_string();
        let d = preview(&db, "c", "edit", &args, &anywhere(), None).await.unwrap().unwrap();
        assert_eq!((d.added, d.removed, d.note), (1, 1, None), "an edit of its first line is found past the mark, as the tool finds it");

        // A tool with no reviewable change has no preview rather than an empty one.
        assert!(preview(&db, "c", "bash", "{}", &anywhere(), None).await.unwrap().is_none());
    }

    /// Approving some hunks and not others runs the call against the content
    /// the user agreed to. If this only recorded a preference it would be a
    /// worse lie than not offering the choice.
    #[tokio::test]
    async fn narrowing_writes_only_the_hunks_that_were_taken() {
        let dir = workspace("narrow");
        let db = pool().await;
        let file = dir.join("app.ts");
        let before = (1..=40).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
        std::fs::write(&file, &before).unwrap();

        let mut lines: Vec<String> = before.lines().map(String::from).collect();
        lines[3] = "wanted".into();
        lines[30] = "unwanted".into();
        let after = lines.join("\n");

        let args = json!({ "path": file.to_string_lossy(), "content": after });
        let p = proposal(&db, "c", "write", &args, &anywhere(), None).await.unwrap().unwrap();
        let narrowed = narrow_arguments("write", &args, &p, &[0]);

        let written = narrowed["content"].as_str().unwrap();
        assert!(written.contains("wanted"));
        assert!(!written.contains("unwanted"));
        assert!(written.contains("line 31"));
    }

    /// In review mode a write stages instead of landing, and a later read
    /// returns the staged version — otherwise an agent's second edit would be
    /// computed against content it had already superseded.
    #[tokio::test]
    async fn a_staged_write_does_not_touch_the_disk_but_is_what_the_model_reads() {
        let dir = workspace("stage");
        let db = pool().await;
        let file = dir.join("notes.md");
        std::fs::write(&file, "on disk\n").unwrap();

        let args = json!({ "path": file.to_string_lossy(), "content": "staged version\n" });
        let p = proposal(&db, "c", "write", &args, &anywhere(), None).await.unwrap().unwrap();
        let result = stage(&db, "c", None, "write", &p).await.unwrap();

        assert!(result.contains("\"staged\":true"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "on disk\n");
        assert_eq!(
            staged_content(&db, "c", &file).await.as_deref(),
            Some("staged version\n"),
        );

        // A second edit builds on the staged version, not on the disk.
        let args2 = json!({
            "path": file.to_string_lossy(),
            "old_text": "staged",
            "new_text": "twice staged",
        });
        let p2 = proposal(&db, "c", "edit", &args2, &anywhere(), None).await.unwrap().unwrap();
        assert_eq!(p2[0].after, "twice staged version\n");
        stage(&db, "c", None, "edit", &p2).await.unwrap();

        // One row per path: the newest proposal is the only coherent one.
        let queued = list(&db, "c").await.unwrap();
        assert_eq!(queued.len(), 1);
        assert!(!queued[0].diverged);

        let outcome = apply(&db, &queued[0].id, None, false).await.unwrap();
        assert_eq!(outcome.outcome, "applied");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "twice staged version\n");
        assert!(list(&db, "c").await.unwrap().is_empty());
    }

    /// A hunk that isn't there is refused, not dropped: `[7]` on a new file
    /// used to write it empty (sweep 35).
    #[tokio::test]
    async fn a_hunk_choice_that_isnt_in_the_change_writes_nothing() {
        let dir = workspace("badhunk");
        let db = pool().await;
        let file = dir.join("new.txt");
        let args = json!({ "path": file.to_string_lossy(), "content": "new file\n" });
        let p = proposal(&db, "c", "write", &args, &anywhere(), None).await.unwrap().unwrap();
        stage(&db, "c", None, "write", &p).await.unwrap();
        let id = list(&db, "c").await.unwrap()[0].id.clone();
        assert!(matches!(apply(&db, &id, Some(&[7]), false).await, Err(AppError::Invalid(_))));
        assert!(matches!(apply(&db, &id, Some(&[]), false).await, Err(AppError::Invalid(_))));
        assert!(!file.exists());
        assert!(matches!(apply(&db, "nope", None, false).await, Err(AppError::NotFound(_))));
        assert_eq!(apply(&db, &id, Some(&[0]), false).await.unwrap().outcome, "applied");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new file\n");
    }

    /// An edit that misses the staged version but matches the disk is refused,
    /// not written past the queue.
    #[tokio::test]
    async fn an_edit_matching_only_the_disk_is_refused_not_written() {
        let dir = workspace("fallthrough");
        let db = pool().await;
        let file = dir.join("notes.md");
        std::fs::write(&file, "on disk\n").unwrap();
        let p = file.to_string_lossy().to_string();

        stage_call(&db, "c", None, "write", &json!({ "path": p, "content": "staged\n" }), &anywhere(), None).await.unwrap();
        let out = stage_call(&db, "c", None, "edit", &json!({ "path": p, "old_text": "on disk", "new_text": "x" }), &anywhere(), None)
            .await
            .unwrap();

        assert!(out.contains("\"error\""), "{out}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "on disk\n");
        assert_eq!(staged_content(&db, "c", &file).await.as_deref(), Some("staged\n"));
    }

    /// A file edited on disk after staging is reported, not clobbered.
    #[tokio::test]
    async fn applying_over_an_outside_edit_is_a_conflict() {
        let dir = workspace("conflict");
        let db = pool().await;
        let file = dir.join("shared.txt");
        std::fs::write(&file, "original\n").unwrap();

        let args = json!({ "path": file.to_string_lossy(), "content": "the agent's version\n" });
        let p = proposal(&db, "c", "write", &args, &anywhere(), None).await.unwrap().unwrap();
        stage(&db, "c", None, "write", &p).await.unwrap();

        std::fs::write(&file, "the user's own edit\n").unwrap();

        let queued = list(&db, "c").await.unwrap();
        assert!(queued[0].diverged, "the listing says so before the user clicks");

        let outcome = apply(&db, &queued[0].id, None, false).await.unwrap();
        assert_eq!(outcome.outcome, "conflict");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "the user's own edit\n");

        // Told what it is, the user can still insist.
        let outcome = apply(&db, &queued[0].id, None, true).await.unwrap();
        assert_eq!(outcome.outcome, "applied");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "the agent's version\n");
    }

    /// The second version is built on the first, not on what the user has typed since: it replaced the row, and with it what told the
    /// two apart.
    #[tokio::test]
    async fn queueing_a_file_again_keeps_the_users_edit_made_in_between() {
        let dir = workspace("requeue");
        let db = pool().await;
        let file = dir.join("shared.txt");
        std::fs::write(&file, "original\n").unwrap();
        let queue = |text: &'static str| {
            let (db, args) = (db.clone(), json!({ "path": file.to_string_lossy(), "content": text }));
            async move {
                let p = proposal(&db, "c", "write", &args, &anywhere(), None).await.unwrap().unwrap();
                stage(&db, "c", None, "write", &p).await.unwrap();
            }
        };
        queue("first\n").await;
        std::fs::write(&file, "the user's own edit\n").unwrap();
        queue("second\n").await;
        let queued = list(&db, "c").await.unwrap();
        assert_eq!(queued.len(), 1);
        assert_eq!(apply(&db, &queued[0].id, None, false).await.unwrap().outcome, "conflict");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "the user's own edit\n");
    }

    /// A new file was queued, and one that isn't UTF-8 text has been saved there since.
    #[tokio::test]
    async fn a_file_that_is_not_text_is_not_taken_for_no_file() {
        let dir = workspace("notutf8");
        let db = pool().await;
        let file = dir.join("notes.txt");
        let args = json!({ "path": file.to_string_lossy(), "content": "the agent's\n" });
        let p = proposal(&db, "c", "write", &args, &anywhere(), None).await.unwrap().unwrap();
        stage(&db, "c", None, "write", &p).await.unwrap();
        std::fs::write(&file, b"caf\xe9\n").unwrap();
        let queued = list(&db, "c").await.unwrap();
        assert_eq!(apply(&db, &queued[0].id, None, false).await.unwrap().outcome, "conflict");
        assert_eq!(std::fs::read(&file).unwrap(), b"caf\xe9\n");
    }

    /// A link put where the file or its folder was, once the change was queued: Apply wrote through it, dangling or not.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_change_whose_file_became_a_link_is_not_applied_or_shown() {
        for (tag, folder, there) in [("link_file", false, true), ("link_new", false, false), ("link_folder", true, true)] {
            let (dir, db) = (workspace(tag), pool().await);
            let (sub, kept) = (dir.join("sub"), dir.join("kept"));
            for d in [&sub, &kept] {
                std::fs::create_dir(d).unwrap();
                if there { std::fs::write(d.join("a.txt"), "the user's\n").unwrap(); }
            }
            let args = json!({ "path": sub.join("a.txt"), "content": "the agent's\n" });
            let p = proposal(&db, "c", "write", &args, &anywhere(), None).await.unwrap().unwrap();
            stage(&db, "c", None, "write", &p).await.unwrap();
            let id = list(&db, "c").await.unwrap()[0].id.clone();
            std::fs::rename(&sub, dir.join("old")).unwrap();
            if folder {
                std::os::unix::fs::symlink(&kept, &sub).unwrap();
            } else {
                std::fs::create_dir(&sub).unwrap();
                std::os::unix::fs::symlink(kept.join("a.txt"), sub.join("a.txt")).unwrap();
            }
            for force in [false, true] {
                let out = apply(&db, &id, None, force).await.unwrap();
                assert!(out.outcome == "failed" && out.detail.as_ref().unwrap().contains("leads to another file"), "{tag}: {out:?}");
            }
            assert_eq!(std::fs::read_to_string(kept.join("a.txt")).ok().as_deref(), there.then_some("the user's\n"), "{tag}");
            let shown = list(&db, "c").await.unwrap();
            assert!(shown[0].diverged && !format!("{:?}", shown[0].diff).contains("the user's"), "{tag}: {:?}", shown[0].diff);
        }
    }

    /// One that can't be written stays queued, and is no change to undo.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_change_that_cannot_be_written_leaves_no_record() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, db) = (workspace("unwritable"), pool().await);
        crate::checkpoints::set_store_root(dir.join("store"));
        let file = dir.join("a.txt");
        std::fs::write(&file, "one\n").unwrap();
        stage_call(&db, "c", None, "write", &json!({ "path": file.to_string_lossy(), "content": "two\n" }), &anywhere(), None).await.unwrap();
        let id = list(&db, "c").await.unwrap()[0].id.clone();
        let mode = |m| std::fs::set_permissions(&file, std::fs::Permissions::from_mode(m)).unwrap();
        mode(0o444);
        assert_eq!(apply(&db, &id, None, false).await.unwrap().outcome, "failed");
        mode(0o644);
        assert!(crate::checkpoints::list_for_chat(&db, "c").await.unwrap().is_empty());
        assert_eq!(apply(&db, &id, None, false).await.unwrap().outcome, "applied");
        assert_eq!(crate::checkpoints::list_for_chat(&db, "c").await.unwrap().len(), 1);
    }

    /// However the model spells it, the queue holds the file itself, says where it is, and applying it can be undone.
    #[tokio::test]
    async fn a_file_named_another_way_is_queued_applied_and_undone() {
        let (db, dir) = (pool().await, workspace("spelled").join("proj"));
        std::fs::create_dir_all(&dir).unwrap();
        crate::checkpoints::set_store_root(dir.with_file_name("store"));
        let (project, file) = (dir.to_str(), dir.join("a.txt"));
        for path in ["~/a.txt", "/a.txt", "proj/a.txt", "a.txt"] {
            for (name, args) in [("write", json!({ "path": path, "content": "two\n" })), ("edit", json!({ "path": path, "old_text": "one", "new_text": "two" }))] {
                std::fs::write(&file, "one\n").unwrap();
                let shown = preview(&db, "c", name, &args.to_string(), &json!({}), project).await.unwrap().unwrap();
                assert_eq!((shown.display_path.as_str(), Path::new(&shown.path)), ("a.txt", file.as_path()));
                stage_call(&db, "c", None, name, &args, &json!({}), project).await.unwrap();
                let queued = list(&db, "c").await.unwrap();
                assert_eq!((queued.len(), queued[0].path.as_str(), queued[0].display_path.as_str()), (1, key(&file).as_str(), "a.txt"), "{name} {path}");
                assert_eq!(apply(&db, &queued[0].id, None, false).await.unwrap().outcome, "applied");
                assert_eq!(std::fs::read_to_string(&file).unwrap(), "two\n");
                let done = crate::checkpoints::list_for_chat(&db, "c").await.unwrap().into_iter().find(|c| c.files.iter().any(|f| !f.undone)).unwrap();
                crate::checkpoints::restore(&db, &done.id, None, false).await.unwrap();
                assert_eq!(std::fs::read_to_string(&file).unwrap(), "one\n", "{name} {path}");
            }
        }
    }

    /// Changes queued before real paths were stored, by the name the tool was given.
    #[tokio::test]
    async fn a_change_queued_before_the_update_applies_unless_its_path_goes_through_a_link() {
        for (real, older) in [(r"\\?\C:\Users\X\Code\A.txt", "c:/users/x/code/a.txt"), (r"\\?\UNC\srv\share\A.txt", "//srv/share/a.txt"), (r"C:\Users\X\a.txt", "c:/users/x/a.txt")] {
            assert_eq!(key_text(Path::new(real), true), older);
        }
        let (dir, db) = (crate::own_data::real(&workspace("older")), pool().await);
        std::fs::create_dir(dir.join("real")).unwrap();
        let row = |id: &'static str, path: PathBuf| {
            sqlx::query("INSERT INTO staged_edits (id, chat_id, path, display_path, tool, existed, content, created_at) VALUES (?1, 'c', ?2, 'a.txt', 'write', 0, 'x', 0)").bind(id).bind(path.to_string_lossy().replace('\\', "/")).execute(&db)
        };
        row("plain", dir.join("real/a.txt")).await.unwrap();
        assert_eq!(apply(&db, "plain", None, false).await.unwrap().outcome, "applied");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("real"), dir.join("link")).unwrap();
            row("linked", dir.join("link/b.txt")).await.unwrap();
            let out = apply(&db, "linked", None, true).await.unwrap();
            assert!(out.outcome == "failed" && out.detail.unwrap().contains("queued before an update") && !dir.join("real/b.txt").exists());
        }
    }

    #[tokio::test]
    async fn chats_waiting_names_only_open_chats_with_changes_queued() {
        let db = pool().await;
        sqlx::query("INSERT INTO chats (id, title, lock_kind, deleting_at, created_at, updated_at) VALUES ('w-two', 't', NULL, NULL, 0, 0), ('w-none', 't', NULL, NULL, 0, 0), ('w-done', 't', NULL, NULL, 0, 0), ('w-shut', 't', 'chat', NULL, 0, 0), ('w-gone', 't', NULL, 1, 0, 0)").execute(&db).await.unwrap();
        for (id, chat, applied) in [("1", "w-two", None), ("2", "w-two", None), ("3", "w-done", Some(1)), ("4", "w-shut", None), ("5", "w-gone", None)] {
            sqlx::query("INSERT INTO staged_edits (id, chat_id, path, display_path, tool, existed, content, created_at, applied_at) VALUES (?1, ?2, 'p', 'p', 'write', 0, '', 0, ?3)").bind(id).bind(chat).bind(applied).execute(&db).await.unwrap();
        }
        assert_eq!(chats_waiting(&db).await.unwrap(), ["w-two"]);
    }

    /// An edit whose one file is named only on its blocks still names that
    /// file once narrowed to some hunks; it used to lose its path and fail.
    #[tokio::test]
    async fn a_narrowed_edit_keeps_a_path_named_only_on_its_blocks() {
        let dir = workspace("narrow_block_path");
        let db = pool().await;
        let a = dir.join("a.txt");
        std::fs::write(&a, "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\n").unwrap();
        let p = a.to_string_lossy().to_string();
        let args = json!({ "edits": [
            { "path": p, "old_text": "one", "new_text": "ONE" },
            { "path": p, "old_text": "ten", "new_text": "TEN" },
        ]});
        let ps = proposal(&db, "c", "edit", &args, &anywhere(), None).await.unwrap().unwrap();
        let narrowed = narrow_arguments("edit", &args, &ps, &[0]);
        let groups = crate::tools::filesystem::edit_groups(&narrowed);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].0, p, "{narrowed}");
        let r = crate::tools::filesystem::resolve_edit_args(&std::fs::read_to_string(&a).unwrap(), &groups[0].1).unwrap();
        assert!(r.updated.starts_with("ONE\n") && r.updated.ends_with("ten\n"), "{}", r.updated);
    }

    /// One multi-file edit: one approval preview naming every file, one change
    /// in the queue, and discarding any of its files drops them all.
    #[tokio::test]
    async fn a_multi_file_edit_previews_and_queues_as_one_change() {
        let dir = workspace("multi");
        let db = pool().await;
        let (a, b) = (dir.join("a.txt"), dir.join("b.txt"));
        std::fs::write(&a, "a\n").unwrap();
        std::fs::write(&b, "b\n").unwrap();
        let args = json!({ "edits": [
            { "path": a.to_string_lossy(), "old_text": "a", "new_text": "A" },
            { "path": b.to_string_lossy(), "old_text": "b", "new_text": "B" },
        ]});

        let d = preview(&db, "c", "edit", &args.to_string(), &anywhere(), None).await.unwrap().unwrap();
        assert_eq!(d.hunks.len(), 2);
        assert_eq!((d.added, d.removed), (2, 2));
        let files: Vec<_> = d.hunks.iter().map(|h| h.file.clone().unwrap()).collect();
        assert_eq!(files, vec![a.to_string_lossy().to_string(), b.to_string_lossy().to_string()]);

        // Taking only the second hunk changes only the second file.
        let ps = proposal(&db, "c", "edit", &args, &anywhere(), None).await.unwrap().unwrap();
        let narrowed = narrow_arguments("edit", &args, &ps, &[1]);
        assert_eq!(narrowed["edits"].as_array().unwrap().len(), 1);
        assert_eq!(narrowed["edits"][0]["new_text"], "B\n");

        stage(&db, "c", None, "edit", &ps).await.unwrap();
        assert_eq!(list(&db, "c").await.unwrap().len(), 2);
        assert_eq!(ids_for_chat(&db, "c").await.unwrap().len(), 1, "one change");
        let first = list(&db, "c").await.unwrap()[0].id.clone();
        discard(&db, &first).await.unwrap();
        assert!(list(&db, "c").await.unwrap().is_empty(), "both files go");

        // Applying one applies both.
        stage(&db, "c", None, "edit", &ps).await.unwrap();
        let id = ids_for_chat(&db, "c").await.unwrap()[0].clone();
        assert_eq!(apply(&db, &id, None, false).await.unwrap().outcome, "applied");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "A\n");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "B\n");
    }

    /// Discarding leaves the disk alone and empties the queue.
    #[tokio::test]
    async fn discarding_a_staged_edit_writes_nothing() {
        let dir = workspace("discard");
        let db = pool().await;
        let file = dir.join("draft.txt");
        std::fs::write(&file, "keep me\n").unwrap();

        let args = json!({ "path": file.to_string_lossy(), "content": "replace me\n" });
        let p = proposal(&db, "c", "write", &args, &anywhere(), None).await.unwrap().unwrap();
        stage(&db, "c", None, "write", &p).await.unwrap();

        let queued = list(&db, "c").await.unwrap();
        discard(&db, &queued[0].id).await.unwrap();

        assert!(list(&db, "c").await.unwrap().is_empty());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "keep me\n");
    }

    /// A settled edit says how it settled (409) rather than "failed" or 404, and
    /// apply-all reports every file of a multi-file change by what happened to it.
    #[tokio::test]
    async fn a_settled_edit_says_so_and_a_change_reports_each_file() {
        let dir = workspace("settled");
        let db = pool().await;
        let (a, b, c) = (dir.join("a.txt"), dir.join("b.txt"), dir.join("c.txt"));
        for f in [&a, &b, &c] {
            std::fs::write(f, "x\n").unwrap();
        }
        fn conflict<T: std::fmt::Debug>(r: AppResult<T>) -> String {
            match r {
                Err(AppError::Conflict(m)) => m,
                other => panic!("expected 409, got {other:?}"),
            }
        }
        let args = json!({ "edits": [
            { "path": a.to_string_lossy(), "old_text": "x", "new_text": "A" },
            { "path": b.to_string_lossy(), "old_text": "x", "new_text": "B" },
        ]});
        let ps = proposal(&db, "c", "edit", &args, &anywhere(), None).await.unwrap().unwrap();
        stage(&db, "c", None, "edit", &ps).await.unwrap();
        let ids: Vec<String> = list(&db, "c").await.unwrap().into_iter().map(|e| e.id).collect();

        // A file of the change moved: both files are reported as held back.
        std::fs::write(&b, "x by hand\n").unwrap();
        let held = apply_change(&db, &ids[0], None, false).await.unwrap();
        assert_eq!(held.iter().map(|o| (o.id.as_str(), o.outcome.as_str())).collect::<Vec<_>>(), vec![(ids[0].as_str(), "conflict"), (ids[1].as_str(), "conflict")]);

        let done = apply_change(&db, &ids[0], None, true).await.unwrap();
        assert_eq!(done.iter().map(|o| (o.id.as_str(), o.outcome.as_str())).collect::<Vec<_>>(), vec![(ids[0].as_str(), "applied"), (ids[1].as_str(), "applied")]);
        assert!(done[1].display_path.ends_with("b.txt"));
        assert_eq!(conflict(apply(&db, &ids[0], None, false).await), "already applied");
        assert_eq!(conflict(apply(&db, &ids[1], None, false).await), "already applied", "written with its change");
        assert_eq!(conflict(discard(&db, &ids[1]).await), "already applied");

        let one = json!({ "path": c.to_string_lossy(), "content": "C\n" });
        let p = proposal(&db, "c", "write", &one, &anywhere(), None).await.unwrap().unwrap();
        stage(&db, "c", None, "write", &p).await.unwrap();
        let cid = list(&db, "c").await.unwrap()[0].id.clone();
        discard(&db, &cid).await.unwrap();
        discard(&db, &cid).await.unwrap();
        assert_eq!(conflict(apply(&db, &cid, None, false).await), "already discarded");
        assert_eq!(std::fs::read_to_string(&c).unwrap(), "x\n");
        assert!(list(&db, "c").await.unwrap().is_empty());
        assert!(matches!(apply(&db, "nope", None, false).await, Err(AppError::NotFound(_))));
        assert!(matches!(discard(&db, "nope").await, Err(AppError::NotFound(_))));
    }
}
