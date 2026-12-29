//! Markdown mirror (0.7.2). When the user enables "Export as markdown" in
//! Settings → Data, every chat is mirrored to a `.md` file on disk under a
//! configurable directory and kept in sync on each message save. Zone configs
//! are written alongside as individual JSON files in a `zones/` subdirectory.
//! The format matches the manual Markdown export (see `src/lib/export.ts`):
//! YAML frontmatter + `## Who · timestamp` message blocks, so a mirrored file
//! can be read back into the DB via [`import_chat_from_markdown`].
//!
//! The live mirror is best-effort: a write failure logs a warning but never
//! blocks the message engine. Files are keyed by chat id (filename suffix
//! `--<chat_id>.md`) so a title change renames cleanly without orphaning.

use crate::commands::{new_id, now_ts};
use crate::db::models::{Chat, Message, Zone};
use crate::error::AppResult;
use crate::llm::types::ContentPart;
use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{new_debouncer, DebounceEventResult, Debouncer};
use serde_json::Value;
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};
use tokio::sync::Mutex;

use crate::state::AppState;

use crate::commands::chats::CHAT_COLS;
const MSG_COLS: &str =
    "id, chat_id, role, content, tool_calls, tool_call_id, reasoning, zone_id, active_zone_id, edited, created_at, consult_id, recalled_memories";
use crate::db::models::ZONE_COLS;

/// Resolved mirror configuration. Present only when the feature is on and an
/// output directory is set.
struct MirrorConfig {
    dir: PathBuf,
}

/// Parsed `app_settings` JSON, if any.
async fn app_settings_json(db: &SqlitePool) -> Option<Value> {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
        .fetch_optional(db)
        .await
        .ok()
        .flatten();
    raw.and_then(|s| serde_json::from_str::<Value>(&s).ok())
}

/// Read the mirror config from `app_settings`. Returns `None` when the feature
/// is disabled or no output directory is configured (the common case), so
/// callers cheaply no-op.
async fn read_config(db: &SqlitePool) -> Option<MirrorConfig> {
    let v = app_settings_json(db).await?;
    if !v.get("markdownMirrorEnabled").and_then(Value::as_bool).unwrap_or(false) {
        return None;
    }
    let dir = v
        .get("markdownMirrorDir")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    Some(MirrorConfig { dir: PathBuf::from(dir) })
}

// ─── Markdown rendering (mirrors src/lib/export.ts buildChatMarkdown) ─────────

/// Visible text of a stored message: the `text` parts only. Hidden
/// context-injection parts are intentionally excluded, matching the export.
fn visible_text(content_json: &str) -> String {
    let parts: Vec<ContentPart> = serde_json::from_str(content_json).unwrap_or_default();
    parts
        .iter()
        .filter_map(|p| match p {
            ContentPart::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n")
        .trim()
        .to_string()
}

/// Count of visible image parts (hidden images excluded).
fn image_count(content_json: &str) -> usize {
    let parts: Vec<ContentPart> = serde_json::from_str(content_json).unwrap_or_default();
    parts.iter().filter(|p| matches!(p, ContentPart::ImageUrl { .. })).count()
}

/// ISO-8601 timestamp for frontmatter dates.
fn fmt_iso(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.to_rfc3339())
        .unwrap_or_default()
}

/// Human-readable local timestamp for message-block headers.
fn fmt_date(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| {
            let local: chrono::DateTime<chrono::Local> = d.into();
            local.format("%Y-%m-%d %H:%M:%S").to_string()
        })
        .unwrap_or_default()
}

/// The name of a chat's file, from its title in any script. The id, "(your edit …)" and ".md" go after it.
fn slugify(title: &str) -> String {
    Some(crate::util::names::slug(title, 60)).filter(|s| !s.is_empty()).unwrap_or_else(|| "chat".into())
}

/// The same as apps before 0.23.15 make it: a file with this name keeps it.
fn old_slugify(title: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in title.trim().to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    let slug = out.trim_matches('-').chars().take(60).collect::<String>();
    if slug.is_empty() { "chat".to_string() } else { slug }
}

/// Quote a YAML scalar if it could confuse a parser (matches export.ts `q`).
fn yaml_quote(v: &str) -> String {
    if v.chars().any(|c| ":#[]{}&*!|>'\"%@`\n\r".contains(c)) {
        serde_json::to_string(v).unwrap_or_else(|_| v.to_string())
    } else {
        v.to_string()
    }
}

/// Build the full Markdown document for one chat.
fn build_markdown(
    chat: &Chat,
    messages: &[Message],
    zone_name: Option<&str>,
    zone_model: Option<&str>,
    project_name: Option<&str>,
    tags: &[String],
    zones_by_id: &HashMap<String, String>,
    asks_first: bool,
) -> String {
    let title = if chat.title.is_empty() { "Untitled chat" } else { &chat.title };
    let mut fm: Vec<String> = vec!["---".into()];
    fm.push(format!("title: {}", yaml_quote(title)));
    fm.push(format!("chat_id: {}", chat.id));
    if asks_first { fm.push("asks_first: always".into()); } // Run once (docs/TRIGGERS.md); a file read back can begin it, never end it
    if let Some(z) = zone_name { fm.push(format!("zone: {}", yaml_quote(z))); }
    if let Some(m) = zone_model { fm.push(format!("model: {}", yaml_quote(m))); }
    if let Some(p) = project_name { fm.push(format!("project: {}", yaml_quote(p))); }
    if !tags.is_empty() {
        let joined = tags.iter().map(|t| yaml_quote(t)).collect::<Vec<_>>().join(", ");
        fm.push(format!("tags: [{joined}]"));
    }
    fm.push(format!("created: {}", fmt_iso(chat.created_at)));
    fm.push(format!("updated: {}", fmt_iso(chat.updated_at)));
    fm.push(format!("exported: {}", fmt_iso(now_ts())));
    fm.push("---".into());
    fm.push(String::new());

    let mut body: Vec<String> = vec![format!("# {title}"), String::new()];
    for m in messages {
        if m.role != "user" && m.role != "assistant" {
            continue;
        }
        let text = visible_text(&m.content);
        let images = image_count(&m.content);
        if text.is_empty() && images == 0 {
            continue;
        }
        let who = if m.role == "user" {
            "User".to_string()
        } else {
            let zid = m.zone_id.as_ref().or(m.active_zone_id.as_ref());
            zid.and_then(|z| zones_by_id.get(z))
                .map(|s| s.as_str())
                .or(zone_name)
                .unwrap_or("Assistant")
                .to_string()
        };
        body.push(format!("## {who} · {}", fmt_date(m.created_at)));
        body.push(String::new());
        if !text.is_empty() {
            body.push(escape_turn_headers(&text));
            body.push(String::new());
        }
        if images > 0 {
            body.push(format!("_{images} image{} attached_", if images == 1 { "" } else { "s" }));
            body.push(String::new());
        }
    }

    format!("{}{}\n", fm.join("\n"), body.join("\n").trim_end())
}

/// One chat as the mirror writes it: front matter, then each visible turn
/// (`GET /api/chats/:id/markdown`, the window's Export → Markdown for an agent).
/// None for a chat that isn't there.
pub async fn chat_markdown(db: &SqlitePool, chat_id: &str) -> AppResult<Option<String>> {
    let chat = sqlx::query_as::<_, Chat>(&format!("SELECT {CHAT_COLS} FROM chats WHERE id = ?1"))
        .bind(chat_id)
        .fetch_optional(db)
        .await?;
    match chat {
        Some(chat) => Ok(Some(chat_markdown_of(db, &chat).await?)),
        None => Ok(None),
    }
}

async fn chat_markdown_of(db: &SqlitePool, chat: &Chat) -> AppResult<String> {
    let chat_id = chat.id.as_str();
    let messages = sqlx::query_as::<_, Message>(&format!(
        "SELECT {MSG_COLS} FROM messages WHERE chat_id = ?1 AND zone_id IS NULL ORDER BY created_at ASC"
    ))
    .bind(chat_id)
    .fetch_all(db)
    .await?;

    let (zone_name, zone_model) = match &chat.zone_id {
        Some(zid) => sqlx::query_as::<_, (String, String)>("SELECT name, model FROM zones WHERE id = ?1")
            .bind(zid)
            .fetch_optional(db)
            .await?
            .map(|(n, m)| (Some(n), Some(m)))
            .unwrap_or((None, None)),
        None => (None, None),
    };

    let project_name: Option<String> = match &chat.project_id {
        Some(pid) => sqlx::query_scalar("SELECT name FROM projects WHERE id = ?1")
            .bind(pid)
            .fetch_optional(db)
            .await?,
        None => None,
    };

    let tags: Vec<String> = sqlx::query_scalar(
        "SELECT t.name FROM tags t JOIN chat_tags ct ON ct.tag_id = t.id WHERE ct.chat_id = ?1 ORDER BY t.name",
    )
    .bind(chat_id)
    .fetch_all(db)
    .await
    .unwrap_or_default();

    let zones_by_id: HashMap<String, String> =
        sqlx::query_as::<_, (String, String)>("SELECT id, name FROM zones")
            .fetch_all(db)
            .await
            .unwrap_or_default()
            .into_iter()
            .collect();

    Ok(build_markdown(
        chat,
        &messages,
        zone_name.as_deref(),
        zone_model.as_deref(),
        project_name.as_deref(),
        &tags,
        &zones_by_id,
        crate::triggers::restart::asks_how(db, chat_id).await == Some("always"),
    ))
}

// ─── Writing ─────────────────────────────────────────────────────────────────

/// Best-effort mirror of one chat, and of the `zones/` exports. Logs and swallows any error so it never
/// blocks the message engine.
pub async fn mirror_chat_best_effort(db: &SqlitePool, chat_id: &str) {
    let Some(cfg) = read_config(db).await else { return };
    // A turn waits for this: a folder that doesn't answer (macOS asking, a network disk gone) must not hold it.
    if !crate::util::folder_read::probe(&cfg.dir).await {
        tracing::warn!("markdown mirror skipped for chat {chat_id}: {} is not answering", cfg.dir.display());
        return;
    }
    let recreated = !cfg.dir.is_dir();
    let done = match mirror_chat(db, &cfg.dir, chat_id).await {
        Ok(true) => mirror_zones(db, &cfg.dir).await,
        other => other.map(|_| ()),
    };
    if let Err(e) = done {
        tracing::warn!("markdown mirror failed for chat {chat_id}: {e}");
    }
    drop_locked(db, &cfg.dir).await;
    // A folder deleted while the app runs is made again by this write, but the
    // watch went with the old one: watch the new one too, so edits there sync.
    if recreated && cfg.dir.is_dir() {
        resync().await;
    }
}

/// Mirror one chat to disk; false when it is one that stays out. Rewrites the whole file
/// from current DB state, so it's always correct regardless of which save
/// triggered it.
async fn mirror_chat(db: &SqlitePool, dir: &Path, chat_id: &str) -> AppResult<bool> {
    let chat = sqlx::query_as::<_, Chat>(&format!("SELECT {CHAT_COLS} FROM chats WHERE id = ?1"))
        .bind(chat_id)
        .fetch_optional(db)
        .await?;
    let Some(chat) = chat else { return Ok(false); }; // deleted out from under us

    // Subchats are an implementation detail (sub-agent transcripts), not
    // user-facing conversations — skip them from the mirror.
    if chat.initiated_by_zone_id.is_some() {
        return Ok(false);
    }
    // The mirror is plain text in a folder the user may sync elsewhere; a
    // locked chat stays out of it (locking removes its file, see `chat_lock`).
    if crate::chat_lock::lock_root(db, chat_id).await?.is_some() {
        return Ok(false);
    }

    let md = chat_markdown_of(db, &chat).await?;
    write_chat_file(dir, &chat.id, &chat.title, &md)?;
    Ok(true)
}

/// Write a chat's `.md`, removing any stale file for the same chat id first (so
/// a title change renames cleanly rather than leaving an orphan).
fn write_chat_file(dir: &Path, chat_id: &str, title: &str, md: &str) -> AppResult<()> {
    std::fs::create_dir_all(dir)?;
    let suffix = format!("--{chat_id}.md");
    // An older app writing to the same (synced) folder makes the old name again each time: two names would take turns.
    let old = format!("{}{suffix}", old_slugify(title));
    let target = if dir.join(&old).is_file() { old } else { format!("{}{suffix}", slugify(title)) };
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.ends_with(&suffix) && *name != *target && entry.path().is_file() {
                keep_edited(&entry.path(), md)?;
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    let path = dir.join(target);
    keep_edited(&path, md)?;
    let md = stamped(md);
    // Record the content we're about to write so the watcher can tell our own
    // write apart from an external edit and skip the round-trip (0.7.2 two-way).
    note_written(&path, &md);
    crate::util::atomic::write(&path, md.as_bytes())?;
    Ok(())
}

/// What a kept copy of the user's version has after the chat's file name. It doesn't end as a chat's file does, so
/// nothing reads it back; the chat id is in it, so it goes when the chat is deleted or locked.
const KEPT: &str = " (your edit ";

/// A chat's file someone changed since the app wrote it, and the chat doesn't say so (edited while the app was closed,
/// a turn added): move it to a name of its own before `md`, the chat now, is written over it. The same words again take the
/// same name.
fn keep_edited(path: &Path, md: &str) -> std::io::Result<()> {
    let bytes = match std::fs::read(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        read => read?,
    };
    let src = String::from_utf8_lossy(&bytes);
    let recoded = matches!(src, std::borrow::Cow::Owned(_)); // the app writes UTF-8 only
    let src = src.strip_prefix('\u{feff}').unwrap_or(&src);
    if !(recoded || edited_since(src)) || was_our_write(path, src) {
        return Ok(());
    }
    let words = said(src, &[]);
    if !recoded && said(md, &[]).starts_with(&words) {
        return Ok(()); // the chat has all of it: taken in before a restart, and gone on since
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    std::fs::rename(path, path.with_file_name(format!("{stem}{KEPT}{}).md", &digest(&words.join("\n"))[..8])))
}

/// Line ends don't count: editors and sync tools change them, and a message can hold `\r\n` itself.
fn digest(md: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(md.replace('\r', "").as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// `md` with a line in its front matter that shows the file is as the app wrote it.
fn stamped(md: &str) -> String {
    md.replacen("---\n", &format!("---\nwritten: {}\n", digest(md)), 1)
}

/// Was this file changed after the app wrote it? One without the line (written before 0.23.12) can't say, so no.
fn edited_since(src: &str) -> bool {
    let src = src.replace('\r', "");
    let Some((sum, rest)) = src.strip_prefix("---\nwritten: ").and_then(|s| s.split_once('\n')) else { return false };
    sum.trim() != digest(&format!("---\n{rest}"))
}

/// Export every zone config as `zones/<zone_id>.json` alongside the chats.
async fn mirror_zones(db: &SqlitePool, dir: &Path) -> AppResult<()> {
    let zones = sqlx::query_as::<_, Zone>(&format!("SELECT {ZONE_COLS} FROM zones WHERE chat_id IS NULL"))
        .fetch_all(db)
        .await?;
    let zdir = dir.join("zones");
    std::fs::create_dir_all(&zdir)?;
    for z in &zones {
        let (path, json) = (zdir.join(format!("{}.json", z.id)), serde_json::to_string_pretty(z)?);
        if std::fs::read(&path).ok().as_deref() != Some(json.as_bytes()) {
            crate::util::atomic::write(&path, json.as_bytes())?;
        }
    }
    Ok(())
}

/// Remove a chat's mirrored `.md`, and any version of it kept (called when the chat is deleted).
pub async fn unmirror_chat_best_effort(db: &SqlitePool, chat_id: &str) {
    let _ = unmirror_chat(db, chat_id).await;
}

/// Remove a chat's mirrored `.md`, naming each file that could not be removed
/// (a read-only folder, say): a lock has to say when its plain-text copy stays.
pub async fn unmirror_chat(db: &SqlitePool, chat_id: &str) -> Vec<String> {
    let Some(cfg) = read_config(db).await else { return Vec::new() };
    remove_chat_files(&cfg.dir, chat_id)
}

/// Remove the files of chats that were locked while the folder was away (a disk unplugged, say).
async fn drop_locked(db: &SqlitePool, dir: &Path) {
    let locked = crate::chat_lock::locked_chats(db).await.unwrap_or_default();
    if locked.is_empty() {
        return;
    }
    let names: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    for (id, _) in locked.iter().filter(|(id, _)| names.iter().any(|n| n.contains(id.as_str()))) {
        for stuck in remove_chat_files(dir, id) {
            tracing::warn!("a locked chat's file could not be removed: {stuck}");
        }
    }
}

/// How many of the user's own versions of a chat's file (and with `branches` of its branches') are kept in the mirror
/// folder: a lock or a delete takes them along, and its prompt says so.
#[tauri::command(root = "crate")]
pub async fn kept_edits(state: State<'_, AppState>, chat_id: String, branches: Option<bool>) -> AppResult<usize> {
    let Some(cfg) = read_config(&state.db).await else { return Ok(0) };
    let ids: Vec<String> = sqlx::query_scalar(
        "WITH RECURSIVE under(id) AS (SELECT ?1 UNION SELECT c.id FROM chats c JOIN under u ON c.parent_chat_id = u.id WHERE ?2) SELECT id FROM under",
    )
    .bind(&chat_id)
    .bind(branches.unwrap_or(false))
    .fetch_all(&state.db)
    .await?;
    Ok(count_kept(&cfg.dir, &ids))
}

fn count_kept(dir: &Path, ids: &[String]) -> usize {
    let marks: Vec<String> = ids.iter().map(|id| format!("--{id}{KEPT}")).collect();
    let names = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned());
    names.filter(|n| marks.iter().any(|m| n.contains(m))).count()
}

fn remove_chat_files(dir: &Path, chat_id: &str) -> Vec<String> {
    let (suffix, kept) = (format!("--{chat_id}.md"), format!("--{chat_id}{KEPT}"));
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() }; // no folder, no copy
    rd.flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name.ends_with(&suffix) || name.contains(&kept)
        })
        .filter_map(|e| std::fs::remove_file(e.path()).err().map(|err| format!("{} ({err})", e.path().display())))
        .collect()
}

/// The app's own files in a mirror folder: `<slug>--<chat id>.md` for a chat
/// this database has, and `zones/<zone id>.json` for a zone it has. Anything
/// else in the folder is the user's and is never listed.
fn own_files(dir: &Path, chat_ids: &std::collections::HashSet<String>, zone_ids: &std::collections::HashSet<String>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let id = name.strip_suffix(".md").and_then(|n| n.rsplit_once("--")).map(|(_, id)| id);
        if id.is_some_and(|id| chat_ids.contains(id)) && e.path().is_file() {
            out.push(e.path());
        }
    }
    for e in std::fs::read_dir(dir.join("zones")).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if name.strip_suffix(".json").is_some_and(|id| zone_ids.contains(id)) && e.path().is_file() {
            out.push(e.path());
        }
    }
    out
}

async fn own_files_in(db: &SqlitePool, dir: &str) -> AppResult<Vec<PathBuf>> {
    let dir = dir.trim();
    if dir.is_empty() {
        return Ok(Vec::new());
    }
    // Never the folder in use: its copies are the live mirror, not leftovers.
    if let Some(cfg) = read_config(db).await {
        let same = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
            (Ok(a), Ok(b)) => a == b,
            _ => a == b,
        };
        if same(&cfg.dir, Path::new(dir)) {
            return Err(crate::error::AppError::Other("That is the folder chats are mirrored to now.".into()));
        }
    }
    let chats: std::collections::HashSet<String> = sqlx::query_scalar("SELECT id FROM chats").fetch_all(db).await?.into_iter().collect();
    let zones: std::collections::HashSet<String> = sqlx::query_scalar("SELECT id FROM zones").fetch_all(db).await?.into_iter().collect();
    Ok(own_files(Path::new(dir), &chats, &zones))
}

// ─── Commands ────────────────────────────────────────────────────────────────

/// How many of the app's copies a folder the mirror used to write to still
/// holds — asked after the mirror moves, so Settings can offer to clean up.
#[tauri::command(root = "crate")]
pub async fn old_mirror_copies(state: State<'_, AppState>, dir: String) -> AppResult<usize> {
    Ok(own_files_in(&state.db, &dir).await?.len())
}

/// Delete the app's copies from a folder the mirror used to write to: each
/// chat's `.md` and the zone exports, then `zones/` and the folder itself if
/// that leaves them empty. The user's own files there are left alone.
#[tauri::command(root = "crate")]
pub async fn delete_old_mirror_copies(state: State<'_, AppState>, dir: String) -> AppResult<usize> {
    let files = own_files_in(&state.db, &dir).await?;
    let mut deleted = 0;
    for f in &files {
        if std::fs::remove_file(f).is_ok() {
            deleted += 1;
        }
    }
    let dir = Path::new(dir.trim());
    let _ = std::fs::remove_dir(dir.join("zones")); // only succeeds when empty
    let _ = std::fs::remove_dir(dir);
    Ok(deleted)
}

/// Re-mirror every chat (plus the zone exports). Invoked when the user turns
/// the feature on or changes the output directory, so existing chats are
/// written out immediately rather than only on their next message.
#[tauri::command(root = "crate")]
pub async fn mirror_all_chats(state: State<'_, AppState>) -> AppResult<usize> {
    let Some(cfg) = read_config(&state.db).await else { return Ok(0); };
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM chats WHERE initiated_by_zone_id IS NULL ORDER BY created_at ASC",
    )
    .fetch_all(&state.db)
    .await?;
    let recreated = !cfg.dir.is_dir();
    for id in &ids {
        if let Err(e) = mirror_chat(&state.db, &cfg.dir, id).await {
            tracing::warn!("markdown mirror failed for chat {id}: {e}");
        }
    }
    mirror_zones(&state.db, &cfg.dir).await?;
    if recreated {
        resync().await;
    }
    Ok(ids.len())
}

// ─── Import (read a `.md` chat file back into the DB) ─────────────────────────

/// Strip surrounding quotes from a frontmatter value (JSON-quoted by `yaml_quote`).
fn unquote(v: &str) -> String {
    let v = v.trim();
    if v.starts_with('"') {
        if let Ok(s) = serde_json::from_str::<String>(v) {
            return s;
        }
    }
    v.to_string()
}

/// Parsed pieces of a mirrored markdown file.
struct ParsedChat {
    title: String,
    zone: Option<String>,
    project: Option<String>,
    messages: Vec<(String, String)>, // (role, text)
    /// When each of `messages` was, where its header can be read.
    dates: Vec<Option<i64>>,
    created: Option<i64>,
    asks_first: bool,
}

/// The speaker and the date of a `## Who · <date and time>` line, the header the mirror and
/// the chat export write before each turn. Any other `## ` line is a heading
/// inside a message. The export's date is the locale's, so the test is only that
/// it reads as one: short, with an h:mm:ss time and at least six digits.
fn turn_header(line: &str) -> Option<(&str, &str)> {
    let (who, date) = line.strip_prefix("## ")?.rsplit_once(" · ")?;
    let date = date.trim();
    let digits = date.chars().filter(char::is_ascii_digit).count();
    (date.len() <= 40 && date.matches(':').count() == 2 && digits >= 6).then_some((who.trim(), date))
}

/// A header's date in this computer's time: the mirror's own way of writing one, or a locale's (the window's export), with
/// the day or (`month_first`) the month in front when the year isn't.
fn read_date(date: &str, month_first: bool) -> Option<i64> {
    let n: Vec<u32> = date.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect();
    let [a, b, c, mut hour, min, sec] = n[..] else { return None };
    let (year, month, day) = if a > 999 { (a, b, c) } else if month_first { (c, a, b) } else { (c, b, a) };
    let low = date.to_lowercase().replace('.', "");
    if hour < 12 && ["pm", "下午", "午後", "오후"].iter().any(|p| low.contains(p)) { hour += 12; }
    if hour == 12 && ["am", "上午", "午前", "오전"].iter().any(|p| low.contains(p)) { hour = 0; }
    let at = chrono::NaiveDate::from_ymd_opt(year as i32, month, day)?.and_hms_opt(hour, min, sec)?.and_local_timezone(chrono::Local).earliest()?.timestamp_millis();
    (year > 999 && at < now_ts() + DAY_MS).then_some(at) // another calendar's year reads as one to come
}

const DAY_MS: i64 = 86_400_000;

/// The dates of one file, all written the same way: 3/4 is the day or the month first, whichever more of them can be read
/// in, between the times the front matter gives. One that stays open is left out.
fn read_dates(raw: &[String], created: Option<i64>, updated: Option<i64>) -> Vec<Option<i64>> {
    let [day, month] = [false, true].map(|m| raw.iter().map(|d| read_date(d, m)).collect::<Vec<_>>());
    let span = created.unwrap_or(i64::MIN + DAY_MS) - DAY_MS..=updated.unwrap_or(i64::MAX - DAY_MS) + DAY_MS;
    let fits = |v: &[Option<i64>]| v.iter().flatten().filter(|t| span.contains(t)).count();
    match fits(&day).cmp(&fits(&month)) {
        std::cmp::Ordering::Greater => day,
        std::cmp::Ordering::Less => month,
        std::cmp::Ordering::Equal => day.into_iter().zip(month).map(|(d, m)| d.filter(|_| d == m)).collect(),
    }
}

/// The heading over the event log that the window's export appends (export.ts).
const LOG_HEADING: &str = "## Session log";

fn reads_as_ours(line: &str) -> bool {
    turn_header(line).is_some() || line == LOG_HEADING
}

/// Where the export's own event log begins: only its exact shape, rows as many
/// as it says, and nothing after it. A heading or table of the user's stays.
fn session_log_start(lines: &[&str]) -> Option<usize> {
    let at = lines.iter().rposition(|l| *l == LOG_HEADING)?;
    let [rule, gap] = lines[..at].last_chunk::<2>()?;
    let ["", count, "", "| Time | Event | Detail |", "| --- | --- | --- |", rows @ ..] = &lines[at + 1..] else { return None };
    let (n, words) = count.strip_prefix('_')?.split_once(" recorded event")?;
    let end = rows.iter().rposition(|l| !l.trim().is_empty())? + 1;
    let ours = *rule == "---"
        && gap.is_empty()
        && words.ends_with(", in order, timed from the first._")
        && n.parse() == Ok(end)
        && rows[..end].iter().all(|r| r.starts_with("| ") && r.ends_with('|'));
    ours.then_some(at - 2)
}

/// A line in a message that reads as a turn header ("## User · <date>", as in
/// a pasted export) or as the log's heading gets one more leading backslash, so an import does not split
/// the message there; `parse_markdown` takes one off. Markdown shows `\##` as
/// "##" text. shortcut: inside a code fence the backslash shows; rare enough.
fn escape_turn_headers(text: &str) -> String {
    if !text.lines().any(|l| reads_as_ours(l.trim_start_matches('\\'))) {
        return text.to_string();
    }
    let lines: Vec<String> = text
        .lines()
        .map(|l| if reads_as_ours(l.trim_start_matches('\\')) { format!("\\{l}") } else { l.to_string() })
        .collect();
    lines.join("\n")
}

/// The line `build_markdown` puts under a message with images.
fn is_image_note(line: &str) -> bool {
    let n = line.strip_prefix('_').and_then(|l| l.strip_suffix(" images attached_").or_else(|| l.strip_suffix(" image attached_")));
    n.is_some_and(|n| n.parse::<usize>().is_ok())
}

/// Parse a mirrored `.md` document: YAML frontmatter + `## Who · date` blocks.
/// Lenient — anything it can't read degrades to a sensible default.
fn parse_markdown(src: &str) -> ParsedChat {
    let src = src.strip_prefix('\u{feff}').unwrap_or(src); // Notepad's mark: with it the front matter isn't seen
    let lines: Vec<&str> = src.lines().collect();
    let mut title = String::new();
    let mut zone: Option<String> = None;
    let mut project: Option<String> = None;
    let mut asks_first = false;
    let (mut created, mut updated) = (None, None);
    let when = |v: &str| chrono::DateTime::parse_from_rfc3339(v).ok().map(|d| d.timestamp_millis());

    // Frontmatter: between the first two `---` fences.
    let mut idx = 0;
    if lines.first().map(|l| l.trim()) == Some("---") {
        idx = 1;
        while idx < lines.len() && lines[idx].trim() != "---" {
            if let Some((k, v)) = lines[idx].split_once(':') {
                let val = unquote(v);
                match k.trim() {
                    "title" => title = val,
                    "created" => created = when(&val),
                    "updated" => updated = when(&val),
                    "asks_first" => asks_first = val == "always",
                    "zone" => zone = Some(val).filter(|s| !s.is_empty()),
                    "project" => project = Some(val).filter(|s| !s.is_empty()),
                    _ => {}
                }
            }
            idx += 1;
        }
        idx += 1; // skip closing fence
    }

    // Body: collect `## ` blocks; the leading `# title` heading is ignored.
    let mut messages: Vec<(String, String)> = Vec::new();
    let mut dates: Vec<String> = Vec::new();
    let mut cur_role: Option<String> = None;
    let mut cur_date = "";
    let mut buf: Vec<String> = Vec::new();

    let flush = |role: &Option<String>, buf: &mut Vec<String>, out: &mut Vec<(String, String)>| {
        if let Some(role) = role {
            let mut text = buf.join("\n").trim().to_string();
            // Drop a trailing "_N images attached_" note. A message of images only still counts as a turn, without words.
            let (before, last) = text.rsplit_once('\n').unwrap_or(("", &text));
            let noted = is_image_note(last);
            if noted {
                text = before.trim_end().to_string();
            }
            if noted || !text.is_empty() {
                out.push((role.clone(), text));
            }
        }
        buf.clear();
    };

    let end = session_log_start(&lines).unwrap_or(lines.len());
    while idx < end {
        let line = lines[idx];
        if let Some((who, date)) = turn_header(line) {
            flush(&cur_role, &mut buf, &mut messages);
            dates.resize(messages.len(), cur_date.to_string());
            cur_date = date;
            cur_role = Some(if who.eq_ignore_ascii_case("User") {
                "user".to_string()
            } else {
                "assistant".to_string()
            });
        } else if cur_role.is_some() {
            let line = match line.strip_prefix('\\') {
                Some(rest) if reads_as_ours(rest.trim_start_matches('\\')) => rest,
                _ => line,
            };
            buf.push(line.to_string());
        }
        idx += 1;
    }
    flush(&cur_role, &mut buf, &mut messages);
    dates.resize(messages.len(), cur_date.to_string());

    if title.is_empty() {
        title = "Imported chat".to_string();
    }
    ParsedChat { title, zone, project, messages, dates: read_dates(&dates, created, updated), created, asks_first }
}

fn read_markdown(path: &str) -> AppResult<ParsedChat> {
    let src = std::fs::read_to_string(path).map_err(|e| crate::error::AppError::Invalid(format!("read {path}: {e}")))?;
    Ok(parse_markdown(&src))
}

async fn project_named(db: &SqlitePool, name: Option<&str>) -> AppResult<Option<String>> {
    Ok(sqlx::query_scalar("SELECT id FROM projects WHERE name = ?1 LIMIT 1").bind(name).fetch_optional(db).await?)
}

/// A chat read from a file, with the zone and the project here that it names.
pub(crate) struct Found {
    parsed: ParsedChat,
    pub zone: Option<String>,
    pub project: Option<String>,
}

/// Read once, so what is checked is what [`put`] saves.
pub(crate) async fn find(db: &SqlitePool, path: &str) -> AppResult<Found> {
    let parsed = read_markdown(path)?;
    let zone = sqlx::query_scalar("SELECT id FROM zones WHERE name = ?1 AND chat_id IS NULL LIMIT 1").bind(&parsed.zone).fetch_optional(db).await?;
    let project = project_named(db, parsed.project.as_deref()).await?;
    Ok(Found { parsed, zone, project })
}

/// Read a mirrored `.md` file from disk and insert it as a new chat (new id, so
/// it never clobbers an existing chat). The zone/project are matched by name
/// when present; messages are recreated as user/assistant text turns, each at its own date.
#[tauri::command(root = "crate")]
pub async fn import_chat_from_markdown(
    state: State<'_, AppState>,
    path: String,
) -> AppResult<Chat> {
    put(&state.db, find(&state.db, &path).await?).await
}

pub(crate) async fn put(db: &SqlitePool, found: Found) -> AppResult<Chat> {
    let Found { parsed, zone: zone_id, project: project_id } = found;
    let chat_id = new_id();
    let now = now_ts();
    // In order even where two are of one second, or one has no date that can be read.
    let mut at = parsed.dates.first().copied().flatten().or(parsed.created).unwrap_or(now) - 1;
    let begun = at + 1;
    // All of it or none: half a chat would look like the whole one.
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    sqlx::query(
        "INSERT INTO chats (id, title, zone_id, project_id, project_context_enabled, knowledge_enabled, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 0, 0, ?5, ?6)",
    )
    .bind(&chat_id)
    .bind(&parsed.title)
    .bind(&zone_id)
    .bind(&project_id)
    .bind(begun)
    .bind(now)
    .execute(&mut *tx)
    .await?;

    if parsed.asks_first {
        crate::triggers::restart::mark(&mut *tx, &chat_id, true).await?;
    }

    for ((role, text), date) in parsed.messages.iter().zip(&parsed.dates).filter(|((_, text), _)| !text.is_empty()) {
        let content = serde_json::to_string(&vec![ContentPart::Text { text: text.clone() }])?;
        at = date.unwrap_or(at + 1).max(at + 1);
        let active_zone = if role == "assistant" { zone_id.as_deref() } else { None };
        sqlx::query(
            "INSERT INTO messages (id, chat_id, role, content, tool_calls, tool_call_id, reasoning, zone_id, active_zone_id, created_at)
             VALUES (?1, ?2, ?3, ?4, NULL, NULL, NULL, NULL, ?5, ?6)",
        )
        .bind(new_id())
        .bind(&chat_id)
        .bind(role)
        .bind(&content)
        .bind(active_zone)
        .bind(at)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;

    let chat = sqlx::query_as::<_, Chat>(&format!("SELECT {CHAT_COLS} FROM chats WHERE id = ?1"))
        .bind(&chat_id)
        .fetch_one(db)
        .await?;

    // Reflect the freshly-imported chat into the mirror dir too (best-effort).
    mirror_chat_best_effort(db, &chat_id).await;
    Ok(chat)
}

// ─── Two-way sync: watch the mirror folder, pull external edits into the DB ───
//
// The DB stays canonical; the markdown files are an editable synced copy. When
// the user edits a mirrored `.md` in their editor, the watcher parses it and
// syncs the change back into the DB. To avoid a feedback loop, every file we
// write records its content hash (`note_written`); the watcher ignores a change
// whose content matches what we last wrote. Sync is deliberately conservative —
// the title and same-shape message-text edits flow back losslessly; structural
// rewrites (adding/removing turns, which markdown can't represent unambiguously
// against interleaved tool/perspective turns) are left for the DB to own.

/// Content hashes of files we wrote, so the watcher can skip its own echoes.
fn last_written() -> &'static std::sync::Mutex<HashMap<PathBuf, u64>> {
    static LAST_WRITTEN: OnceLock<std::sync::Mutex<HashMap<PathBuf, u64>>> = OnceLock::new();
    LAST_WRITTEN.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

fn content_hash(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

fn note_written(path: &Path, content: &str) {
    if let Ok(mut m) = last_written().lock() {
        m.insert(path.to_path_buf(), content_hash(content));
    }
}

/// True when `content` at `path` matches what we last wrote there (our own echo).
fn was_our_write(path: &Path, content: &str) -> bool {
    last_written()
        .lock()
        .ok()
        .and_then(|m| m.get(path).copied())
        == Some(content_hash(content))
}

const DEBOUNCE: Duration = Duration::from_secs(1);

/// Process-global watcher over the mirror directory. Initialised once at
/// startup; `resync` (re)builds the watch from current config.
pub struct MirrorWatcher {
    db: SqlitePool,
    app: AppHandle,
    debouncer: Mutex<Option<Debouncer<RecommendedWatcher>>>,
}

static WATCHER: OnceLock<MirrorWatcher> = OnceLock::new();

pub fn init(db: SqlitePool, app: AppHandle) {
    let _ = WATCHER.set(MirrorWatcher { db, app, debouncer: Mutex::new(None) });
}

/// (Re)build the watch from current config: watch the mirror directory when the
/// feature is on, otherwise drop the watch. Called at startup and whenever
/// `app_settings` changes. No-op if the watcher isn't initialised.
pub async fn resync() {
    if let Some(w) = WATCHER.get() {
        w.resync().await;
    }
}

impl MirrorWatcher {
    async fn resync(&self) {
        let cfg = read_config(&self.db).await;
        let Some(cfg) = cfg else {
            *self.debouncer.lock().await = None; // feature off — stop watching
            return;
        };
        if std::fs::create_dir_all(&cfg.dir).is_err() {
            return;
        }
        drop_locked(&self.db, &cfg.dir).await;

        let db = self.db.clone();
        let app = self.app.clone();
        // Chats told of as not taken over: an editor that saves as you type says it once, not at every save.
        let told = Arc::new(std::sync::Mutex::new(HashSet::new()));
        let debouncer = new_debouncer(DEBOUNCE, move |res: DebounceEventResult| {
            let paths: Vec<PathBuf> = match res {
                Ok(events) => events.into_iter().map(|e| e.path).collect(),
                Err(_) => return,
            };
            let db = db.clone();
            let (app, told) = (app.clone(), told.clone());
            tauri::async_runtime::spawn(async move {
                for path in paths {
                    let Some(s) = sync_file(&db, &path).await else { continue };
                    let news = s.left && told.lock().unwrap().insert(s.chat.clone());
                    if !s.left { told.lock().unwrap().remove(&s.chat); }
                    if s.changed || news {
                        let _ = app.emit("chat-file-synced", serde_json::json!({ "chatId": s.chat, "notAllOfIt": news }));
                    }
                }
            });
        });

        match debouncer {
            Ok(mut d) => {
                // Non-recursive: only top-level chat `.md` files matter; the
                // `zones/` JSON exports are write-only and shouldn't trigger syncs.
                if let Err(e) = d.watcher().watch(&cfg.dir, RecursiveMode::NonRecursive) {
                    tracing::warn!("mirror watch failed for {}: {e}", cfg.dir.display());
                }
                *self.debouncer.lock().await = Some(d);
            }
            Err(e) => tracing::warn!("mirror debouncer init failed: {e}"),
        }
    }
}

/// A mirror file's text, without the mark some editors put first.
fn read_file(path: &Path) -> Option<String> {
    let s = std::fs::read_to_string(path).ok()?;
    Some(s.strip_prefix('\u{feff}').map(str::to_string).unwrap_or(s))
}

/// What came of a chat's file that changed.
struct Synced {
    chat: String,
    changed: bool,
    /// The user's edit says something the chat still doesn't (a turn added, taken out or moved).
    left: bool,
}

/// Handle one changed path: if it's a managed chat `.md` that was edited
/// externally, pull the change into the DB.
async fn sync_file(db: &SqlitePool, path: &Path) -> Option<Synced> {
    if path.extension().and_then(|e| e.to_str()) != Some("md") {
        return None;
    }
    let content = read_file(path)?; // deleted/locked — leave the DB as the source of truth
    if was_our_write(path, &content) {
        return None; // our own mirror write echoing back
    }

    let parsed = parse_markdown(&content);
    // Only files we manage (with a chat_id in frontmatter) are synced; loose
    // markdown is brought in via the explicit "Import from markdown" action.
    let chat_id = frontmatter_chat_id(&content)?;
    // A copy of one (the user's own, a sync tool's "conflicted copy") names the chat too, but isn't its file; a locked
    // chat has none.
    if !path.file_name()?.to_string_lossy().ends_with(&format!("--{chat_id}.md"))
        || !matches!(crate::chat_lock::lock_root(db, &chat_id).await, Ok(None))
    {
        return None;
    }

    let was = title_of(db, &chat_id).await?;
    let changed = match sync_chat_from_parsed(db, &chat_id, &parsed).await {
        Ok(changed) => changed,
        Err(e) => {
            tracing::warn!("mirror sync of {} failed: {e}", path.display());
            return None;
        }
    };
    // Only when the chat now says all the file does (a turn added there isn't taken in) may the file be written over
    // without a copy kept.
    let now = title_of(db, &chat_id).await?;
    let headings = [format!("# {was}"), format!("# {now}")];
    let whole = chat_markdown(db, &chat_id).await.ok().flatten().is_some_and(|md| said(&md, &headings) == said(&content, &headings));
    if whole {
        note_written(path, &content);
    }
    Some(Synced { chat: chat_id, changed, left: !whole && edited_since(&content) })
}

async fn title_of(db: &SqlitePool, chat_id: &str) -> Option<String> {
    sqlx::query_scalar("SELECT title FROM chats WHERE id = ?1").bind(chat_id).fetch_optional(db).await.ok().flatten()
}

/// What a chat's file says that is the user's to change: the words of its front matter in any order (editors write that
/// their own way) without the app's own times, then its lines, without blank ones and the title's `headings`.
fn said(md: &str, headings: &[String]) -> Vec<String> {
    let mut lines = md.lines().map(str::trim_end).peekable();
    let mut front = Vec::new();
    if lines.next_if_eq(&"---").is_some() {
        let own = |l: &str| ["written:", "created:", "updated:", "exported:"].iter().any(|k| l.starts_with(k));
        for l in lines.by_ref().take_while(|l| *l != "---").filter(|l| !own(l)) {
            front.extend(l.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()));
        }
    }
    front.sort_unstable();
    let body = lines.filter(|l| !l.is_empty() && !headings.iter().any(|h| h == l));
    std::iter::once(front.join(" ")).chain(body.map(str::to_string)).collect()
}

/// Pull `chat_id` from a document's frontmatter, if present.
fn frontmatter_chat_id(src: &str) -> Option<String> {
    let mut lines = src.lines();
    if lines.next().map(str::trim) != Some("---") {
        return None;
    }
    for line in lines {
        if line.trim() == "---" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.trim() == "chat_id" {
                let id = unquote(v);
                return Some(id).filter(|s| !s.is_empty());
            }
        }
    }
    None
}

/// A message's content with its visible text replaced and every other part
/// (attachments, images, audio, hidden context) kept where it was.
pub(crate) fn with_text(content_json: &str, text: &str) -> AppResult<String> {
    let mut parts: Vec<ContentPart> = serde_json::from_str(content_json).unwrap_or_default();
    let at = parts.iter().position(|p| matches!(p, ContentPart::Text { .. })).unwrap_or(0);
    parts.retain(|p| !matches!(p, ContentPart::Text { .. }));
    parts.insert(at.min(parts.len()), ContentPart::Text { text: text.to_string() });
    Ok(serde_json::to_string(&parts)?)
}

/// Apply an external edit to an existing chat. Returns whether anything changed.
/// Conservative: updates the title, and updates message text in place only when
/// the file's visible blocks line up one-to-one (same count + roles) with the
/// chat's visible turns — so typo fixes flow back without disturbing tool or
/// perspective turns that markdown can't represent.
async fn sync_chat_from_parsed(
    db: &SqlitePool,
    chat_id: &str,
    parsed: &ParsedChat,
) -> AppResult<bool> {
    let Some(current_title): Option<String> =
        sqlx::query_scalar("SELECT title FROM chats WHERE id = ?1")
            .bind(chat_id)
            .fetch_optional(db)
            .await?
    else {
        return Ok(false); // chat no longer exists
    };

    let mut changed = false;
    let now = now_ts();

    // A chat with no title yet is written as "Untitled chat": that isn't a title someone gave it.
    let was = if current_title.is_empty() { "Untitled chat" } else { &current_title };
    if !parsed.title.is_empty() && parsed.title != was {
        sqlx::query("UPDATE chats SET title = ?1, updated_at = ?2 WHERE id = ?3")
            .bind(&parsed.title)
            .bind(now)
            .bind(chat_id)
            .execute(db)
            .await?;
        changed = true;
    }

    // The chat's visible primary turns, in order — the same set the mirror
    // renders to markdown blocks.
    let primary = sqlx::query_as::<_, Message>(&format!(
        "SELECT {MSG_COLS} FROM messages WHERE chat_id = ?1 AND zone_id IS NULL ORDER BY created_at ASC"
    ))
    .bind(chat_id)
    .fetch_all(db)
    .await?;
    let visible: Vec<&Message> = primary
        .iter()
        .filter(|m| {
            (m.role == "user" || m.role == "assistant")
                && (!visible_text(&m.content).is_empty() || image_count(&m.content) > 0)
        })
        .collect();

    // Only sync message text when the shapes match exactly; otherwise the edit
    // is structural and the DB keeps ownership.
    if visible.len() == parsed.messages.len()
        && visible
            .iter()
            .zip(&parsed.messages)
            .all(|(m, (role, _))| &m.role == role)
    {
        for (m, (_, text)) in visible.iter().zip(&parsed.messages) {
            // Words that were a message with no image emptied are a note someone typed, not an edit.
            if (!text.is_empty() || image_count(&m.content) > 0) && !visible_text(&m.content).trim().lines().eq(text.trim().lines()) {
                let content = with_text(&m.content, text)?;
                sqlx::query("UPDATE messages SET content = ?1, edited = 1 WHERE id = ?2")
                    .bind(&content)
                    .bind(&m.id)
                    .execute(db)
                    .await?;
                changed = true;
            }
        }
    }

    if changed {
        crate::remote::share::chat_rewritten(chat_id);
        sqlx::query("UPDATE chats SET updated_at = ?1 WHERE id = ?2")
            .bind(now)
            .bind(chat_id)
            .execute(db)
            .await?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    /// The chat a file's edit changed.
    async fn synced(db: &sqlx::SqlitePool, p: &std::path::Path) -> Option<String> {
        super::sync_file(db, p).await.filter(|s| s.changed).map(|s| s.chat)
    }

    /// GET /api/chats/:id/markdown (5 Dec): the mirror's text, for one chat,
    /// whether or not the mirror is on.
    #[tokio::test]
    async fn a_chat_reads_as_the_mirror_writes_it() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for q in [
            "INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z1', 'Writer', 'm-1', 0, 0)",
            "INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z2', 'Critic', 'm-2', 0, 0)",
            "INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES ('c1', 'Tea notes', 'z1', 1, 2)",
            r#"INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m1', 'c1', 'user', '[{"type":"text","text":"Green or black?"}]', 10)"#,
            r#"INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m2', 'c1', 'assistant', '[{"type":"text","text":"Green, before noon."}]', 20)"#,
            r#"INSERT INTO messages (id, chat_id, role, content, created_at, zone_id) VALUES ('m3', 'c1', 'assistant', '[{"type":"text","text":"A perspective aside."}]', 30, 'z2')"#,
            r#"INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m4', 'c1', 'tool', '[{"type":"text","text":"tool output"}]', 40)"#,
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        let md = super::chat_markdown(&db, "c1").await.unwrap().unwrap();
        assert!(md.starts_with("---\ntitle: "), "{md}");
        assert!(md.contains("zone: ") && md.contains("Writer") && md.contains("m-1"), "{md}");
        assert!(md.contains("# Tea notes") && md.contains("## User ·") && md.contains("Green or black?"), "{md}");
        assert!(md.contains("## Writer ·") && md.contains("Green, before noon."), "{md}");
        assert!(!md.contains("perspective aside") && !md.contains("tool output"), "the main thread only: {md}");
        assert!(!super::parse_markdown(&md).asks_first);
        crate::triggers::restart::ask_always(&db, "c1").await.unwrap();
        assert!(super::parse_markdown(&super::chat_markdown(&db, "c1").await.unwrap().unwrap()).asks_first, "made from its file again, it still asks");
        assert!(super::chat_markdown(&db, "nope").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_file_is_saved_on_the_zone_and_in_the_project_found_for_it() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z1', 'Writer', 'm-1', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1', 'Tea', 0, 0)").execute(&db).await.unwrap();
        let file = tempfile::NamedTempFile::new().unwrap();
        for (zone, project, want) in [("Writer", "Tea", (Some("z1"), Some("p1"))), ("Nobody", "Tea", (None, Some("p1"))), ("Writer", "None such", (Some("z1"), None))] {
            std::fs::write(file.path(), format!("---\ntitle: T\nzone: {zone}\nproject: {project}\n---\n\n## User · x\n\nHello\n")).unwrap();
            let found = super::find(&db, file.path().to_str().unwrap()).await.unwrap();
            assert_eq!((found.zone.as_deref(), found.project.as_deref()), want);
            std::fs::write(file.path(), "changed since").unwrap();
            let chat = super::put(&db, found).await.unwrap();
            assert_eq!((chat.zone_id.as_deref(), chat.project_id.as_deref(), chat.title.as_str()), (want.0, want.1, "T"));
        }
    }

    #[tokio::test]
    async fn a_chat_file_comes_in_whole_or_not_at_all() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        // As a full disk would stop it part way.
        sqlx::query("CREATE TRIGGER full BEFORE INSERT ON messages WHEN NEW.role = 'assistant' BEGIN SELECT RAISE(ABORT, 'full'); END").execute(&db).await.unwrap();
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), "---\ntitle: T\n---\n\n## User · 2026-11-29 22:00:00\n\nHello\n\n## Assistant · 2026-11-29 22:00:01\n\nHi\n").unwrap();
        let found = super::find(&db, file.path().to_str().unwrap()).await.unwrap();
        assert!(super::put(&db, found).await.is_err());
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM chats").fetch_one(&db).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn a_title_goes_out_and_comes_back_the_same() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for title in ["", "Two\nlines"] {
            sqlx::query("INSERT OR REPLACE INTO chats (id, title, created_at, updated_at) VALUES ('c1', ?1, 1, 2)").bind(title).execute(&db).await.unwrap();
            let file = super::parse_markdown(&super::chat_markdown(&db, "c1").await.unwrap().unwrap());
            super::sync_chat_from_parsed(&db, "c1", &file).await.unwrap();
            assert_eq!(super::title_of(&db, "c1").await.as_deref(), Some(title));
        }
    }

    /// A title in any script names its file, and one written by an older app, or by one beside it in a synced folder, keeps its name.
    #[test]
    fn a_mirror_file_is_named_in_any_script_and_an_old_one_keeps_its_name() {
        let names = |d: &Path| std::fs::read_dir(d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect::<Vec<_>>();
        let md = "---\ntitle: T\n---\nhi\n";
        for (title, new, old) in [("東京 旅行", "東京-旅行", "chat"), ("خطة السفر", "خطة-السفر", "chat"), ("हिन्दी", "हिन्दी", "chat"), ("Café plans!", "café-plans", "caf-plans"), ("Tea (2)", "tea-2", "tea-2"), ("🎉", "chat", "chat")] {
            let d = tempfile::tempdir().unwrap();
            super::write_chat_file(d.path(), "c1", title, md).unwrap();
            assert_eq!(names(d.path()), [format!("{new}--c1.md")]);
            // The older app writes its own name and removes ours; from then on both write that one file.
            let (ours, theirs) = (d.path().join(format!("{new}--c1.md")), d.path().join(format!("{old}--c1.md")));
            std::fs::rename(ours, &theirs).unwrap();
            super::write_chat_file(d.path(), "c1", title, md).unwrap();
            assert_eq!(names(d.path()), [format!("{old}--c1.md")]);
            // Another title is another name, as before.
            super::write_chat_file(d.path(), "c1", "京都", md).unwrap();
            assert_eq!(names(d.path()), [format!("{}--c1.md", if old == "chat" { "chat" } else { "京都" })]);
        }
        assert_eq!(super::slugify("❤\u{fe0f} Recipes"), "recipes"); // the heart's unseen half goes with it
        let long = super::slugify(&"ก่".repeat(200));
        assert!(long.len() <= 150 && format!("{long}--{}{}12345678).md", crate::commands::new_id(), super::KEPT).len() <= 255);
    }

    /// A write in place cuts the file first: with the disk full the cut copy stayed, and the watcher read it back into the chat.
    #[test]
    fn a_mirror_file_is_replaced_whole() {
        let d = tempfile::tempdir().unwrap();
        super::write_chat_file(d.path(), "c1", "tea", "---\ntitle: Tea\n---\nfirst\n").unwrap();
        std::fs::hard_link(d.path().join("tea--c1.md"), d.path().join("was")).unwrap();
        super::write_chat_file(d.path(), "c1", "tea", "---\ntitle: Tea\n---\nsecond\n").unwrap();
        assert!(std::fs::read_to_string(d.path().join("was")).unwrap().contains("first"));
        assert!(std::fs::read_to_string(d.path().join("tea--c1.md")).unwrap().contains("second"));
    }

    async fn tea(messages: &[(&str, &str)]) -> (SqlitePool, tempfile::TempDir, PathBuf) {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c1', 'Tea', 1, 2)").execute(&db).await.unwrap();
        for (i, (role, content)) in messages.iter().enumerate() {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, 'c1', ?2, ?3, ?4)")
                .bind(format!("m{i}")).bind(role).bind(content).bind(i as i64).execute(&db).await.unwrap();
        }
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("tea--c1.md");
        save(&db, d.path()).await;
        (db, d, p)
    }

    async fn save(db: &SqlitePool, dir: &Path) {
        write_chat_file(dir, "c1", "tea", &chat_markdown(db, "c1").await.unwrap().unwrap()).unwrap();
    }

    fn edit(p: &Path, from: &str, to: &str) {
        let was = std::fs::read_to_string(p).unwrap();
        assert!(was.contains(from), "{was}");
        std::fs::write(p, was.replace(from, to)).unwrap();
    }

    fn kept(dir: &Path) -> Vec<PathBuf> {
        let mut all: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.to_string_lossy().contains("(your edit ")).collect();
        all.sort();
        all
    }

    async fn message(db: &SqlitePool, id: &str) -> String {
        sqlx::query_scalar("SELECT content FROM messages WHERE id = ?1").bind(id).fetch_one(db).await.unwrap()
    }

    /// A chat's file changed while the app was closed was written over by the chat's next message.
    #[tokio::test]
    async fn an_edit_the_chat_has_not_taken_in_is_kept_beside_its_file() {
        let (db, d, p) = tea(&[("user", r#"[{"type":"text","text":"Green or blakc?"}]"#)]).await;
        save(&db, d.path()).await;
        assert!(kept(d.path()).is_empty(), "nobody changed it");

        edit(&p, "blakc", "black");
        let edited = std::fs::read_to_string(&p).unwrap();
        last_written().lock().unwrap().remove(&p); // a new start remembers nothing
        save(&db, d.path()).await;
        save(&db, d.path()).await;
        let copies = kept(d.path());
        assert_eq!(copies.len(), 1, "{copies:?}");
        assert_eq!(std::fs::read_to_string(&copies[0]).unwrap(), edited);
        assert!(std::fs::read_to_string(&p).unwrap().contains("blakc"), "the chat's file is the app's again");
        assert_eq!(synced(&db, &copies[0]).await, None, "a kept copy isn't read back");

        std::fs::write(&p, &edited).unwrap(); // a sync tool puts the same version back
        save(&db, d.path()).await;
        assert_eq!(kept(d.path()), copies, "the same words are kept once");

        // Under a name the chat no longer has, and in another encoding.
        edit(&p, "blakc", "caf\u{e9}");
        let latin: Vec<u8> = std::fs::read_to_string(&p).unwrap().chars().map(|c| c as u32 as u8).collect();
        std::fs::write(d.path().join("old-name--c1.md"), latin).unwrap();
        save(&db, d.path()).await;
        assert_eq!(kept(d.path()).len(), 3);
        assert!(!d.path().join("old-name--c1.md").exists());

        assert!(remove_chat_files(d.path(), "c1").is_empty());
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0, "deleting or locking the chat takes them too");
    }

    /// An edit the chat took in, then a restart, then a message: the chat says it all, so there is nothing to keep. Nor is
    /// there after a program that only writes the front matter its own way.
    #[tokio::test]
    async fn what_the_chat_already_says_is_not_kept() {
        let (db, d, p) = tea(&[("user", r#"[{"type":"text","text":"Green or blakc?"}]"#)]).await;
        let say = |id: &'static str, at: i64| {
            let db = db.clone();
            async move {
                sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, 'c1', 'user', '[{\"type\":\"text\",\"text\":\"And milk?\"}]', ?2)").bind(id).bind(at).execute(&db).await.unwrap();
            }
        };
        edit(&p, "blakc", "black");
        assert_eq!(synced(&db, &p).await.as_deref(), Some("c1"));
        last_written().lock().unwrap().remove(&p); // a new start remembers nothing
        say("m8", 8).await;
        save(&db, d.path()).await;
        assert!(kept(d.path()).is_empty(), "{:?}", kept(d.path()));

        edit(&p, "title: Tea\nchat_id: c1", "chat_id: \"c1\"\ntitle: 'Tea'");
        edit(&p, "updated: ", "updated: about ");
        say("m9", 9).await;
        save(&db, d.path()).await;
        assert!(kept(d.path()).is_empty(), "{:?}", kept(d.path()));

        // The same words, saved again with another time of the app's own in them: still one copy.
        for time in ["one", "two"] {
            edit(&p, "Green", "Red");
            edit(&p, "exported: ", &format!("exported: {time} "));
            last_written().lock().unwrap().remove(&p);
            save(&db, d.path()).await;
        }
        assert_eq!(kept(d.path()).len(), 1);
    }

    /// The live watcher takes in words and a title; anything else in the file is only there.
    #[tokio::test]
    async fn a_live_edit_is_kept_only_when_it_was_not_taken_in() {
        let (db, d, p) = tea(&[("user", r#"[{"type":"text","text":"Green or blakc?"}]"#)]).await;
        edit(&p, "blakc", "black");
        edit(&p, "title: Tea", "title: Hot tea");
        assert_eq!(synced(&db, &p).await.as_deref(), Some("c1"));
        assert!(!sync_file(&db, &p).await.is_some_and(|s| s.left), "all of it");
        save(&db, d.path()).await;
        assert!(kept(d.path()).is_empty(), "the chat says it: {:?}", kept(d.path()));

        edit(&p, "title: Hot tea", "title: Tea");
        let more = std::fs::read_to_string(&p).unwrap() + "\n## User · 2026-12-23 10:00:00\n\nAnd with milk?\n";
        std::fs::write(&p, more).unwrap();
        let s = sync_file(&db, &p).await.unwrap();
        assert!(s.changed && s.left, "the title is taken over, the turn isn't");
        save(&db, d.path()).await;
        let copies = kept(d.path());
        assert_eq!(copies.len(), 1);
        assert!(std::fs::read_to_string(&copies[0]).unwrap().contains("And with milk?"));
    }

    /// A message with Windows line ends in it made its file look edited for ever.
    #[tokio::test]
    async fn line_ends_are_no_edit() {
        let (db, d, p) = tea(&[("user", r#"[{"type":"text","text":"one\r\ntwo"}]"#), ("assistant", r#"[{"type":"text","text":"thre"}]"#)]).await;
        assert!(!edited_since(&std::fs::read_to_string(&p).unwrap()));
        let windows = std::fs::read_to_string(&p).unwrap().replace('\r', "").replace('\n', "\r\n");
        std::fs::write(&p, windows).unwrap();
        last_written().lock().unwrap().remove(&p);
        save(&db, d.path()).await;
        assert!(kept(d.path()).is_empty());

        edit(&p, "thre", "three");
        assert_eq!(synced(&db, &p).await.as_deref(), Some("c1"));
        assert_eq!(message(&db, "m0").await, r#"[{"type":"text","text":"one\r\ntwo"}]"#, "only the message that was edited");
        assert!(message(&db, "m1").await.contains("three"));
    }

    /// "_1 image attached_" is the app's note, not words; its message still counts as a turn.
    #[tokio::test]
    async fn an_image_on_its_own_stays_without_words() {
        let image = r#"[{"type":"image_url","image_url":{"url":"data:image/png;base64,AA=="}}]"#;
        let noted = r#"[{"type":"text","text":"_2 images attached_"}]"#;
        let (db, _d, p) = tea(&[("user", image), ("assistant", r#"[{"type":"text","text":"A catt."}]"#), ("user", noted)]).await;
        edit(&p, "catt", "cat");
        assert_eq!(synced(&db, &p).await.as_deref(), Some("c1"));
        assert_eq!(message(&db, "m0").await, image);
        assert!(message(&db, "m1").await.contains("A cat."));
        assert_eq!(message(&db, "m2").await, noted);
        assert_eq!(parse_markdown("## User · 2026-12-23 10:00:00\n\nLast words\n_he is attached_\n").messages[0].1, "Last words\n_he is attached_");
    }

    /// The user's copy of a file, and a sync tool's, name the chat too.
    #[tokio::test]
    async fn only_the_chats_own_file_is_read_and_never_into_a_locked_chat() {
        let (db, d, p) = tea(&[("user", r#"[{"type":"text","text":"mine"}]"#)]).await;
        edit(&p, "mine", "theirs");
        for name in ["tea--c1 (conflicted copy).md", "my notes.md"] {
            let copy = d.path().join(name);
            std::fs::copy(&p, &copy).unwrap();
            assert_eq!(synced(&db, &copy).await, None, "{name}");
        }
        sqlx::query("UPDATE chats SET lock_kind = 'pin' WHERE id = 'c1'").execute(&db).await.unwrap();
        assert_eq!(synced(&db, &p).await, None);
        assert!(message(&db, "m0").await.contains("mine"));
        // Its file came back with a disk that was away when it was locked.
        std::fs::copy(&p, d.path().join("other--c9.md")).unwrap();
        let back = std::fs::read(&p).unwrap();
        drop_locked(&db, d.path()).await;
        assert!(!p.exists() && d.path().join("other--c9.md").exists() && d.path().join("my notes.md").exists());
        std::fs::write(&p, back).unwrap();
        sqlx::query("UPDATE chats SET lock_kind = NULL WHERE id = 'c1'").execute(&db).await.unwrap();
        assert_eq!(synced(&db, &p).await.as_deref(), Some("c1"));
    }

    #[test]
    fn only_the_apps_own_copies_count_as_leftovers() {
        let dir = std::env::temp_dir().join(format!("mz-old-mirror-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("zones")).unwrap();
        for f in ["a-chat--c1.md", "gone--c9.md", "notes.md", "my--plan.md", "zones/z1.json", "zones/mine.json"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<std::collections::HashSet<_>>();
        let mut found: Vec<String> = super::own_files(&dir, &ids(&["c1", "c2"]), &ids(&["z1"]))
            .iter()
            .map(|p| p.strip_prefix(&dir).unwrap().to_string_lossy().replace('\\', "/"))
            .collect();
        found.sort();
        assert_eq!(found, ["a-chat--c1.md", "zones/z1.json"], "a chat or zone this app doesn't have, and the user's files, stay");
        let _ = std::fs::remove_dir_all(&dir);
    }

    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_copy_that_cannot_be_removed_is_named() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("t--c1.md"), "x").unwrap();
        std::fs::write(dir.path().join("t--c2.md"), "x").unwrap();
        std::fs::write(dir.path().join("t--c1 (your edit 1a2b3c4d).md"), "x").unwrap();
        assert_eq!([&["c1".into()][..], &["c2".into()], &["c2".into(), "c1".into()]].map(|ids| count_kept(dir.path(), ids)), [1, 0, 1]);
        assert!(remove_chat_files(dir.path(), "c1").is_empty());
        assert_eq!(count_kept(dir.path(), &["c1".into()]), 0);
        assert!(!dir.path().join("t--c1.md").exists());
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
        let failed = remove_chat_files(dir.path(), "c2");
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(failed.len(), 1);
        assert!(failed[0].contains("t--c2.md"));
        assert!(remove_chat_files(&dir.path().join("gone"), "c2").is_empty());
    }

    #[test]
    fn a_turn_header_inside_a_message_survives_export_and_import() {
        let chat: Chat = serde_json::from_value(serde_json::json!({
            "id": "c", "title": "T", "projectContextEnabled": false, "knowledgeEnabled": false,
            "smartRouting": false, "planMode": false, "createdAt": 0, "updatedAt": 0
        }))
        .unwrap();
        let msg = |id: &str, role: &str, text: &str, at: i64| -> Message {
            serde_json::from_value(serde_json::json!({
                "id": id, "chatId": "c", "role": role, "edited": false, "agentsAsked": false, "createdAt": at,
                "content": serde_json::json!([{ "type": "text", "text": text }]).to_string()
            }))
            .unwrap()
        };
        let pasted = "Here is my old chat:\n\n## User · 2026-01-01 10:00:00\n\nnot a real user turn\n\\## Bot · 2026-01-01 10:00:01\n\n## Notes";
        let messages = [msg("1", "user", pasted, 1), msg("2", "assistant", "Got it.", 2), msg("3", "user", "thanks", 3)];
        let md = build_markdown(&chat, &messages, Some("Z"), None, None, &[], &HashMap::new(), false);
        assert!(md.contains("\n\\## User · 2026-01-01 10:00:00\n"), "{md}");
        let p = parse_markdown(&format!("\u{feff}{}", md.replace('\n', "\r\n"))); // as Notepad saves it
        assert_eq!(p.title, "T");
        let roles: Vec<&str> = p.messages.iter().map(|(r, _)| r.as_str()).collect();
        assert_eq!(roles, ["user", "assistant", "user"]);
        assert_eq!(p.messages[0].1, pasted);
        // Plain text is written as it was.
        assert_eq!(escape_turn_headers("a\r\n## Notes"), "a\r\n## Notes");
    }

    #[test]
    fn an_export_comes_back_without_its_session_log() {
        // The user's own heading and table, then the appendix as export.ts writes it.
        let reply = "Done.\n\n---\n\n## Session log\n\n| Time | Event | Detail |\n| --- | --- | --- |\n| 9am | mine | kept |";
        let log = "\n\n---\n\n## Session log\n\n_2 recorded events, in order, timed from the first._\n\n| Time | Event | Detail |\n| --- | --- | --- |\n| 0:00 | Turn started |  |\n| 0:01 | Turn finished | a \\| b |\n";
        let turns = format!("---\ntitle: T\n---\n\n# T\n\n## User · 28/12/2026, 10:00:00\n\nhi\n\n## Bot · 28/12/2026, 10:00:05\n\n{reply}");
        for file in [format!("{turns}{log}"), format!("{turns}{log}").replace('\n', "\r\n")] {
            assert_eq!(parse_markdown(&file).messages[1].1, reply);
        }
        // A pasted export at the end of a message is written escaped, so it is not taken for ours.
        let pasted = format!("see{}", log.trim_end());
        assert_eq!(parse_markdown(&format!("{turns}\n\n## User · 28/12/2026, 10:01:00\n\n{}\n", escape_turn_headers(&pasted))).messages[2].1, pasted);
        // Not the whole shape, or more after it: it is text.
        assert_eq!(parse_markdown(&format!("{turns}{log}\nand then\n")).messages[1].1.ends_with("and then"), true);
    }

    #[test]
    fn a_heading_inside_a_reply_stays_in_the_reply() {
        let md = "---\ntitle: T\n---\n\n# T\n\n## User · 2026-11-29 22:00:00\n\nhi\n\n\
                  ## Helper · 2026-11-29 22:00:05\n\nRead it.\n\n## Steps\n\n1. one\n\n\
                  ## User · 11/29/2026, 10:01:00 PM\n\nthanks\n";
        let p = parse_markdown(md);
        let roles: Vec<&str> = p.messages.iter().map(|(r, _)| r.as_str()).collect();
        assert_eq!(roles, ["user", "assistant", "user"]);
        assert_eq!(p.messages[1].1, "Read it.\n\n## Steps\n\n1. one");
        // What the mirror itself writes is a header.
        assert_eq!(turn_header(&format!("## User · {}", fmt_date(1_764_000_000_000))).map(|h| h.0), Some("User"));
        assert_eq!(turn_header("## Step 1 · then the rest"), None);
    }

    #[test]
    fn a_text_edit_keeps_the_attachments_and_images() {
        let content = serde_json::to_string(&vec![
            ContentPart::Text { text: "plaese".into() },
            ContentPart::HiddenText { text: "FILE".into() },
            ContentPart::ImageUrl { image_url: serde_json::from_value(serde_json::json!({"url": "data:x"})).unwrap() },
        ])
        .unwrap();
        let out = with_text(&content, "please").unwrap();
        assert_eq!(visible_text(&out), "please");
        assert!(out.contains("\"hidden_text\"") && out.contains("FILE"));
        assert_eq!(image_count(&out), 1);
        assert!(out.find("please").unwrap() < out.find("FILE").unwrap(), "the text stays first");
    }

    /// A turn ends after its mirror is written: a mirror folder that doesn't answer held the chat on "Working…".
    #[tokio::test]
    async fn a_mirror_folder_that_does_not_answer_is_skipped() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let cfg = serde_json::json!({ "markdownMirrorEnabled": true, "markdownMirrorDir": dir.path() }).to_string();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', ?1)").bind(cfg).execute(&db).await.unwrap();
        let written = || std::fs::read_dir(dir.path()).unwrap().count();

        let blocked = crate::util::folder_read::seam::block(dir.path());
        let t = std::time::Instant::now();
        mirror_chat_best_effort(&db, "c").await;
        assert!(t.elapsed() < crate::util::folder_read::LIMIT + std::time::Duration::from_secs(1) && written() == 0);
        drop(blocked);
        for _ in 0..200 {
            if !crate::util::folder_read::stuck(dir.path()) { break }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        mirror_chat_best_effort(&db, "c").await;
        assert!(written() > 0, "written again once it answers");
    }

    /// The mirror's dates and the window's export's (the reader's own way of writing them), each message at its own time.
    #[tokio::test]
    async fn a_chat_file_brings_its_messages_dates() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let at = |d: u32, h: u32, m: u32| chrono::TimeZone::with_ymd_and_hms(&chrono::Local, 2025, 3, d, h, m, 5).unwrap().timestamp_millis();
        let file = tempfile::NamedTempFile::new().unwrap();
        let iso = |ms: i64| super::fmt_iso(ms);
        for [a, b, c] in [["2025-03-04 14:01:05", "2025-03-04 14:01:05", "2025-03-05 09:30:05"], ["04/03/2025, 2:01:05 pm", "04/03/2025, 2:01:05\u{202f}pm", "05/03/2025, 9:30:05 am"], ["3/4/2025, 2:01:05 PM", "3/4/2025, 2:01:05 PM", "3/5/2025, 9:30:05 AM"], ["04.03.2025, 14:01:05", "04.03.2025, 14:01:05", "05.03.2025, 09:30:05"]] {
            std::fs::write(file.path(), format!("---\ntitle: T\ncreated: {}\nupdated: {}\n---\n\n## User · {a}\n\nOne\n\n## Assistant · {b}\n\nTwo\n\n## User · {c}\n\nThree\n\n## User · 99:99:99 1234\n\nFour\n", iso(at(4, 14, 0)), iso(at(5, 10, 0)))).unwrap();
            let chat = super::put(&db, super::find(&db, file.path().to_str().unwrap()).await.unwrap()).await.unwrap();
            let times: Vec<i64> = sqlx::query_scalar("SELECT created_at FROM messages WHERE chat_id = ?1 ORDER BY created_at").bind(&chat.id).fetch_all(&db).await.unwrap();
            assert_eq!(times, [at(4, 14, 1), at(4, 14, 1) + 1, at(5, 9, 30), at(5, 9, 30) + 1], "{a}");
            assert_eq!(chat.created_at, at(4, 14, 1));
        }
    }
}
