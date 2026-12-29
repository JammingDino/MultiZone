//! Second brain, phase 1 (docs/SECOND_BRAIN.md, docs/designs/second-brain.md).
//!
//! One index over chats, boards, memories and files, asked as one thing. It is
//! the knowledge index, not a second store: chats, boards and memories become
//! `kb_documents` under the hidden project row [`BRAIN_ID`] (one document per
//! source, path `<kind>:<id>`), and project folders and the global knowledge
//! base are searched where they already are. Chunks carry where they start (a
//! message, a board item) and when, so a hit opens at the right place.
//!
//! Kept fresh from the phone-sync change log (`sync_log`, 089/093): every write
//! to a chat, message, memory or board is logged by trigger, deletes included,
//! so [`pass`] reads what changed since its cursor and re-indexes just those.
//!
//! Privacy rules, all enforced here and again at query time:
//! - embeddings only from a local model (loopback, LAN, `.local`, Tailscale);
//!   without one the brain is keyword search only, and file indexes built with
//!   any model are searched by keyword, so no query goes to a cloud embedder;
//! - locked chats are never indexed; a chat or a whole project can opt out.
//!
//! Decisions and to-dos are pulled out of chats that have gone quiet by the
//! model the user set (or the chat's own provider on its side model), at most
//! `perHour` chats an hour, into `brain_facts`.

use crate::search::spellings;
use crate::brain_snippet;
use crate::commands::{new_id, now_ts};
use crate::error::{AppError, AppResult};
use crate::knowledge;
use crate::llm::client::LlmClient;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};

/// The hidden project row the brain's documents live under.
pub const BRAIN_ID: &str = "__brain__";

/// app_settings `brain`. Every field optional; absent means the default here.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Setting {
    /// Index at all. On by default (the user agreed every chat is in).
    pub enabled: bool,
    /// A local embedding model. None: keyword search only.
    pub embed_provider_id: Option<String>,
    pub embed_model: Option<String>,
    /// Pull decisions and to-dos out of quiet chats.
    pub extract: bool,
    /// The model that does it. None: the chat's own provider on its side model.
    pub extract_provider_id: Option<String>,
    pub extract_model: Option<String>,
    /// A chat is read once it has had no new message for this long.
    pub quiet_minutes: i64,
    /// At most this many chats read an hour.
    pub per_hour: i64,
    /// Read chats not active in the last `RECENT_DAYS` days too ("Read older chats too").
    pub extract_older: bool,
}

/// Chats read for decisions by default: those active this recently, and every new one.
pub const RECENT_DAYS: i64 = 14;

impl Default for Setting {
    fn default() -> Self {
        Setting {
            enabled: true,
            embed_provider_id: None,
            embed_model: None,
            extract: true,
            extract_provider_id: None,
            extract_model: None,
            quiet_minutes: 10,
            per_hour: 20,
            extract_older: false,
        }
    }
}

pub async fn setting(db: &SqlitePool) -> Setting {
    let v = crate::limit_resume::app_setting(db, "brain").await;
    serde_json::from_value(v).unwrap_or_default()
}

fn blank(o: &Option<String>) -> Option<String> {
    o.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

/// Whether an embedding server's address is on this computer or its own network.
pub fn is_local(base_url: &str) -> bool {
    crate::llm::context_window::is_private_host(base_url)
}

/// The local embedding provider and model the setting names, or why there is none.
async fn embed_choice(db: &SqlitePool, s: &Setting) -> Result<Option<(String, String)>, String> {
    let (Some(pid), Some(model)) = (blank(&s.embed_provider_id), blank(&s.embed_model)) else { return Ok(None) };
    let base: Option<String> = sqlx::query_scalar("SELECT base_url FROM providers WHERE id = ?1")
        .bind(&pid)
        .fetch_optional(db)
        .await
        .map_err(|e| e.to_string())?;
    match base {
        None => Err(format!("the embedding provider {pid} no longer exists; searching by keyword")),
        Some(b) if !is_local(&b) => Err(format!(
            "{b} is not on this computer or its network; Everything only embeds with a local model, so it searches by keyword"
        )),
        Some(_) => Ok(Some((pid, model))),
    }
}

/// Create the hidden row. Idempotent.
pub async fn ensure_project(db: &SqlitePool) -> AppResult<()> {
    let now = now_ts();
    sqlx::query(
        "INSERT OR IGNORE INTO projects (id, name, default_context_enabled, created_at, updated_at)
         VALUES (?1, 'Everything', 0, ?2, ?2)",
    )
    .bind(BRAIN_ID)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

// ── sources ──────────────────────────────────────────────────────────────────

/// One passage of a source before chunking: where it is, when, and its words.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub reference: String,
    pub at: i64,
    pub text: String,
}

/// A source as the index sees it.
#[derive(Debug)]
pub struct Doc {
    pub title: String,
    pub at: i64,
    pub project_id: Option<String>,
    pub pieces: Vec<Piece>,
}

/// Pieces packed into chunks of about `CHUNK_CHARS`, each chunk keeping the
/// place and time of its first piece. A piece too long for one chunk is split
/// the way files are, every part pointing at that piece.
pub fn chunk_pieces(pieces: &[Piece]) -> Vec<Piece> {
    let max = knowledge::CHUNK_CHARS;
    let mut out: Vec<Piece> = Vec::new();
    let mut cur: Option<Piece> = None;
    for p in pieces.iter().filter(|p| !p.text.trim().is_empty()) {
        let len = p.text.chars().count();
        if len > max {
            out.extend(cur.take());
            out.extend(knowledge::chunk_text(&p.text).into_iter().map(|t| Piece { text: t, ..p.clone() }));
            continue;
        }
        match &mut cur {
            Some(c) if c.text.chars().count() + 1 + len <= max => {
                c.text.push('\n');
                c.text.push_str(p.text.trim());
                // A heading with no place of its own (a board's title) opens at what follows it.
                if c.reference.is_empty() {
                    c.reference = p.reference.clone();
                }
            }
            _ => {
                out.extend(cur.take());
                cur = Some(Piece { text: p.text.trim().to_string(), ..p.clone() });
            }
        }
    }
    out.extend(cur);
    out
}

async fn opted_out(db: &SqlitePool, kind: &str, id: Option<&str>) -> AppResult<bool> {
    let Some(id) = id else { return Ok(false) };
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM brain_optout WHERE kind = ?1 AND id = ?2")
        .bind(kind)
        .bind(id)
        .fetch_one(db)
        .await?;
    Ok(n > 0)
}

/// Whether a chat may be in the brain: it exists, is top-level, is not under a
/// lock, and neither it nor its project opted out. Its project id when it may.
/// shortcut: top-level chats only (branches and sub-agents repeat their parent); index them if they diverge enough to matter.
pub async fn chat_allowed(db: &SqlitePool, chat_id: &str) -> AppResult<Option<(String, Option<String>, i64)>> {
    let row: Option<(String, Option<String>, Option<String>, i64)> =
        sqlx::query_as("SELECT title, project_id, parent_chat_id, updated_at FROM chats WHERE id = ?1")
            .bind(chat_id)
            .fetch_optional(db)
            .await?;
    let Some((title, project, parent, updated)) = row else { return Ok(None) };
    if parent.is_some()
        || crate::chat_lock::lock_root(db, chat_id).await?.is_some()
        || opted_out(db, "chat", Some(chat_id)).await?
        || opted_out(db, "project", project.as_deref()).await?
    {
        return Ok(None);
    }
    Ok(Some((title, project, updated)))
}

/// The visible words of a stored message: its `text` parts, not `hidden_text`
/// (attachment bodies, project rules), the same rule as message search (042).
pub(crate) fn visible_text(content: &str) -> String {
    let parts: Vec<Value> = serde_json::from_str(content).unwrap_or_default();
    parts
        .iter()
        .filter(|p| p["type"] == "text")
        .filter_map(|p| p["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The words in a message sent for the user by the app itself: a goal's
/// instructions to its lead and the app's own "carry on" say nothing of the
/// user's, so only the goal's description is kept. A schedule's or an
/// automation's prompt is the user's own and stays.
fn own_words(content: &str, text: String) -> String {
    const OURS: [&str; 3] = ["the goal \\\"", "the check-in clock of the goal \\\"", "MultiZone, "];
    let Some((_, by)) = content.split_once("This message was sent by ") else { return text };
    if !OURS.iter().any(|o| by.starts_with(o)) {
        return text;
    }
    text.split_once(crate::goals::GOAL_MARK).map(|(_, goal)| goal.to_string()).unwrap_or_default()
}

async fn chat_messages(db: &SqlitePool, chat_id: &str) -> AppResult<Vec<(String, String, String, i64)>> {
    let rows: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT id, role, content, created_at FROM messages
          WHERE chat_id = ?1 AND role IN ('user', 'assistant') ORDER BY created_at, rowid",
    )
    .bind(chat_id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, role, content, at)| {
            let text = visible_text(&content);
            let text = if role == "user" { own_words(&content, text) } else { text };
            (id, role, text, at)
        })
        .filter(|m| !m.2.trim().is_empty())
        .collect())
}

fn speaker(role: &str) -> &'static str {
    if role == "user" { "You" } else { "Assistant" }
}

async fn load_chat(db: &SqlitePool, id: &str) -> AppResult<Option<Doc>> {
    let Some((title, project_id, updated)) = chat_allowed(db, id).await? else { return Ok(None) };
    let msgs = chat_messages(db, id).await?;
    let at = msgs.last().map_or(updated, |m| m.3);
    let pieces = msgs
        .into_iter()
        .map(|(mid, role, text, at)| Piece { reference: mid, at, text: format!("{}: {text}", speaker(&role)) })
        .collect();
    Ok(Some(Doc { title, at, project_id, pieces }))
}

async fn load_board(db: &SqlitePool, id: &str) -> AppResult<Option<Doc>> {
    let row: Option<(String, Option<String>, String, String, i64)> =
        sqlx::query_as("SELECT title, project_id, items, pages, COALESCE(drawn_at, updated_at) FROM boards WHERE id = ?1")
            .bind(id)
            .fetch_optional(db)
            .await?;
    let Some((title, project_id, items, pages, at)) = row else { return Ok(None) };
    if opted_out(db, "project", project_id.as_deref()).await? {
        return Ok(None);
    }
    let mut pieces = board_pieces(&title, &items, &pages, at);
    for nb in crate::notebook::list(db, Some(id)).await? {
        // With pages of its own on the board, its words are among the items above.
        if !items.contains(&format!("\"nb\":\"{}\"", nb.id)) { pieces.extend(notebook_pieces(&nb, at)); }
    }
    Ok(Some(Doc { pieces, title, at, project_id }))
}

/// A recording's words where only its card is on the board: each found at `nb:{notebook}:{ms}`, which opens the card at
/// that line (its write-up has no `ms`).
fn notebook_pieces(nb: &crate::notebook::Notebook, at: i64) -> Vec<Piece> {
    let head = format!("nb:{}:", nb.id);
    let mut out = vec![Piece { reference: head.clone(), at, text: format!("Notebook: {}", nb.title) }];
    let s = nb.summary.clone().unwrap_or(Value::Null);
    let mut say = |name: &str, text: Option<&str>| { if let Some(t) = text.map(str::trim).filter(|t| !t.is_empty()) { out.push(Piece { reference: head.clone(), at, text: format!("{name}{t}") }); } };
    say("", s["summary"].as_str());
    for d in s["decisions"].as_array().into_iter().flatten() { say("Decision: ", d.as_str()); }
    for t in s["todos"].as_array().into_iter().flatten() { say("To-do: ", t["text"].as_str()); }
    for e in &nb.entries { if e.is_reading() || e.is_note() { let r = e.reading(); say("", Some(if e.is_note() { &e.text } else { &r })); } }
    for l in &nb.lines {
        let ms = l["start"].as_i64().unwrap_or(0);
        out.push(Piece { reference: format!("{head}{ms}"), at, text: format!("{} {}: {}", crate::notebook::clock(ms), l["name"].as_str().unwrap_or(""), l["text"].as_str().unwrap_or("")) });
    }
    out
}

/// The words of a board's PDF, read once per version of the file: a 200-page one
/// takes about a second, and a board being drawn on is indexed again and again.
// shortcut: kept until the app closes; bound it if someone holds hundreds of large PDFs on boards.
fn pdf_text(path: &std::path::Path) -> Option<String> {
    type Read = std::collections::HashMap<std::path::PathBuf, (Option<std::time::SystemTime>, u64, Option<String>)>;
    static READ: std::sync::LazyLock<std::sync::Mutex<Read>> = std::sync::LazyLock::new(Default::default);
    let meta = std::fs::metadata(path).ok().filter(|m| m.len() <= 50_000_000)?;
    // Asked every time: a file that has since become off limits must not be served from here.
    if knowledge::off_limits(path) {
        return None;
    }
    let version = (meta.modified().ok(), meta.len());
    if let Some((m, len, text)) = READ.lock().unwrap().get(path) {
        if (*m, *len) == version {
            return text.clone();
        }
    }
    let text = knowledge::read_document_text(path).map(|t| t.chars().take(200_000).collect::<String>());
    READ.lock().unwrap().insert(path.to_path_buf(), (version.0, version.1, text.clone()));
    text
}

/// A board's words: its title, page names, every item's text (notes, text,
/// shape labels, frames, maths) and the text of each PDF placed on it.
fn board_pieces(title: &str, items: &str, pages: &str, at: i64) -> Vec<Piece> {
    let items: Vec<Value> = serde_json::from_str(items).unwrap_or_default();
    let pages: Vec<Value> = serde_json::from_str(pages).unwrap_or_default();
    let mut out = vec![Piece { reference: String::new(), at, text: format!("Board: {title}") }];
    let names: Vec<&str> = pages.iter().filter_map(|p| p["name"].as_str()).filter(|n| !n.is_empty()).collect();
    if !names.is_empty() {
        out.push(Piece { reference: String::new(), at, text: format!("Pages: {}", names.join(", ")) });
    }
    let mut pdfs: Vec<&str> = Vec::new();
    for it in &items {
        let id = it["id"].as_str().unwrap_or_default().to_string();
        if let Some(s) = it["s"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            out.push(Piece { reference: id.clone(), at, text: s.to_string() });
        }
        if let Some(p) = it["pdf"].as_str().filter(|p| !pdfs.contains(p)) {
            pdfs.push(p);
            let path = std::path::Path::new(p);
            if let Some(text) = pdf_text(path) {
                let name = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
                out.push(Piece { reference: id, at, text: format!("PDF {name}:\n{text}") });
            }
        }
    }
    out
}

async fn load_memory(db: &SqlitePool, id: &str) -> AppResult<Option<Doc>> {
    let row: Option<(String, Option<String>, Option<String>, Option<String>, String, Option<String>, i64)> = sqlx::query_as(
        "SELECT scope, scope_id, title, label, content, origin_chat_id, updated_at FROM memories WHERE id = ?1",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    let Some((scope, scope_id, title, label, content, origin, at)) = row else { return Ok(None) };
    let project_id = (scope == "project").then_some(scope_id).flatten();
    // A memory saved from a chat says what was in it: it follows that chat's lock and opt-out.
    if let Some(o) = origin.as_deref() {
        if chat_allowed(db, o).await?.is_none()
            && sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM chats WHERE id = ?1").bind(o).fetch_one(db).await? > 0
        {
            return Ok(None);
        }
    }
    if opted_out(db, "project", project_id.as_deref()).await? {
        return Ok(None);
    }
    let title = blank(&title).or(blank(&label)).unwrap_or_else(|| content.chars().take(60).collect());
    Ok(Some(Doc { title, at, project_id, pieces: vec![Piece { reference: id.to_string(), at, text: content }] }))
}

async fn load(db: &SqlitePool, kind: &str, id: &str) -> AppResult<Option<Doc>> {
    match kind {
        "chat" => load_chat(db, id).await,
        "board" => load_board(db, id).await,
        "memory" => load_memory(db, id).await,
        "email" => Ok(crate::brain_mail::indexable(db, id).await?.map(|(title, text, at)| Doc { title, at, project_id: None, pieces: vec![Piece { reference: String::new(), at, text }] })),
        _ => Ok(None),
    }
}

// ── indexing ─────────────────────────────────────────────────────────────────

type Embedder<'a> = Option<(LlmClient<'a>, String)>;

/// Bring one source's document up to date: write it when its text changed,
/// drop it when the source is gone or no longer allowed. True when it changed.
/// A document whose vectors could not be made (the local server down) is kept
/// searchable by keyword with its hash marked `~`, so a later pass embeds it.
async fn index_one(db: &SqlitePool, emb: &Embedder<'_>, kind: &str, id: &str) -> AppResult<bool> {
    let path = format!("{kind}:{id}");
    let doc = load(db, kind, id).await?;
    let chunks = doc.as_ref().map(|d| chunk_pieces(&d.pieces)).unwrap_or_default();
    let Some(doc) = doc.filter(|_| !chunks.is_empty()) else {
        let r = sqlx::query("DELETE FROM kb_documents WHERE project_id = ?1 AND path = ?2")
            .bind(BRAIN_ID)
            .bind(&path)
            .execute(db)
            .await?;
        return Ok(r.rows_affected() > 0);
    };
    let mut hash_src = doc.title.clone();
    for c in &chunks {
        hash_src.push_str(&format!("\u{1}{}\u{1}{}\u{1}{}", c.reference, c.at, c.text));
    }
    let hash = knowledge::content_hash(&hash_src);
    let existing: Option<(String, String)> =
        sqlx::query_as("SELECT id, hash FROM kb_documents WHERE project_id = ?1 AND path = ?2")
            .bind(BRAIN_ID)
            .bind(&path)
            .fetch_optional(db)
            .await?;
    if existing.as_ref().is_some_and(|(_, h)| *h == hash || (emb.is_none() && h.trim_end_matches('~') == hash)) {
        return Ok(false);
    }
    // A chat grows at its end: a chunk whose words are already here keeps its row and its vector, and only new words are embedded.
    let old: Vec<(String, i64, Option<String>, Option<i64>, bool, String)> = match &existing {
        Some((doc, _)) => sqlx::query_as("SELECT id, ordinal, ref, at, length(embedding) > 0, text FROM kb_chunks WHERE document_id = ?1").bind(doc).fetch_all(db).await?,
        None => Vec::new(),
    };
    let mut by_text: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, o) in old.iter().enumerate().rev() {
        by_text.entry(&o.5).or_default().push(i);
    }
    let kept: Vec<Option<usize>> = chunks.iter().map(|c| by_text.get_mut(c.text.as_str()).and_then(Vec::pop)).collect();
    let bare: Vec<usize> = (0..chunks.len()).filter(|&i| !kept[i].is_some_and(|k| old[k].4)).collect();
    let vectors = match emb {
        Some((client, model)) => {
            let texts: Vec<String> = bare.iter().map(|&i| chunks[i].text.clone()).collect();
            match knowledge::embed_all(client, model, &texts, &mut 0).await {
                Ok(v) if v.len() == texts.len() => Some(v),
                Ok(_) => None,
                Err(e) => {
                    tracing::warn!("brain: embedding {path} failed, kept for keyword search: {e}");
                    None
                }
            }
        }
        None => None,
    };
    if let Some(w) = vectors.as_ref().and_then(|v| v.first()).map(Vec::len) {
        let dims: Option<i64> = sqlx::query_scalar("SELECT kb_dimensions FROM projects WHERE id = ?1").bind(BRAIN_ID).fetch_one(db).await?;
        match dims {
            Some(d) if d as usize != w => {
                // The model behind the name changed its vector space: start over.
                reset(db).await?;
                return Err(AppError::Provider(format!("the embedding model now answers {w} wide, the index {d}; re-indexing everything")));
            }
            None => {
                sqlx::query("UPDATE projects SET kb_dimensions = ?1 WHERE id = ?2").bind(w as i64).bind(BRAIN_ID).execute(db).await?;
            }
            _ => {}
        }
    }
    let stored_hash = if emb.is_some() && vectors.is_none() { format!("{hash}~") } else { hash };
    let (doc_id, was) = existing.map_or_else(|| (new_id(), None), |(id, hash)| (id, Some(hash)));
    let now = now_ts();
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    // Opted out or in while its words were embedded: what that wrote stands.
    if let Some(was) = was {
        let now: Option<String> = sqlx::query_scalar("SELECT hash FROM kb_documents WHERE id = ?1").bind(&doc_id).fetch_optional(&mut *tx).await?;
        if now != Some(was) {
            return Ok(false);
        }
    }
    for &gone in by_text.values().flatten() {
        sqlx::query("DELETE FROM kb_chunks WHERE id = ?1").bind(&old[gone].0).execute(&mut *tx).await?;
    }
    // A passage that only grew at its end, as the last of a chat does with every answer, took no words with it.
    if by_text.values().flatten().any(|&gone| !chunks.iter().any(|c| c.text.starts_with(&old[gone].5))) {
        crate::db::words::note(&mut tx, if kind == "board" { crate::db::words::DAILY } else { crate::db::words::SOON }).await?;
    }
    sqlx::query(
        "INSERT INTO kb_documents (id, project_id, path, title, hash, chunk_count, status, error, indexed_at, kind, source_id, source_at, scope_project_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'indexed', NULL, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(project_id, path) DO UPDATE SET
           title = excluded.title, hash = excluded.hash, chunk_count = excluded.chunk_count,
           indexed_at = excluded.indexed_at, source_at = excluded.source_at, scope_project_id = excluded.scope_project_id",
    )
    .bind(&doc_id)
    .bind(BRAIN_ID)
    .bind(&path)
    .bind(&doc.title)
    .bind(&stored_hash)
    .bind(chunks.len() as i64)
    .bind(now)
    .bind(kind)
    .bind(id)
    .bind(doc.at)
    .bind(&doc.project_id)
    .execute(&mut *tx)
    .await?;
    for (i, c) in chunks.iter().enumerate() {
        let reference = Some(&c.reference).filter(|r| !r.is_empty());
        let blob = vectors.as_ref().zip(bare.binary_search(&i).ok()).map(|(v, n)| knowledge::vec_to_blob(&v[n]));
        if let Some(o) = kept[i].map(|k| &old[k]) {
            if blob.is_some() || (o.1, o.2.as_ref(), o.3) != (i as i64, reference, Some(c.at)) {
                sqlx::query("UPDATE kb_chunks SET ordinal = ?1, ref = ?2, at = ?3, embedding = COALESCE(?4, embedding) WHERE id = ?5")
                    .bind(i as i64)
                    .bind(reference)
                    .bind(c.at)
                    .bind(blob)
                    .bind(&o.0)
                    .execute(&mut *tx)
                    .await?;
            }
            continue;
        }
        sqlx::query(
            "INSERT INTO kb_chunks (id, project_id, document_id, ordinal, text, embedding, created_at, ref, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )
        .bind(new_id())
        .bind(BRAIN_ID)
        .bind(&doc_id)
        .bind(i as i64)
        .bind(&c.text)
        .bind(blob.unwrap_or_default())
        .bind(now)
        .bind(reference)
        .bind(c.at)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(true)
}

/// Empty the brain's index and read the whole change log again.
pub async fn reset(db: &SqlitePool) -> AppResult<()> {
    sqlx::query("DELETE FROM kb_documents WHERE project_id = ?1").bind(BRAIN_ID).execute(db).await?;
    sqlx::query("UPDATE projects SET kb_dimensions = NULL WHERE id = ?1").bind(BRAIN_ID).execute(db).await?;
    sqlx::query("UPDATE brain_cursor SET seq = 0 WHERE id = 1").execute(db).await?;
    Ok(())
}

/// The chats whose passages still hold a goal's instructions to its lead.
async fn goal_prompts(db: &SqlitePool) -> AppResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT d.source_id FROM kb_chunks_fts f JOIN kb_chunks c ON c.rowid = f.rowid JOIN kb_documents d ON d.id = c.document_id
          WHERE kb_chunks_fts MATCH '\"You lead the goal below\"' AND d.project_id = ?1 AND d.kind = 'chat'",
    )
    .bind(BRAIN_ID)
    .fetch_all(db)
    .await?)
}

/// The table a change-log row is about, as a source kind.
fn kind_of_log(tbl: &str) -> Option<&'static str> {
    match tbl {
        "chats" | "messages" => Some("chat"),
        "boards" => Some("board"),
        "memories" => Some("memory"),
        _ => None,
    }
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PassSummary {
    pub changed: usize,
    pub extracted: usize,
    pub seq: i64,
    pub errors: Vec<String>,
}

/// The longest wait between two tries at something that keeps failing.
const RETRY_CAP: i64 = 3_600_000;

/// Something failed: try it again, later each time (half a minute, doubling), so a server that is down is not hammered.
pub(crate) async fn retry_later(db: &SqlitePool, key: &str) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO brain_queue (key, tries, at) VALUES (?1, 1, ?2 + 30000)
         ON CONFLICT(key) DO UPDATE SET tries = tries + 1, at = ?2 + MIN(30000 << MIN(tries, 8), ?3)",
    )
    .bind(key)
    .bind(now_ts())
    .bind(RETRY_CAP)
    .execute(db)
    .await?;
    Ok(())
}

pub(crate) async fn retry_done(db: &SqlitePool, key: &str) -> AppResult<()> {
    sqlx::query("DELETE FROM brain_queue WHERE key = ?1").bind(key).execute(db).await?;
    Ok(())
}

static PASS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Change-log rows read per batch; the cursor moves after each.
const LOG_BATCH: i64 = 500;

/// Read the change log from the cursor and bring every source it names up to
/// date, then pull facts out of chats that went quiet. One at a time.
pub async fn pass(db: &SqlitePool, http: &reqwest::Client) -> AppResult<PassSummary> {
    let _one = PASS.lock().await;
    let s = setting(db).await;
    let mut out = PassSummary::default();
    if !s.enabled {
        return Ok(out);
    }
    ensure_project(db).await?;
    // The embedding model is bound to the index: a new one (or none) starts it over.
    let choice = embed_choice(db, &s).await.unwrap_or_else(|e| {
        out.errors.push(e);
        None
    });
    let (cur_p, cur_m): (Option<String>, Option<String>) =
        sqlx::query_as("SELECT kb_provider_id, kb_embedding_model FROM projects WHERE id = ?1").bind(BRAIN_ID).fetch_one(db).await?;
    let want = choice.clone().unzip();
    if (cur_p, cur_m) != want {
        reset(db).await?;
        sqlx::query("UPDATE projects SET kb_provider_id = ?1, kb_embedding_model = ?2 WHERE id = ?3")
            .bind(&want.0)
            .bind(&want.1)
            .bind(BRAIN_ID)
            .execute(db)
            .await?;
    }
    let provider = match &choice {
        Some((pid, _)) => Some(knowledge::load_provider(db, pid).await?),
        None => None,
    };
    let emb: Embedder = match (&provider, &choice) {
        (Some(p), Some((_, m))) => Some((LlmClient::new(http, &p.base_url, p.api_key.as_deref()), m.clone())),
        _ => None,
    };

    // Chats indexed before a goal's own instructions were left out: read again, once.
    static OLD_GOALS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
    if OLD_GOALS.swap(false, std::sync::atomic::Ordering::Relaxed) {
        for id in goal_prompts(db).await? {
            out.changed += index_one(db, &emb, "chat", &id).await? as usize;
        }
    }

    loop {
        let seq: i64 = sqlx::query_scalar("SELECT seq FROM brain_cursor WHERE id = 1").fetch_one(db).await?;
        let rows: Vec<(i64, String, String, Option<String>)> =
            sqlx::query_as("SELECT seq, tbl, row_id, chat_id FROM sync_log WHERE seq > ?1 ORDER BY seq LIMIT ?2")
                .bind(seq)
                .bind(LOG_BATCH)
                .fetch_all(db)
                .await?;
        let Some(last) = rows.last().map(|r| r.0) else {
            out.seq = seq;
            break;
        };
        let mut seen = std::collections::HashSet::new();
        for (_, tbl, row_id, chat_id) in &rows {
            let Some(kind) = kind_of_log(tbl) else { continue };
            let id = if tbl == "messages" { chat_id.clone().unwrap_or_default() } else { row_id.clone() };
            if id.is_empty() || !seen.insert((kind, id.clone())) {
                continue;
            }
            match index_one(db, &emb, kind, &id).await {
                Ok(true) => out.changed += 1,
                Ok(false) => {}
                Err(e) => {
                    out.errors.push(format!("{kind} {id}: {e}"));
                    if e.to_string().contains("re-indexing everything") {
                        return Ok(out);
                    }
                    retry_later(db, &format!("index:{kind}:{id}")).await?; // the cursor moves on; this does not
                }
            }
        }
        sqlx::query("UPDATE brain_cursor SET seq = ?1 WHERE id = 1").bind(last).execute(db).await?;
    }

    // What failed before, or changed without touching a logged row (a recording's words).
    let again: Vec<String> = sqlx::query_scalar("SELECT key FROM brain_queue WHERE key LIKE 'index:%' AND at <= ?1 LIMIT 100")
        .bind(now_ts())
        .fetch_all(db)
        .await?;
    for key in again {
        if let Some((kind, id)) = key["index:".len()..].split_once(':') {
            index_queued(db, &emb, kind, id, &mut out).await?;
        }
    }

    // Mail of the mailboxes the user opted in, a batch at a time.
    let (_, mail_errors) = crate::brain_mail::fetch(db, http).await;
    out.errors.extend(mail_errors);
    // Whatever is stored and not in the index: new, or the index was started over or the app closed before it got there.
    let unindexed: Vec<String> = sqlx::query_scalar(
        "SELECT m.id FROM brain_mail m JOIN brain_mail_sources s ON s.id = m.source_id
          WHERE s.enabled = 1 AND NOT EXISTS (SELECT 1 FROM kb_documents d WHERE d.project_id = ?1 AND d.path = 'email:' || m.id)
            AND NOT EXISTS (SELECT 1 FROM brain_queue q WHERE q.key = 'index:email:' || m.id)
          ORDER BY m.at DESC LIMIT 200",
    )
    .bind(BRAIN_ID)
    .fetch_all(db)
    .await?;
    for id in unindexed {
        index_queued(db, &emb, "email", &id, &mut out).await?;
    }
    if s.extract {
        if let Err(e) = crate::brain_mail::extract_facts(db, http, &s, 5).await {
            out.errors.push(format!("email facts: {e}"));
        }
    }

    // Documents kept without vectors while the local server was away: one that still gets none ends this round, so a
    // server that is down is asked once a pass, and the oldest try goes first.
    if emb.is_some() {
        let waiting: Vec<(String, String)> = sqlx::query_as(
            "SELECT kind, source_id FROM kb_documents WHERE project_id = ?1 AND hash LIKE '%~' ORDER BY indexed_at LIMIT 50",
        )
        .bind(BRAIN_ID)
        .fetch_all(db)
        .await?;
        for (kind, id) in waiting {
            let done = index_one(db, &emb, &kind, &id).await;
            let bare: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM kb_documents WHERE project_id = ?1 AND path = ?2 AND hash LIKE '%~')")
                .bind(BRAIN_ID)
                .bind(format!("{kind}:{id}"))
                .fetch_one(db)
                .await?;
            if bare {
                break;
            }
            if let Ok(true) = done {
                out.changed += 1;
            }
        }
    }

    if s.extract {
        if let Err(e) = crate::brain_people::scan_mail(db, 200).await {
            out.errors.push(format!("people in mail: {e}"));
        }
        if let Err(e) = crate::brain_people::scan_notebooks(db).await {
            out.errors.push(format!("people in notebooks: {e}"));
        }
        match extract_due(db, http, &s).await {
            Ok(n) => out.extracted = n,
            Err(e) => out.errors.push(format!("extraction: {e}")),
        }
    }
    Ok(out)
}

/// Index one queued source (or one not yet tried), and keep it queued if that fails.
async fn index_queued(db: &SqlitePool, emb: &Embedder<'_>, kind: &str, id: &str, out: &mut PassSummary) -> AppResult<()> {
    let key = format!("index:{kind}:{id}");
    match index_one(db, emb, kind, id).await {
        Ok(changed) => {
            out.changed += changed as usize;
            retry_done(db, &key).await?;
        }
        Err(e) => {
            out.errors.push(format!("{kind} {id}: {e}"));
            retry_later(db, &key).await?;
        }
    }
    Ok(())
}

/// Re-index a project's sources at once (after its opt-out changed).
async fn reindex_project(db: &SqlitePool, project_id: &str) -> AppResult<()> {
    let mut keys: Vec<(&str, String)> = Vec::new();
    for (kind, sql) in [
        ("chat", "SELECT id FROM chats WHERE project_id = ?1 AND parent_chat_id IS NULL"),
        ("board", "SELECT id FROM boards WHERE project_id = ?1"),
        ("memory", "SELECT id FROM memories WHERE scope = 'project' AND scope_id = ?1"),
    ] {
        let ids: Vec<String> = sqlx::query_scalar(sql).bind(project_id).fetch_all(db).await?;
        keys.extend(ids.into_iter().map(|i| (kind, i)));
    }
    for (kind, id) in keys {
        index_one(db, &None, kind, &id).await?;
    }
    Ok(())
}

/// Leave a chat or a project out of the brain, or let it back in. Leaving out
/// takes its documents and facts out at once; letting back in indexes it now
/// (by keyword; the next pass adds vectors).
pub async fn set_optout(db: &SqlitePool, kind: &str, id: &str, excluded: bool) -> AppResult<()> {
    if kind != "chat" && kind != "project" {
        return Err(AppError::Invalid(format!("kind is chat or project, not {kind}")));
    }
    if excluded {
        sqlx::query("INSERT OR IGNORE INTO brain_optout (kind, id) VALUES (?1, ?2)").bind(kind).bind(id).execute(db).await?;
    } else {
        sqlx::query("DELETE FROM brain_optout WHERE kind = ?1 AND id = ?2").bind(kind).bind(id).execute(db).await?;
    }
    if kind == "chat" {
        index_one(db, &None, "chat", id).await?;
        if excluded {
            sqlx::query("DELETE FROM brain_facts WHERE chat_id = ?1 AND deleted = 0").bind(id).execute(db).await?;
            sqlx::query("DELETE FROM brain_extracted WHERE chat_id = ?1").bind(id).execute(db).await?;
            crate::brain_people::forget_source(db, "chat", id).await?;
        }
    } else {
        reindex_project(db, id).await?;
        if excluded {
            sqlx::query("DELETE FROM brain_facts WHERE deleted = 0 AND chat_id IN (SELECT id FROM chats WHERE project_id = ?1)").bind(id).execute(db).await?;
            sqlx::query("DELETE FROM brain_extracted WHERE chat_id IN (SELECT id FROM chats WHERE project_id = ?1)").bind(id).execute(db).await?;
            sqlx::query("DELETE FROM brain_mentions WHERE (src_kind = 'chat' AND src_id IN (SELECT id FROM chats WHERE project_id = ?1)) OR (src_kind = 'notebook' AND src_id IN (SELECT n.id FROM notebooks n JOIN boards b ON b.id = n.board_id WHERE b.project_id = ?1))").bind(id).execute(db).await?;
        }
    }
    // What was remembered in those chats follows them, out and back in.
    let memories: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM memories WHERE origin_chat_id IN (SELECT id FROM chats WHERE (?1 = 'chat' AND id = ?2) OR (?1 = 'project' AND project_id = ?2))",
    )
    .bind(kind)
    .bind(id)
    .fetch_all(db)
    .await?;
    for m in memories {
        index_one(db, &None, "memory", &m).await?;
    }
    // Vectors for what came back in: the next pass sees the hash without them.
    if !excluded {
        sqlx::query("UPDATE kb_documents SET hash = hash || '~' WHERE project_id = ?1 AND hash NOT LIKE '%~' AND chunk_count > 0 AND id IN (SELECT document_id FROM kb_chunks WHERE project_id = ?1 AND length(embedding) = 0)")
            .bind(BRAIN_ID)
            .execute(db)
            .await?;
    }
    Ok(())
}

/// Start the background pass: shortly after launch, then every half minute.
#[cfg_attr(mobile, allow(dead_code))]
pub fn start(db: SqlitePool, http: reqwest::Client) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(20)).await;
        let mut moved = false;
        loop {
            // Failed (the database was busy for too long), it goes on where it stopped at the next pass.
            if !moved {
                match knowledge::drop_words_copy(&db).await {
                    Ok(()) => moved = true,
                    Err(e) => tracing::warn!("brain: the word index is not complete yet: {e}"),
                }
            }
            match pass(&db, &http).await {
                Ok(s) if s.changed > 0 || s.extracted > 0 || !s.errors.is_empty() => {
                    tracing::info!("brain: {} changed, {} chats read for facts, at {}; {:?}", s.changed, s.extracted, s.seq, s.errors)
                }
                Ok(_) => {}
                Err(e) => tracing::warn!("brain pass failed: {e}"),
            }
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        }
    });
}

// ── search ───────────────────────────────────────────────────────────────────

#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Query {
    pub q: String,
    /// chat, board, memory, file. Empty: all.
    pub kinds: Vec<String>,
    /// Milliseconds since 1970, inclusive / exclusive.
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub project_id: Option<String>,
    /// "relevance" (default) or "date" (newest first).
    pub sort: Option<String>,
    pub limit: Option<usize>,
    /// People and topics (ids or names): only passages in what each is found in, or that name it.
    pub entities: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub kind: String,
    /// The chat, board or memory id; for a file, its document id.
    pub source_id: String,
    pub title: String,
    /// Where in the source: a message id (chat) or an item id (board).
    #[serde(rename = "ref")]
    pub reference: Option<String>,
    pub at: i64,
    /// A line or two in plain words, from where it matches best.
    pub text: String,
    /// The words in `title` and `text` that matched, for highlighting.
    pub marks: Vec<String>,
    /// The whole passage as it was written; a model reads part of it (`brain_snippet::passage`).
    #[serde(skip)]
    pub raw: String,
    pub project_id: Option<String>,
    /// A file's absolute path, to open it.
    pub path: Option<String>,
}

/// Every chunk as one row with its source, minus what may not be shown:
/// locked or opted-out chats, opted-out projects. ?1 kinds (JSON array), ?2 from,
/// ?3 to, ?4 project.
fn src_sql() -> String {
    format!(
        "{locked}, src AS (
           SELECT c.rowid AS rid, COALESCE(d.kind, 'file') AS kind, COALESCE(d.source_id, d.id) AS source_id,
                  d.title AS title, c.ref AS ref, COALESCE(c.at, d.source_at, d.indexed_at) AS at, c.text AS text,
                  CASE WHEN c.project_id = '{brain}' THEN d.scope_project_id
                       WHEN c.project_id = '{global}' THEN NULL ELSE c.project_id END AS project_id,
                  CASE WHEN d.kind IS NULL THEN COALESCE(p.directory, '') || '/' || d.path END AS path,
                  c.project_id AS index_id, c.document_id AS document
             FROM kb_chunks c JOIN kb_documents d ON d.id = c.document_id
             LEFT JOIN projects p ON p.id = c.project_id
         ), shown AS (
           SELECT * FROM src
            WHERE (?1 = '[]' OR kind IN (SELECT value FROM json_each(?1)))
              AND (?2 IS NULL OR at >= ?2) AND (?3 IS NULL OR at < ?3)
              AND (?4 IS NULL OR project_id = ?4)
              -- The index follows a change up to half a minute later (never, with indexing off). Words that are gone: [`follow`].
              AND NOT (kind = 'board' AND source_id NOT IN (SELECT id FROM boards))
              AND NOT (kind = 'memory' AND source_id NOT IN (
                    SELECT m.id FROM memories m LEFT JOIN chats oc ON oc.id = m.origin_chat_id
                     WHERE COALESCE(m.origin_chat_id, '') NOT IN (SELECT id FROM locked)
                       AND COALESCE(m.origin_chat_id, '') NOT IN (SELECT id FROM brain_optout WHERE kind = 'chat')
                       AND COALESCE(oc.project_id, '') NOT IN (SELECT id FROM brain_optout WHERE kind = 'project')))
              AND NOT (kind = 'chat' AND source_id NOT IN (SELECT id FROM chats))
              AND NOT (kind = 'chat' AND (source_id IN (SELECT id FROM locked)
                                          OR source_id IN (SELECT id FROM brain_optout WHERE kind = 'chat')))
              AND (project_id IS NULL OR project_id NOT IN (SELECT id FROM brain_optout WHERE kind = 'project'))
              -- The folder of the whole app may hold a project's: left out there too.
              AND NOT (index_id = '{global}' AND EXISTS (
                    SELECT 1 FROM projects o JOIN brain_optout b ON b.kind = 'project' AND b.id = o.id
                     WHERE COALESCE(o.directory, '') <> ''
                       AND instr(lower(replace(path, '\\', '/')), RTRIM(lower(replace(o.directory, '\\', '/')), '/') || '/') = 1))
         )",
        locked = crate::chat_lock::HIDDEN_CTE,
        brain = BRAIN_ID,
        global = knowledge::GLOBAL_KB_ID,
    )
}

const DEPTH: i64 = 200;

/// Search everything. With words: keyword ranking over every index, fused with
/// the cosine ranking over the brain's own vectors when a local model is set.
/// Without words: the newest passages first (the timeline). `sort: "date"`
/// orders the best matches newest first.
pub async fn search(db: &SqlitePool, http: &reqwest::Client, q: &Query) -> AppResult<Vec<Hit>> {
    let limit = q.limit.unwrap_or(20).clamp(1, 200);
    let kinds = serde_json::to_string(&q.kinds).unwrap_or_else(|_| "[]".into());
    let project = blank(&q.project_id);
    let cols = "rid, kind, source_id, title, ref, at, text, project_id, path";
    let words = q.q.trim();
    let filter = crate::brain_people::EntityFilter::load(db, &q.entities).await?;
    let stems = stems(words);
    // A filter drops passages after ranking, so rank deeper and cut to the limit afterwards.
    let take = if filter.is_empty() { limit } else { DEPTH as usize };
    // Found by the title of its chat, which is in no passage.
    let mut by_title: HashSet<i64> = HashSet::new();
    let mut order: Vec<i64> = if words.is_empty() {
        let sql = format!("{} SELECT rid FROM shown ORDER BY at DESC LIMIT ?5", src_sql());
        sqlx::query_scalar(&sql).bind(&kinds).bind(q.from).bind(q.to).bind(&project).bind(take as i64).fetch_all(db).await?
    } else {
        let keyword: Vec<i64> = match stem_query(words) {
            Some(m) => keyword_order(db, &m, &kinds, q, &project).await,
            None => Vec::new(),
        };
        let semantic = semantic_order(db, http, words, &kinds, q, &project).await;
        let found = if semantic.is_empty() { keyword } else { knowledge::fuse(&semantic, &keyword) };
        // A chat's title is in no passage: one that holds every word comes first, as the sidebar's search finds it.
        let mut named: Vec<i64> = if stems.is_empty() {
            Vec::new()
        } else {
            // The titles first, from their documents alone: grouping every passage of every chat to read them
            // took longer than the rest of the search.
            let docs: Vec<(String, String)> = sqlx::query_as("SELECT id, title FROM kb_documents WHERE kind = 'chat'").fetch_all(db).await?;
            let docs: Vec<String> = docs.into_iter().filter(|(_, t)| titled(t, &stems)).map(|(id, _)| id).collect();
            let sql = format!(
                "{} SELECT MIN(rid), title FROM shown WHERE document IN (SELECT value FROM json_each(?5)) AND kind = 'chat'
                   GROUP BY source_id ORDER BY MAX(at) DESC",
                src_sql()
            );
            let titles: Vec<(i64, String)> = sqlx::query_as(&sql).bind(&kinds).bind(q.from).bind(q.to).bind(&project).bind(serde_json::to_string(&docs)?).fetch_all(db).await?;
            titles.into_iter().filter(|(_, t)| titled(t, &stems)).map(|(rid, _)| rid).take(DEPTH as usize).collect()
        };
        by_title = named.iter().copied().collect();
        named.extend(found.into_iter().filter(|r| !by_title.contains(r)));
        named
    };
    let sql = format!("{} SELECT {cols} FROM shown WHERE rid IN (SELECT value FROM json_each(?5))", src_sql());
    let (top, rows) = loop {
        let top: Vec<i64> = order.iter().copied().take(take).collect();
        if top.is_empty() {
            return Ok(Vec::new());
        }
        let mut rows: Vec<Row> = sqlx::query_as(&sql)
            .bind(&kinds)
            .bind(q.from)
            .bind(q.to)
            .bind(&project)
            .bind(serde_json::to_string(&top).unwrap_or_default())
            .fetch_all(db)
            .await?;
        // Those that are gone make room for the next best.
        rows.sort_by_key(|r| top.iter().position(|t| *t == r.0));
        let gone = follow(db, &mut rows, &stems, &by_title, q).await?;
        if gone.is_empty() {
            break (top, rows);
        }
        order.retain(|r| !gone.contains(r));
    };
    let mut by_id: std::collections::HashMap<i64, Hit> = rows
        .into_iter()
        .filter(|r| filter.is_empty() || filter.passes_source(&r.1, &r.2, &r.6))
        .map(|(rid, kind, source_id, title, reference, at, text, project_id, path)| {
            let s = brain_snippet::shown(&text, &kind, &title, &stems);
            (rid, Hit { kind, source_id, title, reference, at, text: s.text, marks: s.marks, raw: text, project_id, path })
        })
        .collect();
    // A project's file is also read with the folder of the whole app when that folder holds the project's: one file, not two.
    let (mut files, mut read) = (std::collections::HashMap::new(), std::collections::HashSet::new());
    let mut hits: Vec<Hit> = top.iter().filter_map(|id| by_id.remove(id)).filter_map(|mut h| {
        if let Some(p) = &h.path {
            h.source_id = files.entry(p.clone()).or_insert_with(|| h.source_id.clone()).clone();
            if !read.insert((p.clone(), h.raw.clone())) { return None; }
        }
        Some(h)
    }).take(limit).collect();
    if q.sort.as_deref() == Some("date") {
        hits.sort_by(|a, b| b.at.cmp(&a.at));
    }
    Ok(hits)
}

/// A passage found: rid, kind, source, title, ref, at, text, project, path.
type Row = (i64, String, String, String, Option<String>, i64, String, Option<String>, Option<String>);

/// Whether lower-case `text` holds a word that was looked for.
fn holds(text: &str, stem: &str) -> bool {
    spellings(stem).iter().any(|w| text.contains(w.as_str()))
}

fn titled(title: &str, stems: &[String]) -> bool {
    // Matched here, not in SQL: SQLite's lower() leaves É as it is.
    let title = title.to_lowercase();
    !stems.is_empty() && stems.iter().all(|s| holds(&title, s))
}

/// Brings `rows`, best first, to what their sources say now, where these changed since the index read them, and answers which
/// are gone. A passage keeps what still stands of it, and what an edit made of the rest if that holds a word looked for; one
/// in `named` was found by its chat's title.
async fn follow(db: &SqlitePool, rows: &mut [Row], stems: &[String], named: &HashSet<i64>, q: &Query) -> AppResult<HashSet<i64>> {
    let ids: HashSet<&str> = rows.iter().map(|r| r.2.as_str()).collect();
    let changed: Vec<String> = sqlx::query_scalar(
        "SELECT value FROM json_each(?1), (SELECT seq AS read FROM brain_cursor WHERE id = 1)
          WHERE EXISTS (SELECT 1 FROM sync_log WHERE chat_id = value AND seq > read)
             OR EXISTS (SELECT 1 FROM sync_log WHERE tbl IN ('boards', 'memories') AND row_id = value AND seq > read)",
    )
    .bind(serde_json::to_string(&ids)?)
    .fetch_all(db)
    .await?;
    let found = |t: &str| { let t = t.to_lowercase(); stems.is_empty() || stems.iter().any(|s| holds(&t, s)) };
    let vocabulary = |t: &str| -> HashSet<String> { t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect() };
    let shared = |new: &HashSet<String>, old: &HashSet<String>| new.intersection(old).count() as f64 / new.len().max(1) as f64;
    const MOSTLY: f64 = 2.0 / 3.0;
    let mut gone = HashSet::new();
    for id in changed {
        let mine: Vec<&mut Row> = rows.iter_mut().filter(|r| r.2 == id).collect();
        let kind = mine[0].1.clone();
        let (title, mut pieces) = load(db, &kind, &id).await?.map(|d| (d.title, d.pieces)).unwrap_or_default();
        pieces.retain(|p| !p.text.trim().is_empty());
        let words = pieces.iter().map(|p| p.text.trim()).collect::<Vec<_>>().join("\n"); // as `chunk_pieces` puts them together
        let named = |r: &Row| named.contains(&r.0) && titled(&title, stems);
        let (mut stay, mut edited) = (Vec::new(), Vec::new());
        for r in mine {
            // Found by a title it no longer has.
            let renamed = r.3 != title && titled(&r.3, stems) && !titled(&title, stems) && !found(&r.6);
            r.3 = title.clone();
            if !renamed && words.contains(&r.6) && r.4.as_ref().is_none_or(|x| pieces.iter().any(|p| p.reference == *x)) {
                stay.push(r);
            } else {
                edited.push(r);
            }
        }
        if edited.is_empty() {
            continue;
        }
        let mut stay: Vec<(Option<String>, HashSet<String>)> = stay.iter().map(|r| (r.4.clone(), vocabulary(&r.6))).collect();
        // As the index would split them, and which of those it has not read yet: found by the first line, a long chat has thousands.
        let parts: Vec<Piece> = pieces
            .into_iter()
            .flat_map(|p| if p.text.chars().count() > knowledge::CHUNK_CHARS { knowledge::chunk_text(&p.text).into_iter().map(|t| Piece { text: t, ..p.clone() }).collect() } else { vec![Piece { text: p.text.trim().to_string(), ..p }] })
            .collect();
        let read: Vec<(String, Option<i64>)> = sqlx::query_as("SELECT c.text, c.at FROM kb_chunks c JOIN kb_documents d ON d.id = c.document_id WHERE d.project_id = ?1 AND d.path = ?2")
            .bind(BRAIN_ID)
            .bind(format!("{kind}:{id}"))
            .fetch_all(db)
            .await?;
        let mut by_line: HashMap<&str, Vec<&str>> = HashMap::new();
        for (t, _) in &read {
            for line in t.lines() {
                by_line.entry(line).or_default().push(t);
            }
        }
        let known = |t: &str| t.lines().next().and_then(|l| by_line.get(l)).is_some_and(|v| v.iter().any(|c| c.contains(t)));
        let mut fresh: Vec<(usize, HashSet<String>)> = (0..parts.len()).filter(|&i| found(&parts[i].text) && !known(&parts[i].text)).map(|i| (i, vocabulary(&parts[i].text))).collect();
        let put = |r: &mut Row, at: &[usize]| {
            let text = at.iter().map(|&i| parts[i].text.as_str()).collect::<Vec<_>>().join("\n");
            let keep = !at.is_empty() && (found(&text) || named(r));
            if keep {
                let first = &parts[at[0]];
                (r.4, r.5, r.6) = (Some(first.reference.clone()).filter(|x| !x.is_empty()), first.at, text);
            }
            keep
        };
        let mut lost = Vec::new();
        for r in edited {
            let was = vocabulary(&r.6);
            // A chat's messages stand by their time. A board's items may have moved, and are known by most of their words.
            let chat = kind == "chat";
            let until = read.iter().filter_map(|c| c.1).filter(|at| *at > r.5).min().unwrap_or(i64::MAX);
            let mut now: Vec<usize> = (0..parts.len()).filter(|&i| (!chat || (r.5..=until).contains(&parts[i].at)) && r.6.contains(parts[i].text.as_str())).collect();
            let mut own: Vec<(usize, f64)> = fresh.iter().map(|(i, v)| (*i, shared(v, &was))).filter(|&(i, s)| if chat { (r.5..until).contains(&parts[i].at) } else { s >= MOSTLY }).collect();
            // Of a long one in several passages, the one most like this.
            own.sort_by(|a, b| b.1.total_cmp(&a.1));
            let mut seen = HashSet::new();
            own.retain(|(i, _)| seen.insert(parts[*i].reference.as_str()));
            now.extend(own.iter().map(|o| o.0));
            now.sort();
            if put(r, &now) {
                fresh.retain(|(i, _)| !now.contains(i));
                stay.push((r.4.clone(), vocabulary(&r.6)));
            } else {
                lost.push((r, was));
            }
        }
        // Moved further than that, or rewritten: the one of its own id, or else the one most like it.
        let dated = |i: usize| q.from.is_none_or(|f| parts[i].at >= f) && q.to.is_none_or(|t| parts[i].at < t);
        for (r, was) in lost {
            let score = |(i, v): &(usize, HashSet<String>)| f64::from(u8::from(r.4.as_deref() == Some(&parts[*i].reference))) + shared(v, &was);
            let next = fresh
                .iter()
                .enumerate()
                .rev() // of equals the first
                .filter(|(_, (i, v))| !stems.is_empty() && dated(*i) && !stay.iter().any(|(x, s)| x.as_deref() == Some(&parts[*i].reference) && shared(v, s) >= MOSTLY))
                .max_by(|a, b| score(a.1).total_cmp(&score(b.1)))
                .map(|(n, _)| n);
            let one = next.map(|n| fresh.remove(n).0).or_else(|| (0..parts.len()).find(|&i| named(r) && dated(i)));
            if !put(r, one.as_slice()) {
                gone.insert(r.0);
            }
        }
    }
    Ok(gone)
}

/// The best [`DEPTH`] passages for `m` by keyword, among those that may be shown.
async fn keyword_order(db: &SqlitePool, m: &str, kinds: &str, q: &Query, project: &Option<String>) -> Vec<i64> {
    let run = |sql: String| async move {
        sqlx::query_scalar::<_, i64>(&sql).bind(kinds).bind(q.from).bind(q.to).bind(project).bind(m).bind(DEPTH).fetch_all(db).await.unwrap_or_default()
    };
    // Unfiltered, nearly every match may be shown: rank first and check only the best, not all of a common word's.
    // Too few of those left (much of it locked or left out): the whole ranking below.
    if kinds == "[]" && q.from.is_none() && q.to.is_none() && project.is_none() {
        let near = run(format!(
            "{} SELECT shown.rid FROM (SELECT rowid AS r, bm25(kb_chunks_fts) AS s FROM kb_chunks_fts
                   WHERE kb_chunks_fts MATCH ?5 ORDER BY s LIMIT {NEAR}) f
               JOIN shown ON shown.rid = f.r ORDER BY f.s LIMIT ?6",
            src_sql()
        ))
        .await;
        if near.len() == DEPTH as usize {
            return near;
        }
    }
    run(format!(
        "{} SELECT shown.rid FROM kb_chunks_fts JOIN shown ON shown.rid = kb_chunks_fts.rowid
           WHERE kb_chunks_fts MATCH ?5 ORDER BY bm25(kb_chunks_fts) LIMIT ?6",
        src_sql()
    ))
    .await
}

/// How many of the best matches are checked before all of them are.
const NEAR: i64 = 1000;

/// A question as an FTS5 query that cannot throw and finds other forms of each
/// word: every word quoted, cut to a rough stem and prefix-matched ("decide" and
/// "conflicts" find "decided" and "conflict"), OR-ed for bm25 to rank. FTS5's
/// tokenizer here has no stemmer, and a question rarely uses the passage's form.
pub fn stem_query(query: &str) -> Option<String> {
    let words: Vec<String> = stems(query).iter().flat_map(|w| spellings(w)).map(|w| format!("\"{}\"*", w.replace('"', "\"\""))).collect();
    if words.is_empty() { None } else { Some(words.join(" OR ")) }
}

/// Each word of a question that says what it is about, cut to a rough stem.
pub fn stems(query: &str) -> Vec<String> {
    query
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-' && c != '.')
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase())
        .filter(|w| w.chars().count() > 1 && !STOP.contains(&w.as_str()))
        .map(|w| {
            let mut stem = w.as_str();
            for suffix in ["ing", "ies", "es", "ed", "s", "e", "y"] {
                if stem.len() > suffix.len() + 3 && stem.ends_with(suffix) {
                    stem = &stem[..stem.len() - suffix.len()];
                    break;
                }
            }
            stem.to_string()
        })
        .collect()
}

/// The brain's chunks by cosine to the question, when a local model is set and
/// answers in the index's width; empty otherwise (keyword search alone).
async fn semantic_order(db: &SqlitePool, http: &reqwest::Client, words: &str, kinds: &str, q: &Query, project: &Option<String>) -> Vec<i64> {
    let Ok(p) = knowledge::load_project(db, BRAIN_ID).await else { return Vec::new() };
    let (Some(pid), Some(model)) = (p.kb_provider_id.clone(), p.kb_embedding_model.clone()) else { return Vec::new() };
    let Ok(provider) = knowledge::load_provider(db, &pid).await else { return Vec::new() };
    if !is_local(&provider.base_url) {
        return Vec::new();
    }
    let client = LlmClient::new(http, &provider.base_url, provider.api_key.as_deref());
    let Ok(v) = client.embed(&model, &[words.to_string()]).await else { return Vec::new() };
    let Some(qv) = v.into_iter().next() else { return Vec::new() };
    if p.kb_dimensions.is_some_and(|d| d as usize != qv.len()) {
        return Vec::new();
    }
    let sql = format!(
        "{} SELECT shown.rid, c.embedding FROM shown JOIN kb_chunks c ON c.rowid = shown.rid
          WHERE shown.index_id = '{BRAIN_ID}' AND length(c.embedding) > 0",
        src_sql()
    );
    let rows: Vec<(i64, Vec<u8>)> = sqlx::query_as(&sql).bind(kinds).bind(q.from).bind(q.to).bind(project).fetch_all(db).await.unwrap_or_default();
    let mut scored: Vec<(i64, f32)> = rows.into_iter().map(|(id, b)| (id, knowledge::cosine(&qv, &knowledge::blob_to_vec(&b)))).collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    // Every chunk has some cosine; keep those near the best, so a query about one thing does not list everything.
    // shortcut: a relative cut (60% of the best), not a calibrated one per model; tune if real models list too much or too little.
    let floor = scored.first().map_or(0.0, |b| b.1 * 0.6);
    scored.into_iter().take_while(|(_, c)| *c > 0.0 && *c >= floor).take(DEPTH as usize).map(|(id, _)| id).collect()
}

// ── facts ────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Fact {
    pub id: String,
    pub kind: String,
    pub text: String,
    pub chat_id: String,
    pub chat_title: String,
    pub message_id: Option<String>,
    pub at: i64,
    /// Set for a fact read out of an email (then `chat_id` is empty and `chat_title` the subject).
    #[sqlx(default)]
    pub mail_id: Option<String>,
    /// Set for a fact out of a meeting notebook's write-up: its board (then `chat_id` is empty, `chat_title` the
    /// notebook's name and `message_id` what opens the notebook there).
    #[sqlx(default)]
    pub board_id: Option<String>,
}

impl Fact {
    /// Where it was read, as Everything names its sources.
    pub fn from(&self) -> &'static str {
        if self.mail_id.is_some() { "email" } else if self.board_id.is_some() { "board" } else { "chat" }
    }

    pub fn source_id(&self) -> &str {
        self.mail_id.as_deref().or(self.board_id.as_deref()).unwrap_or(&self.chat_id)
    }
}

/// Decisions and to-dos, newest first; `kind` narrows, `q` keeps those whose
/// text has any of its words. Never from a chat that is now locked or left out.
pub async fn facts(db: &SqlitePool, kind: Option<&str>, q: Option<&str>) -> AppResult<Vec<Fact>> {
    let mut found = all_facts(db, kind, q).await?;
    found.truncate(500);
    Ok(found)
}

/// [`facts`] without its cap: for what picks among them (a person's page, an answer), which must see the old ones too.
pub(crate) async fn all_facts(db: &SqlitePool, kind: Option<&str>, q: Option<&str>) -> AppResult<Vec<Fact>> {
    let sql = format!(
        "{} SELECT f.id, f.kind, f.text, f.chat_id, c.title AS chat_title, f.message_id, f.at
             FROM brain_facts f JOIN chats c ON c.id = f.chat_id
            WHERE f.deleted = 0 AND (?1 IS NULL OR f.kind = ?1)
              AND f.chat_id NOT IN (SELECT id FROM locked)
              AND f.chat_id NOT IN (SELECT id FROM brain_optout WHERE kind = 'chat')
              AND (c.project_id IS NULL OR c.project_id NOT IN (SELECT id FROM brain_optout WHERE kind = 'project'))
            ORDER BY f.at DESC",
        crate::chat_lock::HIDDEN_CTE
    );
    let mut all: Vec<Fact> = sqlx::query_as(&sql).bind(kind).fetch_all(db).await?;
    let mail: Vec<(String, String, String, String, String, i64)> = sqlx::query_as(
        "SELECT f.id, f.kind, f.text, m.id, m.subject, f.at FROM brain_mail_facts f
           JOIN brain_mail m ON m.id = f.mail_id JOIN brain_mail_sources s ON s.id = m.source_id
          WHERE s.enabled = 1 AND s.facts = 1 AND (?1 IS NULL OR f.kind = ?1) ORDER BY f.at DESC",
    )
    .bind(kind)
    .fetch_all(db)
    .await?;
    all.extend(mail.into_iter().map(|(id, kind, text, mail_id, subject, at)| Fact { id, kind, text, chat_id: String::new(), chat_title: subject, message_id: None, at, mail_id: Some(mail_id), board_id: None }));
    all.extend(note_facts(db).await?.into_iter().map(|n| n.fact).filter(|f| kind.is_none_or(|k| k == f.kind)));
    all.sort_by(|a, b| b.at.cmp(&a.at));
    let words: Vec<String> = q
        .unwrap_or("")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 2)
        .map(str::to_lowercase)
        .filter(|w| !STOP.contains(&w.as_str()))
        .flat_map(|w| spellings(&w))
        .collect();
    if words.is_empty() {
        return Ok(all);
    }
    // The chat's title counts: "sync conflicts" finds the decisions of the chat named so.
    Ok(all.into_iter().filter(|f| {
        let t = format!("{} {}", f.text, f.chat_title).to_lowercase();
        words.iter().any(|w| t.contains(w.as_str()))
    }).collect())
}

/// What a meeting notebook's write-up decided and left to do, with its words as they were written (`raw`).
struct NoteFact {
    fact: Fact,
    notebook_id: String,
    raw: String,
}

/// Read from the write-ups each time, so they always say what the notebook says (a name given to a speaker since, a
/// recording written up again), without those deleted here. Not from boards of a project that is left out.
async fn note_facts(db: &SqlitePool) -> AppResult<Vec<NoteFact>> {
    let rows: Vec<(String, String, String, String, String, i64)> = sqlx::query_as(
        "SELECT n.id, n.board_id, n.title, n.summary, n.speakers, n.created_at FROM notebooks n JOIN boards b ON b.id = n.board_id
          WHERE n.summary IS NOT NULL AND (b.project_id IS NULL OR b.project_id NOT IN (SELECT id FROM brain_optout WHERE kind = 'project'))",
    )
    .fetch_all(db)
    .await?;
    let gone: std::collections::HashSet<(String, String)> = sqlx::query_as("SELECT notebook_id, text FROM brain_note_deleted").fetch_all(db).await?.into_iter().collect();
    let mut out = Vec::new();
    for (nid, board, title, summary, speakers, at) in rows {
        let (Ok(said), names) = (serde_json::from_str::<Value>(&summary), serde_json::from_str(&speakers).unwrap_or(Value::Null)) else { continue };
        for (kind, key) in [("decision", "decisions"), ("todo", "todos")] {
            for v in said[key].as_array().into_iter().flatten() {
                let Some(raw) = v.as_str().or(v["text"].as_str()).map(str::trim).filter(|t| !t.is_empty()) else { continue };
                // shortcut: by its exact words; written up again in other words it is listed again, until the write-up keeps ids.
                if gone.contains(&(nid.clone(), raw.to_string())) {
                    continue;
                }
                let named = crate::notebook::named_value(v, &names);
                let mut text = named.as_str().or(named["text"].as_str()).unwrap_or(raw).trim().to_string();
                if let Some(who) = named["who"].as_str().filter(|w| !w.is_empty()) {
                    text = format!("{text} ({who})");
                }
                let id = format!("note:{nid}:{kind}:{}", &knowledge::content_hash(raw)[..16]);
                let fact = Fact { id, kind: kind.into(), text, chat_id: String::new(), chat_title: title.clone(), message_id: Some(format!("nb:{nid}:")), at, mail_id: None, board_id: Some(board.clone()) };
                out.push(NoteFact { fact, notebook_id: nid.clone(), raw: raw.into() });
            }
        }
    }
    Ok(out)
}

/// Words too common to say a decision is about the question.
const STOP: &[&str] = &["what", "did", "decide", "decided", "about", "the", "and", "for", "with", "that", "this", "was", "were", "how", "why", "when", "who", "which", "is", "are", "does", "should", "we", "you", "my", "of", "in", "on", "to", "todo", "todos", "decision", "decisions"];

/// Delete one that is wrong, for good: reading its chat again, or writing its notebook up again, does not bring it back.
pub async fn delete_fact(db: &SqlitePool, id: &str) -> AppResult<()> {
    if id.starts_with("note:") {
        let n = note_facts(db).await?.into_iter().find(|n| n.fact.id == id).ok_or_else(|| AppError::NotFound(format!("fact {id}")))?;
        sqlx::query("INSERT OR IGNORE INTO brain_note_deleted (notebook_id, text) VALUES (?1, ?2)").bind(&n.notebook_id).bind(&n.raw).execute(db).await?;
        return Ok(());
    }
    let r = sqlx::query("UPDATE brain_facts SET deleted = 1 WHERE id = ?1 AND deleted = 0").bind(id).execute(db).await?;
    let m = sqlx::query("DELETE FROM brain_mail_facts WHERE id = ?1").bind(id).execute(db).await?;
    if r.rows_affected() + m.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("fact {id}")));
    }
    Ok(())
}

/// Is `text`, just read out of message `at`, one the user deleted? `before`: what this chat gave until now, each with its
/// message and whether it was deleted. A model words it anew each time, so within one message its nearest of old counts.
fn was_deleted(text: &str, at: &str, before: &[(String, Option<String>, bool)]) -> bool {
    use crate::tools::memory::{overlap, word_set, Overlap};
    let same = |t: &str| overlap(text, t) == Overlap::Covered || overlap(t, text) == Overlap::Covered;
    let words = word_set(text);
    let near = |deleted: bool| {
        let of = before.iter().filter(|b| b.2 == deleted && b.1.as_deref() == Some(at)).map(|b| word_set(&b.0));
        of.map(|w| w.intersection(&words).count() as f64 / w.len().min(words.len()).max(1) as f64).fold(0.0, f64::max)
    };
    before.iter().any(|b| b.2 && same(&b.0)) || near(true) >= 0.5 && near(true) > near(false)
}

const EXTRACT_PROMPT: &str = "You read a conversation and list the decisions made in it and the to-dos it left, \
the people it names and the subjects it keeps coming back to. \
A decision is something the user settled on (a choice, a rule, a plan). A to-do is a concrete action someone still has to do. \
Skip anything only discussed, and skip what was later undone. Take decisions and to-dos from what the user said or agreed to: an assistant's suggestions, checklists and examples are not the user's to-dos, and a task the assistant just did (a page opened, a chart drawn) is not a decision. A first message that says an automation or trigger sent it was not typed by the user: what the assistant drafted or reported in answer (a reply to review, a triage, a prep note) gives no decisions or to-dos, and a login or address in it is no person. People are other people named in it (not the user, not the assistant), \
written as in the conversation. Topics: at most 2 per conversation, only lasting subjects (a project, a thing, a place) that could come up again in another conversation, never a one-off action or question; one to three words each, singular, lower case; when the message starts with a list of existing topics, reuse the exact name of one whenever the subject is the same, and coin a new name only for a new subject. The messages are numbered [n]. \
Answer with JSON only: {\"facts\": [{\"kind\": \"decision\" | \"todo\", \"text\": \"one short sentence\", \"ref\": n}], \
\"people\": [{\"name\": \"Sam\", \"ref\": n}], \"topics\": [{\"name\": \"shed\", \"ref\": n}]}, \
where ref is the message it comes from. Use empty lists when there are none. [brain-extract]";

/// One completion from a provider and model, as plain text.
pub(crate) async fn complete(db: &SqlitePool, http: &reqwest::Client, provider_id: &str, model: &str, system: &str, user: impl Into<crate::llm::types::MessageContent>) -> AppResult<String> {
    Ok(complete_at_cost(db, http, provider_id, model, system, user).await?.0)
}

/// The same, with what it cost, for whom a limit holds.
pub(crate) async fn complete_at_cost(db: &SqlitePool, http: &reqwest::Client, provider_id: &str, model: &str, system: &str, user: impl Into<crate::llm::types::MessageContent>) -> AppResult<(String, crate::usage_history::Cost)> {
    use crate::llm::types::{ChatMessage, ChatRequest, ContentPart, MessageContent};
    let provider = knowledge::load_provider(db, provider_id).await?;
    let msg = |role: &str, content: MessageContent| ChatMessage { role: role.into(), content: Some(content), tool_calls: None, tool_call_id: None, name: None, reasoning_content: None };
    let req = ChatRequest {
        model: model.to_string(),
        messages: vec![msg("system", MessageContent::Text(system.to_string())), msg("user", user.into())],
        temperature: Some(0.1),
        max_tokens: Some(2000),
        top_p: None,
        tools: None,
        tool_choice: None,
        reasoning_effort: None,
        chat_template_kwargs: None,
        thinking_extra: Default::default(),
        thinking_ask: None,
        stream_options: None,
        stream: false,
    };
    let client = LlmClient::new(http, &provider.base_url, provider.api_key.as_deref());
    let resp = client.chat_completion(&req).await?;
    let cost = crate::usage_history::cost_of_one(db, &provider.base_url, model, resp.usage.as_ref()).await;
    let text = resp
        .choices
        .first()
        .and_then(|c| match &c.message.content {
            Some(MessageContent::Text(s)) => Some(s.clone()),
            Some(MessageContent::Parts(parts)) => Some(
                parts.iter().filter_map(|p| if let ContentPart::Text { text } = p { Some(text.as_str()) } else { None }).collect::<Vec<_>>().join("\n"),
            ),
            None => None,
        })
        .unwrap_or_default();
    Ok((crate::llm::thinking::strip_thinking_of_reply(&text), cost))
}

/// The provider and model that read a chat for facts: the setting's, else the
/// chat's own provider on its side model (it has already seen the chat).
async fn extract_model(db: &SqlitePool, s: &Setting, chat_id: &str) -> AppResult<(String, String)> {
    if let Some(pid) = blank(&s.extract_provider_id) {
        let p = knowledge::load_provider(db, &pid).await?;
        let model = blank(&s.extract_model).or(p.default_model.clone()).ok_or_else(|| AppError::Invalid("the brain's model: choose one".into()))?;
        return Ok((pid, model));
    }
    let (zone, provider) = crate::commands::messages::effective_zone_and_provider(db, chat_id).await?;
    let model = blank(&s.extract_model).unwrap_or_else(|| crate::llm::cli::side_model(&provider.base_url, &zone.model));
    Ok((provider.id, model))
}

/// The facts in a model's answer: the JSON list in it, kinds checked, refs
/// kept only when they name a message.
pub fn parse_facts(answer: &str, messages: usize) -> Vec<(String, String, Option<usize>)> {
    let (Some(a), Some(b)) = (answer.find('['), answer.rfind(']')) else { return Vec::new() };
    if b < a {
        return Vec::new();
    }
    // One by one: a single odd entry must not lose the rest.
    let raw: Vec<Value> = serde_json::from_str(&answer[a..=b]).unwrap_or_default();
    raw.iter()
        .filter_map(|f| {
            let (kind, text) = (f["kind"].as_str()?, f["text"].as_str()?.trim());
            let r = f["ref"].as_i64().filter(|n| *n >= 1 && (*n as usize) <= messages).map(|n| n as usize - 1);
            (matches!(kind, "decision" | "todo") && !text.is_empty()).then(|| (kind.to_string(), text.chars().take(400).collect(), r))
        })
        .collect()
}

/// What a model's answer about a chat holds: facts, people and topics, each with the message it came from.
#[derive(Debug, Default, PartialEq)]
pub struct Found {
    pub facts: Vec<(String, String, Option<usize>)>,
    pub people: Vec<(String, Option<usize>)>,
    pub topics: Vec<(String, Option<usize>)>,
}

/// The answer to [`EXTRACT_PROMPT`]: a JSON object; a bare list of facts (the older form) still reads.
pub fn parse_answer(answer: &str, messages: usize) -> Found {
    let object = match (answer.find('{'), answer.find('[')) {
        (Some(o), Some(l)) if o < l => true,
        (Some(_), None) => true,
        _ => false,
    };
    let v: Option<Value> = object.then(|| answer.find('{').zip(answer.rfind('}')).filter(|(a, b)| b > a).and_then(|(a, b)| serde_json::from_str(&answer[a..=b]).ok())).flatten();
    let Some(v) = v else { return Found { facts: parse_facts(answer, messages), ..Default::default() } };
    let names = |key: &str, max: usize| -> Vec<(String, Option<usize>)> {
        v[key].as_array().into_iter().flatten().filter_map(|e| {
            let name = e["name"].as_str().or_else(|| e.as_str())?.trim();
            let r = e["ref"].as_i64().filter(|n| *n >= 1 && (*n as usize) <= messages).map(|n| n as usize - 1);
            (!name.is_empty()).then(|| (name.chars().take(60).collect(), r))
        }).take(max).collect()
    };
    Found { facts: parse_facts(&v["facts"].to_string(), messages), people: names("people", 20), topics: names("topics", 2) }
}

/// Read chats that went quiet and changed since last read, within the hourly limit.
async fn extract_due(db: &SqlitePool, http: &reqwest::Client, s: &Setting) -> AppResult<usize> {
    let now = now_ts();
    let done: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM brain_extracted WHERE at > ?1").bind(now - 3_600_000).fetch_one(db).await?;
    let room = s.per_hour.max(0) - done;
    if room <= 0 {
        return Ok(0);
    }
    let due: Vec<(String, String)> = sqlx::query_as(
        "SELECT d.source_id, d.hash FROM kb_documents d LEFT JOIN brain_extracted e ON e.chat_id = d.source_id
          WHERE d.project_id = ?1 AND d.kind = 'chat' AND d.source_at <= ?2 AND (?4 = 1 OR d.source_at >= ?5)
            AND (e.hash IS NULL OR rtrim(e.hash, '~') <> rtrim(d.hash, '~'))
            AND NOT EXISTS (SELECT 1 FROM brain_queue q WHERE q.key = 'facts:chat:' || d.source_id AND q.at > ?6)
          ORDER BY d.source_at DESC LIMIT ?3",
    )
    .bind(BRAIN_ID)
    .bind(now - s.quiet_minutes.max(0) * 60_000)
    .bind(room)
    .bind(s.extract_older)
    .bind(now - RECENT_DAYS * 86_400_000)
    .bind(now)
    .fetch_all(db)
    .await?;
    let mut n = 0;
    for (chat_id, hash) in due {
        let key = format!("facts:chat:{chat_id}");
        if let Err(e) = extract_chat(db, http, s, &chat_id).await {
            tracing::warn!("brain: reading {chat_id} for facts failed: {e}");
            retry_later(db, &key).await?;
            break; // most likely the model's server: the others wait for the next pass
        }
        retry_done(db, &key).await?;
        sqlx::query("INSERT INTO brain_extracted (chat_id, hash, at) VALUES (?1, ?2, ?3) ON CONFLICT(chat_id) DO UPDATE SET hash = excluded.hash, at = excluded.at")
            .bind(&chat_id)
            .bind(&hash)
            .bind(now_ts())
            .execute(db)
            .await?;
        n += 1;
    }
    Ok(n)
}

/// How much of a chat the fact reader sees: its last messages up to this.
const EXTRACT_CHARS: usize = 24_000;

pub async fn extract_chat(db: &SqlitePool, http: &reqwest::Client, s: &Setting, chat_id: &str) -> AppResult<usize> {
    if chat_allowed(db, chat_id).await?.is_none() {
        return Ok(0);
    }
    let mut msgs = chat_messages(db, chat_id).await?;
    // The latest messages, whole, up to the budget. One longer than all of it is cut, or nothing would be read.
    if let Some(last) = msgs.last_mut() {
        let mut end = EXTRACT_CHARS.min(last.2.len());
        while !last.2.is_char_boundary(end) {
            end -= 1;
        }
        if end < last.2.len() {
            // The mark is counted in: over the budget, the message would be left out altogether.
            const CUT: &str = "… [cut]";
            end -= CUT.len();
            while !last.2.is_char_boundary(end) {
                end -= 1;
            }
            last.2.truncate(end);
            last.2.push_str(CUT);
        }
    }
    let mut start = msgs.len();
    let mut used = 0;
    while start > 0 && used + msgs[start - 1].2.len() <= EXTRACT_CHARS {
        start -= 1;
        used += msgs[start].2.len();
    }
    let shown = &msgs[start..];
    if shown.is_empty() {
        return Ok(0);
    }
    let mut transcript = shown.iter().enumerate().map(|(i, m)| format!("[{}] {}: {}", i + 1, speaker(&m.1), m.2)).collect::<Vec<_>>().join("\n\n");
    let known = crate::brain_people::top_topic_names(db).await;
    if !known.is_empty() {
        transcript = format!("Existing topics (reuse one, spelled the same, when the subject is the same): {}\n\n{transcript}", known.join(", "));
    }
    let before: Vec<(String, Option<String>, bool)> = sqlx::query_as("SELECT text, message_id, deleted FROM brain_facts WHERE chat_id = ?1").bind(chat_id).fetch_all(db).await?;
    let gone: Vec<&str> = before.iter().filter(|b| b.2).map(|b| b.0.as_str()).collect();
    if !gone.is_empty() {
        transcript = format!("The user deleted these from the list as wrong. Leave them out, however you would word them:\n- {}\n\n{transcript}", gone.join("\n- "));
    }
    let (pid, model) = extract_model(db, s, chat_id).await?;
    if crate::remote::share::refuse_cli(db, chat_id, &knowledge::load_provider(db, &pid).await?.base_url).await.is_err() {
        return Ok(0);
    }
    let answer = complete(db, http, &pid, &model, EXTRACT_PROMPT, transcript).await?;
    // Nothing readable (an empty answer, one cut off): what was found before stands, rather than be wiped.
    let json = answer.find(['{', '[']).zip(answer.rfind(['}', ']'])).filter(|(a, b)| a < b);
    if !json.is_some_and(|(a, b)| serde_json::from_str::<Value>(&answer[a..=b]).is_ok()) {
        tracing::warn!("brain: the answer about {chat_id} could not be read");
        return Ok(0);
    }
    let all = parse_answer(&answer, shown.len());
    let found = all.facts;
    let read = serde_json::to_string(&shown.iter().map(|m| &m.0).collect::<Vec<_>>())?;
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    // Only what came from the messages just read is replaced: a long chat's early decisions are not in them.
    sqlx::query(
        "DELETE FROM brain_facts WHERE chat_id = ?1 AND deleted = 0 AND (message_id IS NULL OR message_id IN (SELECT value FROM json_each(?2))
            OR message_id NOT IN (SELECT id FROM messages WHERE chat_id = ?1))",
    )
    .bind(chat_id)
    .bind(&read)
    .execute(&mut *tx)
    .await?;
    for (kind, text, r) in &found {
        let m = r.map(|i| &shown[i]).unwrap_or(&shown[shown.len() - 1]);
        if was_deleted(text, &m.0, &before) {
            continue;
        }
        sqlx::query("INSERT INTO brain_facts (id, kind, text, chat_id, message_id, at, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)")
            .bind(new_id())
            .bind(kind)
            .bind(text)
            .bind(chat_id)
            .bind(&m.0)
            .bind(m.3)
            .bind(now_ts())
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    // People and topics: the guests of a shared chat, and who and what the model named.
    let at = |r: Option<usize>| r.map(|i| &shown[i]).map(|m| (m.0.clone(), m.3, m.2.chars().take(200).collect::<String>()));
    let guests: Vec<(String, String, i64, String)> = sqlx::query_as(
        "SELECT author, id, created_at, content FROM messages WHERE chat_id = ?1 AND author IS NOT NULL AND author <> '' ORDER BY created_at",
    ).bind(chat_id).fetch_all(db).await?;
    let mut people: Vec<crate::brain_people::Found> = Vec::new();
    for (name, id, t, content) in guests {
        if !people.iter().any(|p| p.0 == name) {
            people.push((name, Some((id, t, visible_text(&content).chars().take(200).collect()))));
        }
    }
    people.extend(all.people.into_iter().map(|(n, r)| (n, at(r))));
    let topics: Vec<crate::brain_people::Found> = all.topics.into_iter().map(|(n, r)| (n, at(r))).collect();
    crate::brain_people::store_chat(db, chat_id, &read, &people, &topics).await?;
    Ok(found.len())
}

// ── ask ──────────────────────────────────────────────────────────────────────

const ASK_PROMPT: &str = "Answer the user's question from the numbered sources only: their chats, boards, notes and files, \
and the decisions and to-dos taken from their chats. Cite every claim with its source number in square brackets, e.g. [2]. \
If the sources do not answer it, say so in one sentence. Be brief. [brain-ask]";

/// The provider and model that write answers: the brain's model when set,
/// else the base zone's (or the first zone's) provider on its side model.
pub(crate) async fn ask_model(db: &SqlitePool, s: &Setting) -> Option<(String, String)> {
    if let Some(pid) = blank(&s.extract_provider_id) {
        let p = knowledge::load_provider(db, &pid).await.ok()?;
        return Some((pid, blank(&s.extract_model).or(p.default_model)?));
    }
    let zid = match crate::limit_resume::app_setting(db, "baseZoneId").await.as_str().filter(|z| !z.is_empty()) {
        Some(z) => z.to_string(),
        None => sqlx::query_scalar("SELECT id FROM zones WHERE chat_id IS NULL ORDER BY created_at LIMIT 1").fetch_optional(db).await.ok()??,
    };
    let (zone, provider) = crate::commands::messages::load_zone_and_provider(db, &zid).await.ok()?;
    Some((provider.id.clone(), crate::llm::cli::side_model(&provider.base_url, &zone.model)))
}

/// Decisions and to-dos for a question: those whose words match, and those of the chats the passages came from.
async fn related_facts(db: &SqlitePool, question: &str, hits: &[Hit], entities: &[String]) -> AppResult<Vec<Fact>> {
    let filter = crate::brain_people::EntityFilter::load(db, entities).await?;
    // A passage from a chat or an email brings in that source's own decisions and to-dos.
    let chats: std::collections::HashSet<&str> = hits.iter().filter(|h| h.kind == "chat").map(|h| h.source_id.as_str()).collect();
    let mails: std::collections::HashSet<&str> = hits.iter().filter(|h| h.kind == "email").map(|h| h.source_id.as_str()).collect();
    let matched: std::collections::HashSet<String> = all_facts(db, None, Some(question)).await?.into_iter().map(|f| f.id).collect();
    let mut out: Vec<Fact> = all_facts(db, None, None).await?.into_iter()
        .filter(|f| matched.contains(&f.id) || chats.contains(f.chat_id.as_str()) || f.mail_id.as_deref().is_some_and(|m| mails.contains(m)))
        .filter(|f| filter.is_empty() || filter.passes_fact(f))
        .collect();
    out.sort_by_key(|f| (!matched.contains(&f.id), f.kind != "decision"));
    out.truncate(8);
    Ok(out)
}

/// A question asked of everything: the matching decisions and passages as
/// numbered sources, and an answer citing them when a model is at hand.
pub async fn ask(db: &SqlitePool, http: &reqwest::Client, question: &str, entities: &[String]) -> AppResult<Value> {
    let question = question.trim();
    if question.is_empty() {
        return Err(AppError::Invalid("question is required".into()));
    }
    let hits = search(db, http, &Query { q: question.to_string(), limit: Some(8), entities: entities.to_vec(), ..Default::default() }).await?;
    let facts = related_facts(db, question, &hits, entities).await?;
    let mut sources: Vec<Value> = Vec::new();
    for f in &facts {
        sources.push(json!({ "n": sources.len() + 1, "kind": f.kind, "sourceKind": f.from(), "sourceId": f.source_id(), "ref": f.message_id, "title": f.chat_title, "at": f.at, "text": f.text }));
    }
    for h in &hits {
        sources.push(json!({ "n": sources.len() + 1, "kind": h.kind, "sourceKind": h.kind, "sourceId": h.source_id, "ref": h.reference, "title": h.title, "at": h.at, "text": h.text, "path": h.path }));
    }
    if sources.is_empty() {
        return Ok(json!({ "answer": "Nothing in your chats, boards, notes or files matches that.", "sources": [] }));
    }
    let s = setting(db).await;
    let Some((pid, model)) = ask_model(db, &s).await else {
        return Ok(json!({ "answer": null, "sources": sources, "note": "No model to write an answer; the sources are below." }));
    };
    let asked = stems(question);
    // The page shows each source's plain line; the model reads more of it, as written.
    let read = |i: usize, v: &Value| i.checked_sub(facts.len()).map_or_else(|| v["text"].as_str().unwrap_or("").to_string(), |h| brain_snippet::passage(&hits[h].raw, &asked));
    let context = sources
        .iter()
        .enumerate()
        .map(|(i, v)| format!("[{}] ({} \"{}\", {}) {}", v["n"], v["kind"].as_str().unwrap_or(""), v["title"].as_str().unwrap_or(""), fmt_day(v["at"].as_i64().unwrap_or(0)), read(i, v)))
        .collect::<Vec<_>>()
        .join("\n\n");
    match complete(db, http, &pid, &model, ASK_PROMPT, format!("Sources:\n{context}\n\nQuestion: {question}")).await {
        Ok(answer) => Ok(json!({ "answer": answer.trim(), "sources": sources })),
        Err(e) => Ok(json!({ "answer": null, "sources": sources, "error": e.to_string(), "note": "Couldn't get an answer. The sources are below." })),
    }
}

fn fmt_day(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms).map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d").to_string()).unwrap_or_default()
}

// ── the tool ─────────────────────────────────────────────────────────────────

/// `ask_everything`: decisions and passages as numbered sources for the zone's
/// model to answer from. It writes the answer itself, so no second model call.
pub async fn run_tool(args: &Value, db: &SqlitePool, http: &reqwest::Client) -> AppResult<String> {
    let query = args["query"].as_str().unwrap_or("").trim();
    if query.is_empty() {
        return Ok(json!({ "error": "query is required" }).to_string());
    }
    let kinds: Vec<String> = args["kinds"].as_array().map(|a| a.iter().filter_map(|k| k.as_str().map(String::from)).collect()).unwrap_or_default();
    let with_facts = kinds.is_empty() || kinds.iter().any(|k| k == "chat");
    let entities: Vec<String> = ["person", "topic"].iter().filter_map(|k| args[*k].as_str()).map(String::from).collect();
    let hits = match search(db, http, &Query { q: query.into(), kinds, limit: Some(8), entities: entities.clone(), ..Default::default() }).await {
        Ok(h) => h,
        Err(AppError::Invalid(e)) => return Ok(json!({ "error": e }).to_string()),
        Err(e) => return Err(e),
    };
    let facts = if with_facts { related_facts(db, query, &hits, &entities).await? } else { Vec::new() };
    let asked = stems(query);
    let mut results: Vec<Value> = Vec::new();
    for f in facts.iter().take(6) {
        results.push(json!({ "ref": results.len() + 1, "kind": f.kind, "text": f.text, "source": format!("{} \"{}\"", if f.board_id.is_some() { "notebook" } else { f.from() }, f.chat_title), "date": fmt_day(f.at), "chat_id": f.chat_id, "mail_id": f.mail_id, "board_id": f.board_id, "message_id": f.message_id }));
    }
    for h in &hits {
        let source = match h.kind.as_str() { "file" => h.path.clone().unwrap_or_else(|| h.title.clone()), k => format!("{k} \"{}\"", h.title) };
        results.push(json!({ "ref": results.len() + 1, "kind": h.kind, "text": brain_snippet::passage(&h.raw, &asked), "source": source, "date": fmt_day(h.at), "id": h.source_id, "at": h.reference }));
    }
    if results.is_empty() {
        return Ok(json!({ "results": [], "note": "Nothing in the user's chats, boards, memories or files matches." }).to_string());
    }
    Ok(json!({ "results": results, "citation_instructions": "Cite what you use inline with its ref in square brackets, e.g. [1]." }).to_string())
}

// ── status ───────────────────────────────────────────────────────────────────

pub async fn status(db: &SqlitePool) -> AppResult<Value> {
    let s = setting(db).await;
    let counts: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT COALESCE(kind, 'file'), COUNT(*), COALESCE(SUM(chunk_count), 0) FROM kb_documents WHERE status <> 'removed' GROUP BY COALESCE(kind, 'file')",
    )
    .fetch_all(db)
    .await?;
    let mut by_kind = serde_json::Map::new();
    for (k, docs, chunks) in counts {
        by_kind.insert(k, json!({ "documents": docs, "chunks": chunks }));
    }
    let seq: i64 = sqlx::query_scalar("SELECT seq FROM brain_cursor WHERE id = 1").fetch_one(db).await?;
    let pending: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sync_log WHERE seq > ?1 AND tbl IN ('chats','messages','boards','memories')").bind(seq).fetch_one(db).await?;
    let mut facts: std::collections::BTreeMap<String, i64> = Default::default();
    for f in all_facts(db, None, None).await? {
        *facts.entry(f.kind).or_default() += 1;
    }
    let optout: Vec<(String, String)> = sqlx::query_as("SELECT kind, id FROM brain_optout").fetch_all(db).await?;
    let embedding = embed_choice(db, &s).await;
    let providers: Vec<(String, String)> = sqlx::query_as("SELECT id, base_url FROM providers ORDER BY rowid").fetch_all(db).await?;
    let without_vectors: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM kb_documents WHERE project_id = ?1 AND hash LIKE '%~'").bind(BRAIN_ID).fetch_one(db).await?;
    let older_unread: i64 = if s.extract_older { 0 } else {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM kb_documents d LEFT JOIN brain_extracted e ON e.chat_id = d.source_id
              WHERE d.project_id = ?1 AND d.kind = 'chat' AND d.source_at < ?2 AND (e.hash IS NULL OR rtrim(e.hash, '~') <> rtrim(d.hash, '~'))",
        )
        .bind(BRAIN_ID)
        .bind(now_ts() - RECENT_DAYS * 86_400_000)
        .fetch_one(db)
        .await?
    };
    let (people, topics) = crate::brain_people::counts(db).await;
    Ok(json!({
        "enabled": s.enabled,
        "people": people,
        "topics": topics,
        "sources": by_kind,
        "pendingChanges": pending,
        "readTo": seq,
        "embedding": match &embedding { Ok(Some((p, m))) => json!({ "providerId": p, "model": m }), _ => Value::Null },
        "embeddingNote": embedding.err(),
        "localProviders": providers.iter().filter(|(_, url)| is_local(url)).map(|(id, _)| id).collect::<Vec<_>>(),
        "search": if matches!(embed_choice(db, &s).await, Ok(Some(_))) { "keyword and meaning" } else { "keyword" },
        "waitingForVectors": without_vectors,
        "extract": s.extract,
        "extractOlder": s.extract_older,
        "olderChatsUnread": older_unread,
        "facts": facts.into_iter().collect::<std::collections::HashMap<_, _>>(),
        "optedOut": {
            "chats": optout.iter().filter(|o| o.0 == "chat").map(|o| &o.1).collect::<Vec<_>>(),
            "projects": optout.iter().filter(|o| o.0 == "project").map(|o| &o.1).collect::<Vec<_>>(),
        },
    }))
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn an_emails_todo_comes_with_the_email_passage_into_answers() {
        let db = db().await;
        sqlx::query("INSERT INTO brain_mail_sources (id, enabled, facts) VALUES ('s', 1, 1)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO brain_mail (id, source_id, ext_id, subject, sender, recipients, at, body) VALUES ('m', 's', 'e', 'Site visit', 'Hemi', '', 5, '')").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO brain_mail_facts (id, kind, text, mail_id, at, created_at) VALUES ('f', 'todo', 'Confirm the delivery address', 'm', 5, 5)").execute(&db).await.unwrap();
        let hit = |kind: &str, id: &str| Hit { kind: kind.into(), source_id: id.into(), title: "t".into(), reference: None, at: 5, text: "x".into(), marks: Vec::new(), raw: String::new(), project_id: None, path: None };
        let got = related_facts(&db, "what must I send zzz", &[hit("email", "m")], &[]).await.unwrap();
        assert_eq!(got.len(), 1, "the email passage brings its to-do though no word matches");
        assert!(related_facts(&db, "what must I send zzz", &[hit("email", "other")], &[]).await.unwrap().is_empty());
    }

    #[test]
    fn the_fact_reader_is_told_automation_chats_are_not_the_users() {
        // Real model, 13 Dec: a reply draft and a triage in an automation's chat came out as the user's to-dos.
        assert!(EXTRACT_PROMPT.contains("reuse the exact name"));
        assert!(EXTRACT_PROMPT.contains("automation or trigger sent it") && EXTRACT_PROMPT.contains("no decisions or to-dos"));
    }

    use super::*;

    fn p(r: &str, at: i64, t: &str) -> Piece {
        Piece { reference: r.into(), at, text: t.into() }
    }

    #[tokio::test]
    async fn what_was_deleted_or_left_out_stops_answering_at_once() {
        let db = db().await;
        ensure_project(&db).await.unwrap();
        chat(&db, "c", "t", None, &[("user", "the zeolite order")]).await;
        chat(&db, "d", "t", None, &[("user", "the zeolite delivery")]).await;
        sqlx::query("INSERT INTO memories (id, scope, content, origin_chat_id, created_at, updated_at) VALUES ('m', 'global', 'zeolite supplier is Acme', 'c', 0, 0)").execute(&db).await.unwrap();
        for (kind, id) in [("chat", "c"), ("chat", "d"), ("memory", "m")] {
            index_one(&db, &None, kind, id).await.unwrap();
        }
        let found = || async {
            let q = Query { q: "zeolite".into(), ..Default::default() };
            let mut v: Vec<String> = search(&db, &reqwest::Client::new(), &q).await.unwrap().into_iter().map(|h| h.source_id).collect();
            v.sort();
            v
        };
        assert_eq!(found().await, ["c", "d", "m"]);
        // Deleted, before (or without) a pass.
        sqlx::query("DELETE FROM chats WHERE id = 'd'").execute(&db).await.unwrap();
        assert_eq!(found().await, ["c", "m"]);
        // Left out: what was remembered in it goes too, and comes back with it.
        set_optout(&db, "chat", "c", true).await.unwrap();
        assert!(found().await.is_empty(), "{:?}", found().await);
        set_optout(&db, "chat", "c", false).await.unwrap();
        assert_eq!(found().await, ["c", "m"]);
        sqlx::query("UPDATE chats SET lock_kind = 'app' WHERE id = 'c'").execute(&db).await.unwrap();
        assert!(found().await.is_empty(), "locked: {:?}", found().await);
        sqlx::query("DELETE FROM memories WHERE id = 'm'").execute(&db).await.unwrap();
        sqlx::query("UPDATE chats SET lock_kind = NULL WHERE id = 'c'").execute(&db).await.unwrap();
        assert_eq!(found().await, ["c"]);
    }

    #[tokio::test]
    async fn deleted_and_edited_words_are_not_found_before_the_next_pass() {
        let db = db().await;
        let http = reqwest::Client::new();
        let long = "long filler ".repeat(200);
        chat(&db, "c", "t", None, &[("user", "the zeolite order"), ("assistant", &long), ("user", "a zeolite invoice"), ("assistant", "the pumice stays")]).await;
        chat(&db, "d", "t", None, &[("user", "one zeolite sample")]).await;
        sqlx::query("INSERT INTO boards (id, title, items, created_at, updated_at) VALUES ('b', 'Site', '[{\"t\":\"note\",\"id\":\"n\",\"s\":\"zeolite on a note\"}]', 0, 0)").execute(&db).await.unwrap();
        pass(&db, &http).await.unwrap();
        let found = |q: &'static str, limit: usize| {
            let (db, http) = (db.clone(), http.clone());
            async move {
                let mut v: Vec<String> = search(&db, &http, &Query { q: q.into(), limit: Some(limit), ..Default::default() }).await.unwrap().into_iter().map(|h| h.reference.unwrap()).collect();
                v.sort();
                v
            }
        };
        assert_eq!(found("zeolite", 20).await, ["c-m0", "c-m2", "d-m0", "n"]);
        // A chat that only grew keeps what was found in it.
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('new', 'c', 'user', '[{\"type\":\"text\",\"text\":\"later\"}]', 9000)").execute(&db).await.unwrap();
        assert_eq!(found("zeolite", 20).await, ["c-m0", "c-m2", "d-m0", "n"]);
        sqlx::query("DELETE FROM messages WHERE id = 'c-m2'").execute(&db).await.unwrap();
        assert_eq!(found("zeolite", 20).await, ["c-m0", "d-m0", "n"]);
        assert_eq!(found("pumice", 20).await, ["c-m3"], "what shared its passage is still found");
        sqlx::query("UPDATE boards SET items = '[]' WHERE id = 'b'").execute(&db).await.unwrap();
        sqlx::query("UPDATE messages SET content = '[{\"type\":\"text\",\"text\":\"one basalt sample\"}]' WHERE id = 'd-m0'").execute(&db).await.unwrap();
        assert_eq!(found("zeolite", 1).await, ["c-m0"], "the next best takes the place of what is gone");
        pass(&db, &http).await.unwrap();
        assert_eq!((found("zeolite", 20).await, found("pumice", 20).await), (vec!["c-m0".to_string()], vec!["c-m3".to_string()]));
    }

    /// T462: what an edit leaves unchanged is found at once, not at the next pass (never, with indexing off); what it took out is not, nor shown.
    #[tokio::test]
    async fn words_an_edit_leaves_are_still_found_before_the_next_pass() {
        let db = db().await;
        let http = reqwest::Client::new();
        let para = |w: &str| format!("{w} {}", "plain filler words about nothing much ".repeat(30));
        let long = |third: &str| format!("{}\n\n{}\n\n{}\n\n{}", para("first"), para("second"), para(third), para("fourth basalt"));
        chat(&db, "c", "t", None, &[("user", "hello there"), ("assistant", "the zeolite order is 5 tons"), ("user", "pumice too")]).await;
        chat(&db, "s", "t", None, &[("user", "a secret feldspar"), ("assistant", "the gypsum order is 7 tons"), ("user", "bye")]).await;
        chat(&db, "l", "t", None, &[("user", &long("obsidian swordfish"))]).await;
        let mut items = vec![json!({"t":"note","id":"n1","s":"kaolin arrives monday with swordfish"}), json!({"t":"note","id":"n2","s":"nothing here"})];
        sqlx::query("INSERT INTO boards (id, title, items, created_at, updated_at) VALUES ('b', 'Site', ?1, 0, 0)").bind(json!(items).to_string()).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO memories (id, scope, title, content, created_at, updated_at) VALUES ('m', 'global', 'Supplier', 'bauxite comes from Acme swordfish', 0, 0)").execute(&db).await.unwrap();
        pass(&db, &http).await.unwrap();
        let text = |t: &str| json!([{ "type": "text", "text": t }]).to_string();
        let edit = |id: &'static str, t: String| sqlx::query("UPDATE messages SET content = ?1 WHERE id = ?2").bind(text(&t)).bind(id).execute(&db);
        edit("c-m1", "the zeolite order is 6 tons".into()).await.unwrap();
        // The first of a passage deleted, the second edited.
        sqlx::query("DELETE FROM messages WHERE id = 's-m0'").execute(&db).await.unwrap();
        edit("s-m1", "the gypsum order is 8 tons".into()).await.unwrap();
        edit("l-m0", long("obsidian tuna")).await.unwrap();
        // Edited and brought to the front of the others.
        items[0]["s"] = json!("kaolin arrives tuesday");
        items.reverse();
        sqlx::query("UPDATE boards SET items = ?1 WHERE id = 'b'").bind(json!(items).to_string()).execute(&db).await.unwrap();
        sqlx::query("UPDATE memories SET content = 'bauxite comes from Bolt' WHERE id = 'm'").execute(&db).await.unwrap();
        let check = |when: &'static str| {
            let db = db.clone();
            async move {
                for (q, id, now) in [("zeolite", "c", "6 tons"), ("gypsum", "s", "8 tons"), ("obsidian", "l", "tuna"), ("basalt", "l", "basalt"), ("kaolin", "b", "tuesday"), ("bauxite", "m", "Bolt")] {
                    let hits = find(&db, q).await;
                    assert_eq!(hits.iter().map(|h| h.source_id.as_str()).collect::<Vec<_>>(), [id], "{q} {when}: {hits:?}");
                    assert!(hits[0].raw.contains(now) && hits[0].marks.iter().any(|m| m == q), "{q} {when}: {hits:?}");
                    for old in ["swordfish", "5 tons", "7 tons", "monday", "Acme", "feldspar"] {
                        assert!(!hits[0].raw.contains(old) && !hits[0].text.contains(old), "{q} shows {old} {when}: {hits:?}");
                    }
                }
                for q in ["swordfish", "feldspar", "monday", "acme"] {
                    assert!(find(&db, q).await.is_empty(), "{q} {when}");
                }
            }
        };
        check("before the pass").await;
        pass(&db, &http).await.unwrap();
        check("after it").await;
    }

    /// T462: each changed passage shows its own words, one that is new takes no other's place, and the dates asked for hold.
    #[tokio::test]
    async fn edited_words_stand_in_their_own_passage_once() {
        let db = db().await;
        let http = reqwest::Client::new();
        let pad = |w: &str| format!("{w} {}", "plain filler words about nothing much ".repeat(30));
        chat(&db, "c", "t", None, &[("user", "zeolite one"), ("assistant", &pad("A")), ("user", "zeolite two is 5 tons of it"), ("assistant", &pad("B"))]).await;
        pass(&db, &http).await.unwrap();
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM kb_chunks").fetch_one(&db).await.unwrap(), 2, "two messages in each");
        sqlx::query("DELETE FROM messages WHERE id = 'c-m0'").execute(&db).await.unwrap();
        sqlx::query("UPDATE messages SET content = '[{\"type\":\"text\",\"text\":\"zeolite two is 6 tons of it\"}]' WHERE id = 'c-m2'").execute(&db).await.unwrap();
        let refs = |q: Query| { let (db, http) = (db.clone(), http.clone()); async move { search(&db, &http, &q).await.unwrap().into_iter().map(|h| h.reference.unwrap()).collect::<Vec<_>>() } };
        let q = || Query { q: "zeolite".into(), ..Default::default() };
        assert_eq!(refs(q()).await, ["c-m2"]);
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('new', 'c', 'user', '[{\"type\":\"text\",\"text\":\"zeolite three\"}]', 9000)").execute(&db).await.unwrap();
        assert_eq!(refs(Query { to: Some(5000), ..q() }).await, ["c-m2"], "nothing from after the dates asked for");
        assert!(refs(q()).await.contains(&"c-m2".to_string()));
    }

    /// T462: a chat found by its title stays when its first message is edited or deleted; not by a title it no longer has.
    #[tokio::test]
    async fn a_chat_found_by_its_title_stays_when_its_first_message_changes() {
        let db = db().await;
        for id in ["a", "b", "r"] {
            chat(&db, id, "Orchard irrigation", None, &[("user", &format!("{id} {}", "when should the pumps run ".repeat(60))), ("assistant", "at dawn")]).await;
        }
        chat(&db, "e", "Orchard irrigation", None, &[("user", "short")]).await;
        pass(&db, &reqwest::Client::new()).await.unwrap();
        sqlx::query("DELETE FROM messages WHERE id = 'a-m0'").execute(&db).await.unwrap();
        sqlx::query("UPDATE messages SET content = '[{\"type\":\"text\",\"text\":\"quite other words\"}]' WHERE id IN ('b-m0', 'e-m0')").execute(&db).await.unwrap();
        sqlx::query("UPDATE chats SET title = 'Plans' WHERE id = 'r'").execute(&db).await.unwrap();
        let check = || async {
            let hits = find(&db, "orchard irrigation").await;
            let mut ids: Vec<&str> = hits.iter().map(|h| h.source_id.as_str()).collect();
            ids.sort();
            assert_eq!(ids, ["a", "b", "e"], "{hits:?}");
            for h in &hits {
                assert!(!h.raw.contains("pumps") && !h.text.contains("pumps") && !h.raw.is_empty(), "{h:?}");
            }
        };
        check().await;
        pass(&db, &reqwest::Client::new()).await.unwrap();
        check().await;
    }

    #[tokio::test]
    async fn a_word_found_mostly_where_it_may_not_be_shown_still_finds_the_rest() {
        let db = db().await;
        ensure_project(&db).await.unwrap();
        // More better-ranked passages than are checked first, all behind a lock.
        let long = "zeolite ".repeat(130);
        let many: Vec<(&str, &str)> = (0..NEAR + 50).map(|_| ("user", long.as_str())).collect();
        chat(&db, "shut", "t", None, &many).await;
        chat(&db, "open", "t", None, &[("user", "the zeolite order came in this morning")]).await;
        for id in ["shut", "open"] {
            index_one(&db, &None, "chat", id).await.unwrap();
        }
        sqlx::query("UPDATE chats SET lock_kind = 'app' WHERE id = 'shut'").execute(&db).await.unwrap();
        let q = Query { q: "zeolite".into(), ..Default::default() };
        let found: Vec<String> = search(&db, &reqwest::Client::new(), &q).await.unwrap().into_iter().map(|h| h.source_id).collect();
        assert_eq!(found, ["open"]);
    }

    #[test]
    fn short_pieces_share_a_chunk_that_points_at_the_first() {
        let c = chunk_pieces(&[p("m1", 1, "You: hello"), p("m2", 2, "Assistant: hi"), p("m3", 3, "  ")]);
        assert_eq!(c, vec![p("m1", 1, "You: hello\nAssistant: hi")]);
    }

    #[test]
    fn a_full_chunk_starts_the_next_and_a_long_piece_is_split_in_place() {
        let big = "word ".repeat(400); // 2000 chars, over one chunk
        let mid = "x".repeat(900);
        let c = chunk_pieces(&[p("a", 1, &mid), p("b", 2, &mid), p("c", 3, &big), p("d", 4, "tail")]);
        assert_eq!(c[0].reference, "a");
        assert_eq!(c[1].reference, "b", "two 900-char pieces do not fit one 1200-char chunk");
        assert!(c[2..c.len() - 1].iter().all(|x| x.reference == "c" && x.at == 3), "every part of the long piece points at it");
        assert!(c.len() >= 5);
        assert_eq!(c.last().unwrap(), &p("d", 4, "tail"));
        assert!(c.iter().all(|x| x.text.chars().count() <= knowledge::CHUNK_CHARS));
    }

    #[test]
    fn only_addresses_on_this_computer_or_network_count_as_local() {
        for u in ["http://127.0.0.1:11434/v1", "http://localhost:1234/v1", "http://192.168.1.3:8000", "http://10.0.0.2", "http://100.67.198.76:8080/v1", "http://mini.local:11434", "http://[::1]:11434", "http://box.tail1234.ts.net"] {
            assert!(is_local(u), "{u}");
        }
        for u in ["https://api.openai.com/v1", "https://openrouter.ai/api/v1", "http://8.8.8.8", "http://100.200.1.1", "not a url"] {
            assert!(!is_local(u), "{u}");
        }
    }

    #[test]
    fn a_models_facts_are_read_from_the_json_in_its_answer() {
        let a = "Sure:\n[{\"kind\":\"decision\",\"text\":\"Use last-write-wins\",\"ref\":2},{\"kind\":\"todo\",\"text\":\"Write the test\",\"ref\":9},{\"kind\":\"idea\",\"text\":\"x\"}]";
        assert_eq!(parse_facts(a, 3), vec![("decision".into(), "Use last-write-wins".into(), Some(1)), ("todo".into(), "Write the test".into(), None)]);
        assert!(parse_facts("none", 3).is_empty());
        assert!(parse_facts("] [", 3).is_empty());
    }

    #[tokio::test]
    async fn everything_reads_yo_as_e_and_keeps_short_i_apart() {
        let db = db().await;
        let http = reqwest::Client::new();
        chat(&db, "yo", "Ёлка", None, &[("user", "Купить ёлку")]).await;
        chat(&db, "i", "Дом", None, &[("user", "мой дом")]).await;
        chat(&db, "ii", "Дома", None, &[("user", "мои дома")]).await;
        pass(&db, &http).await.unwrap();
        for (asked, found) in [("елку", "yo"), ("ЕЛКА", "yo"), ("мой", "i"), ("мои", "ii")] {
            let hits = search(&db, &http, &Query { q: asked.into(), ..Default::default() }).await.unwrap();
            assert_eq!(hits.iter().map(|h| h.source_id.as_str()).collect::<Vec<_>>(), [found], "{asked}");
        }
        let marked = search(&db, &http, &Query { q: "елку".into(), ..Default::default() }).await.unwrap();
        assert!(!marked[0].marks.is_empty(), "the word is marked: {}", marked[0].text);
    }

    #[test]
    fn a_question_finds_other_forms_of_its_words() {
        assert_eq!(stem_query("What did I decide about sync conflicts?").as_deref(), Some("\"sync\"* OR \"conflict\"*"), "the framing words go");
        assert_eq!(stem_query("planning \"x\" AND decided-ish"), Some("\"plann\"* OR \"decided-ish\"*".to_string()));
        assert_eq!(stem_query("? a what"), None);
    }

    async fn db() -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::query("PRAGMA foreign_keys = ON").execute(&db).await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        knowledge::drop_words_copy(&db).await.unwrap();
        db
    }

    async fn chat(db: &SqlitePool, id: &str, title: &str, project: Option<&str>, msgs: &[(&str, &str)]) {
        sqlx::query("INSERT INTO chats (id, title, project_id, created_at, updated_at) VALUES (?1, ?2, ?3, 0, 0)").bind(id).bind(title).bind(project).execute(db).await.unwrap();
        for (i, (role, text)) in msgs.iter().enumerate() {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, ?2, ?3, ?4, ?5)")
                .bind(format!("{id}-m{i}"))
                .bind(id)
                .bind(role)
                .bind(json!([{ "type": "text", "text": text }, { "type": "hidden_text", "text": "secret attachment body" }]).to_string())
                .bind(1000 + i as i64)
                .execute(db)
                .await
                .unwrap();
        }
    }

    async fn indexed(db: &SqlitePool, path: &str) -> bool {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM kb_documents WHERE project_id = ?1 AND path = ?2)").bind(BRAIN_ID).bind(path).fetch_one(db).await.unwrap()
    }

    /// As if the wait before the next try had passed.
    async fn later(db: &SqlitePool) {
        sqlx::query("UPDATE brain_queue SET at = 0").execute(db).await.unwrap();
    }

    #[test]
    fn a_boards_pdf_is_read_again_only_when_the_file_changes() {
        let dir = std::env::temp_dir().join(format!("mz-pdf-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt"); // any readable document stands in for the PDF
        std::fs::write(&path, "first").unwrap();
        let then = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(pdf_text(&path).as_deref(), Some("first"));
        std::fs::write(&path, "other").unwrap();
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(then).unwrap();
        assert_eq!(pdf_text(&path).as_deref(), Some("first"), "same size and time: not read again");
        std::fs::write(&path, "a longer one").unwrap();
        assert_eq!(pdf_text(&path).as_deref(), Some("a longer one"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn a_source_that_failed_to_index_is_tried_again_later() {
        let db = db().await;
        let http = reqwest::Client::new();
        chat(&db, "c", "Garden", None, &[("user", "tomatoes")]).await;
        sqlx::query("CREATE TRIGGER no BEFORE INSERT ON kb_documents WHEN NEW.path = 'chat:c' BEGIN SELECT RAISE(ABORT, 'no'); END").execute(&db).await.unwrap();
        assert!(!pass(&db, &http).await.unwrap().errors.is_empty());
        // Not straight away, so a fault that stays is not hammered.
        assert!(pass(&db, &http).await.unwrap().errors.is_empty());
        sqlx::query("DROP TRIGGER no").execute(&db).await.unwrap();
        later(&db).await;
        pass(&db, &http).await.unwrap();
        assert!(indexed(&db, "chat:c").await);
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM brain_queue").fetch_one(&db).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn an_email_stays_in_everything_when_the_index_is_started_over() {
        let db = db().await;
        let http = reqwest::Client::new();
        // A Gmail box with no sign-in: nothing is fetched, what is stored stays.
        sqlx::query("INSERT INTO brain_mail_sources (id, enabled) VALUES ('gmail', 1)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO brain_mail (id, source_id, ext_id, subject, sender, recipients, at, body) VALUES ('m', 'gmail', 'e', 'Zeolite quote', 'Hemi', '', 5, 'x')").execute(&db).await.unwrap();
        pass(&db, &http).await.unwrap();
        assert!(indexed(&db, "email:m").await);
        reset(&db).await.unwrap(); // what a change of embedding model does
        pass(&db, &http).await.unwrap();
        assert!(indexed(&db, "email:m").await);
    }

    #[tokio::test]
    async fn a_recording_written_up_after_its_board_was_read_is_found() {
        let db = db().await;
        let http = reqwest::Client::new();
        sqlx::query("INSERT INTO boards (id, title, items, pages, created_at, updated_at) VALUES ('b', 'Site', '[]', '[]', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO notebooks (id, board_id, title, created_at, updated_at) VALUES ('n', 'b', 'Visit', 0, 0)").execute(&db).await.unwrap();
        pass(&db, &http).await.unwrap();
        sqlx::query("UPDATE notebooks SET summary = '{\"summary\":\"order the zeolite\"}' WHERE id = 'n'").execute(&db).await.unwrap();
        pass(&db, &http).await.unwrap();
        assert_eq!(find(&db, "zeolite").await.len(), 1);
        sqlx::query("DELETE FROM notebooks").execute(&db).await.unwrap();
        pass(&db, &http).await.unwrap();
        assert!(find(&db, "zeolite").await.is_empty(), "and leaves with it");
    }

    #[tokio::test]
    async fn an_old_decision_is_still_found_by_its_words() {
        let db = db().await;
        chat(&db, "c", "t", None, &[]).await;
        for i in 0..520 {
            sqlx::query("INSERT INTO brain_facts (id, kind, text, chat_id, at, created_at) VALUES (?1, 'decision', ?2, 'c', ?3, 0)")
                .bind(format!("f{i}")).bind(if i == 0 { "Use zeolite".to_string() } else { format!("thing {i}") }).bind(i as i64).execute(&db).await.unwrap();
        }
        assert_eq!(facts(&db, None, Some("zeolite")).await.unwrap().len(), 1);
        assert_eq!(facts(&db, None, None).await.unwrap().len(), 500);
    }

    #[tokio::test]
    async fn a_chat_whose_last_message_is_very_long_is_still_read_for_decisions() {
        let db = db().await;
        let port = serve_model("[{\"kind\":\"todo\",\"text\":\"Send it\",\"ref\":1}]").await;
        model_at(&db, port).await;
        chat(&db, "c", "t", None, &[("user", &"é".repeat(EXTRACT_CHARS))]).await;
        let s = Setting { extract_provider_id: Some("p".into()), extract_model: Some("m".into()), ..Default::default() };
        assert_eq!(extract_chat(&db, &reqwest::Client::new(), &s, "c").await.unwrap(), 1);
    }

    #[tokio::test]
    async fn a_model_that_is_down_is_asked_again_later_and_vectors_do_not_read_a_chat_twice() {
        let db = db().await;
        let http = reqwest::Client::new();
        ensure_project(&db).await.unwrap();
        model_at(&db, 1).await;
        chat(&db, "c", "t", None, &[("user", "we paint it blue")]).await;
        sqlx::query("INSERT INTO kb_documents (id, project_id, path, title, hash, indexed_at, kind, source_id, source_at) VALUES ('d', ?1, 'chat:c', 't', 'h~', 0, 'chat', 'c', ?2)")
            .bind(BRAIN_ID).bind(now_ts() - 3_600_000).execute(&db).await.unwrap();
        let s = Setting { extract_provider_id: Some("p".into()), extract_model: Some("m".into()), ..Default::default() };
        assert_eq!(extract_due(&db, &http, &s).await.unwrap(), 0);
        assert_eq!(extract_due(&db, &http, &s).await.unwrap(), 0);
        let tries: i64 = sqlx::query_scalar("SELECT tries FROM brain_queue WHERE key = 'facts:chat:c'").fetch_one(&db).await.unwrap();
        assert_eq!(tries, 1, "once, then it waits");
        let port = serve_model("[]").await;
        sqlx::query("UPDATE providers SET base_url = ?1").bind(format!("http://127.0.0.1:{port}/v1")).execute(&db).await.unwrap();
        later(&db).await;
        assert_eq!(extract_due(&db, &http, &s).await.unwrap(), 1);
        // Its vectors arrive: the same words, so not read again.
        sqlx::query("UPDATE kb_documents SET hash = 'h'").execute(&db).await.unwrap();
        assert_eq!(extract_due(&db, &http, &s).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn every_new_email_is_read_for_decisions_not_just_the_first_few_of_a_fetch() {
        use crate::triggers::fakes;
        std::env::set_var("MULTIZONE_SECRETS", "db");
        let db = db().await;
        let http = reqwest::Client::new();
        model_at(&db, serve_model("[{\"kind\":\"todo\",\"text\":\"Reply\"}]").await).await;
        let f: fakes::Fake = Default::default();
        for i in 0..12 {
            fakes::add_mail(&f, "Sam <sam@example.com>", &format!("n{i}"), "b");
        }
        let port = fakes::serve_imap(f, 0).await;
        sqlx::query("INSERT INTO triggers (id, name, kind, prompt, config, created_at, updated_at) VALUES ('t', 'Mail', 'imap', 'p', ?1, 1, 1)")
            .bind(json!({ "host": "127.0.0.1", "port": port, "tls": false, "username": "me@example.com" }).to_string()).execute(&db).await.unwrap();
        crate::secret_store::set(&db, &crate::triggers::password_key("t"), "secret").await.unwrap();
        crate::brain_mail::set_source(&db, &crate::brain_mail::SourceInput { id: "imap:t".into(), enabled: true, facts: true, ..Default::default() }).await.unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
            .bind(json!({ "brain": { "extractProviderId": "p", "extractModel": "m", "extractOlder": true } }).to_string()).execute(&db).await.unwrap();
        for _ in 0..3 {
            pass(&db, &http).await.unwrap();
        }
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM brain_mail_facts").fetch_one(&db).await.unwrap(), 12);
    }

    #[tokio::test]
    async fn email_keeps_to_the_hourly_limit_and_one_refused_message_does_not_hold_up_the_rest() {
        let db = db().await;
        let http = reqwest::Client::new();
        let app = axum::Router::new().route("/v1/chat/completions", axum::routing::post(|body: String| async move {
            if body.contains("refuse me") {
                return Err(axum::http::StatusCode::BAD_REQUEST);
            }
            Ok(axum::Json(json!({ "choices": [{ "index": 0, "message": { "role": "assistant", "content": "[]" }, "finish_reason": "stop" }] })))
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        model_at(&db, listener.local_addr().unwrap().port()).await;
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        sqlx::query("INSERT INTO brain_mail_sources (id, enabled, facts) VALUES ('s', 1, 1)").execute(&db).await.unwrap();
        let day = 86_400_000;
        for (id, age, body) in [("bad", 0, "refuse me"), ("a", 1, "x"), ("b", 2, "x"), ("c", 3, "x"), ("old", 30, "x")] {
            sqlx::query("INSERT INTO brain_mail (id, source_id, ext_id, subject, sender, recipients, at, body) VALUES (?1, 's', ?1, 'x', 'y', '', ?2, ?3)").bind(id).bind(now_ts() - age * day).bind(body).execute(&db).await.unwrap();
        }
        let read = || async { sqlx::query_scalar::<_, String>("SELECT id FROM brain_mail WHERE facts_read > 0 ORDER BY id").fetch_all(&db).await.unwrap() };
        let mut s = Setting { extract_provider_id: Some("p".into()), extract_model: Some("m".into()), per_hour: 2, ..Default::default() };
        assert!(crate::brain_mail::extract_facts(&db, &http, &s, 5).await.is_err());
        for _ in 0..3 {
            crate::brain_mail::extract_facts(&db, &http, &s, 5).await.unwrap();
        }
        assert_eq!(read().await, ["a", "b"], "two an hour");
        s.per_hour = 20;
        crate::brain_mail::extract_facts(&db, &http, &s, 5).await.unwrap();
        assert_eq!(read().await, ["a", "b", "c"], "not the month-old one");
    }

    /// A chat model that answers every request with `answer`.
    async fn serve_model(answer: &'static str) -> u16 {
        let app = axum::Router::new().route(
            "/v1/chat/completions",
            axum::routing::post(move || async move { axum::Json(json!({ "choices": [{ "index": 0, "message": { "role": "assistant", "content": answer }, "finish_reason": "stop" }] })) }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        port
    }

    async fn model_at(db: &SqlitePool, port: u16) {
        sqlx::query("INSERT INTO providers (id, name, base_url, created_at) VALUES ('p', 'p', ?1, 0)").bind(format!("http://127.0.0.1:{port}/v1")).execute(db).await.unwrap();
    }

    #[tokio::test]
    async fn only_recent_chats_are_read_for_facts_unless_older_ones_are_asked_for() {
        let db = db().await;
        ensure_project(&db).await.unwrap();
        let day = 86_400_000;
        for (id, age) in [("new", 0), ("recent", 13), ("old", 15)] {
            chat(&db, id, "t", None, &[]).await;
            sqlx::query("INSERT INTO kb_documents (id, project_id, path, title, hash, indexed_at, kind, source_id, source_at) VALUES (?1, ?2, ?1, 't', 'h', 0, 'chat', ?1, ?3)")
                .bind(id).bind(BRAIN_ID).bind(now_ts() - age * day).execute(&db).await.unwrap();
        }
        let read = || async { sqlx::query_scalar::<_, String>("SELECT chat_id FROM brain_extracted ORDER BY chat_id").fetch_all(&db).await.unwrap() };
        let mut s = Setting { quiet_minutes: 0, per_hour: 10, ..Default::default() };
        extract_due(&db, &reqwest::Client::new(), &s).await.unwrap();
        assert_eq!(read().await, ["new", "recent"]);
        s.extract_older = true;
        extract_due(&db, &reqwest::Client::new(), &s).await.unwrap();
        assert_eq!(read().await, ["new", "old", "recent"]);
    }

    #[tokio::test]
    async fn a_chat_is_found_by_its_title_alone() {
        let db = db().await;
        chat(&db, "a", "Orchard irrigation", None, &[("user", "when should the pumps run")]).await;
        chat(&db, "b", "Orchard", None, &[("user", "apples")]).await;
        chat(&db, "l", "Orchard irrigation accounts", None, &[("user", "private")]).await;
        pass(&db, &reqwest::Client::new()).await.unwrap();
        sqlx::query("UPDATE chats SET lock_kind = 'chat' WHERE id = 'l'").execute(&db).await.unwrap();
        let hits = find(&db, "orchard irrigating").await;
        assert_eq!(hits.iter().map(|h| h.source_id.as_str()).collect::<Vec<_>>()[0], "a", "every word in the title comes first: {hits:?}");
        assert!(hits.iter().all(|h| h.source_id != "l"), "a locked chat's title finds nothing: {hits:?}");
    }

    /// Something else is writing when a changed chat is indexed: it waits its turn, and the new words are found.
    #[tokio::test]
    async fn a_chat_is_indexed_while_another_one_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let how = sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("t.db")).create_if_missing(true).journal_mode(sqlx::sqlite::SqliteJournalMode::Wal);
        let db = SqlitePool::connect_with(how).await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        ensure_project(&db).await.unwrap();
        chat(&db, "c", "Garden", None, &[("user", "tomatoes")]).await;
        assert!(index_one(&db, &None, "chat", "c").await.unwrap());
        sqlx::query("UPDATE chats SET title = 'Orchard' WHERE id = 'c'").execute(&db).await.unwrap();
        let busy = db.begin_with(crate::db::WRITE).await.unwrap();
        let indexing = {
            let db = db.clone();
            tokio::spawn(async move { index_one(&db, &None, "chat", "c").await })
        };
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        busy.commit().await.unwrap();
        assert!(indexing.await.unwrap().unwrap());
        let title: String = sqlx::query_scalar("SELECT title FROM kb_documents WHERE source_id = 'c'").fetch_one(&db).await.unwrap();
        assert_eq!(title, "Orchard");
        db.close().await;
    }

    #[tokio::test]
    async fn a_goals_own_instructions_stay_out_and_an_old_index_drops_them() {
        let db = db().await;
        chat(&db, "g", "Goal: Tidy the shed", None, &[("user", "x"), ("user", "x"), ("assistant", "Three shelves first.")]).await;
        let sent = |note: &str, text: &str| json!([{ "type": "hidden_text", "text": note }, { "type": "text", "text": text }]).to_string();
        let lead = format!("You lead the goal below. Call goal_plan once.{}Sort the zeolite jars.", crate::goals::GOAL_MARK);
        for (id, content) in [
            ("g-m0", sent("This message was sent by the goal \"Tidy\", not typed by the user.", &lead)),
            ("g-m1", sent("This message was sent by the scheduled run \"Weekly\" at noon", "Which jars are empty?")),
        ] {
            sqlx::query("UPDATE messages SET content = ?1 WHERE id = ?2").bind(content).bind(id).execute(&db).await.unwrap();
        }
        ensure_project(&db).await.unwrap();
        index_one(&db, &None, "chat", "g").await.unwrap();
        let text: String = sqlx::query_scalar("SELECT text FROM kb_chunks").fetch_one(&db).await.unwrap();
        assert_eq!(text, "You: Sort the zeolite jars.\nYou: Which jars are empty?\nAssistant: Three shelves first.");
        assert!(goal_prompts(&db).await.unwrap().is_empty());
        sqlx::query("UPDATE kb_chunks_fts SET text = ?1").bind(format!("You: {lead}")).execute(&db).await.unwrap();
        assert_eq!(goal_prompts(&db).await.unwrap(), ["g"], "an index from before");
        assert_eq!(own_words(&sent("This message was sent by the goal \"T\"", "Judge them"), "Judge them".into()), "");
    }

    #[tokio::test]
    async fn a_chat_that_grew_keeps_the_passages_it_had_and_their_vectors() {
        // An embedding server that says how many texts it was given.
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::<usize>::new()));
        let seen = asked.clone();
        let app = axum::Router::new().route("/v1/embeddings", axum::routing::post(move |axum::Json(b): axum::Json<Value>| async move {
            let n = b["input"].as_array().unwrap().len();
            seen.lock().unwrap().push(n);
            axum::Json(json!({ "data": (0..n).map(|i| json!({ "index": i, "embedding": [1.0, i as f32] })).collect::<Vec<_>>() }))
        }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let http = reqwest::Client::new();
        let emb: Embedder = Some((LlmClient::new(&http, &base, None), "m".into()));

        let (db, long) = (db().await, |w: &str| format!("{w} ").repeat(200));
        chat(&db, "a", "Notes", None, &[("user", &long("zeolite")), ("assistant", &long("copper")), ("user", &long("zeolite"))]).await;
        ensure_project(&db).await.unwrap();
        assert!(index_one(&db, &emb, "chat", "a").await.unwrap());
        let rows = || async { sqlx::query_as::<_, (String, i64, String, i64)>("SELECT id, ordinal, substr(text, 1, 12), length(embedding) FROM kb_chunks ORDER BY ordinal").fetch_all(&db).await.unwrap() };
        let first = rows().await;
        assert_eq!(asked.lock().unwrap().iter().sum::<usize>(), first.len());

        let more = |id: &'static str, text: String| { let db = db.clone(); async move {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, 'a', 'user', ?2, 9000)").bind(id).bind(json!([{ "type": "text", "text": text }]).to_string()).execute(&db).await.unwrap();
        } };
        more("new", long("argon")).await;
        asked.lock().unwrap().clear();
        assert!(index_one(&db, &emb, "chat", "a").await.unwrap());
        let then = rows().await;
        assert_eq!(then[..first.len()], first[..], "the same rows, in their places, with their vectors");
        assert_eq!(asked.lock().unwrap().iter().sum::<usize>(), then.len() - first.len(), "only the new words were embedded");
        assert_eq!(find(&db, "argon").await.len(), then.len() - first.len());

        // One taken out in the middle: the rest move up, and search no longer finds it.
        sqlx::query("DELETE FROM messages WHERE id = 'a-m1'").execute(&db).await.unwrap();
        asked.lock().unwrap().clear();
        assert!(index_one(&db, &emb, "chat", "a").await.unwrap());
        assert!(asked.lock().unwrap().is_empty() && find(&db, "copper").await.is_empty());
        assert!(rows().await.iter().enumerate().all(|(i, r)| r.1 == i as i64 && r.3 > 0));

        // The server away: what is new waits for its vector, what was there keeps its own.
        more("last", long("xenon")).await;
        let gone: Embedder = Some((LlmClient::new(&http, "http://127.0.0.1:9/v1", None), "m".into()));
        assert!(index_one(&db, &gone, "chat", "a").await.unwrap());
        assert!(rows().await.iter().all(|r| (r.3 == 0) == r.2.contains("xenon")));
        assert!(index_one(&db, &emb, "chat", "a").await.unwrap(), "embedded once it is back");
        assert!(rows().await.iter().all(|r| r.3 > 0));
    }

    async fn find(db: &SqlitePool, q: &str) -> Vec<Hit> {
        search(db, &reqwest::Client::new(), &Query { q: q.into(), ..Default::default() }).await.unwrap()
    }

    #[tokio::test]
    async fn the_change_log_feeds_the_index_and_the_opt_outs_and_locks_keep_chats_out() {
        let db = db().await;
        sqlx::query("INSERT INTO projects (id, name, created_at, updated_at) VALUES ('pr', 'Private', 0, 0)").execute(&db).await.unwrap();
        chat(&db, "a", "Sync design", None, &[("user", "Which conflict rule for sync?"), ("assistant", "We decided last-write-wins for the zeolite table.")]).await;
        chat(&db, "b", "Opted out", None, &[("user", "zeolite shopping list")]).await;
        chat(&db, "c", "Locked", None, &[("user", "zeolite password notes")]).await;
        chat(&db, "d", "In a private project", Some("pr"), &[("user", "zeolite budget")]).await;
        sqlx::query("UPDATE chats SET lock_kind = 'chat' WHERE id = 'c'").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO brain_optout (kind, id) VALUES ('chat', 'b'), ('project', 'pr')").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO boards (id, title, items, created_at, updated_at) VALUES ('bd', 'Plan', ?1, 0, 5)")
            .bind(json!([{ "id": "n1", "t": "note", "s": "zeolite supplier: Acme" }, { "id": "s1", "t": "stroke" }]).to_string())
            .execute(&db).await.unwrap();
        sqlx::query("INSERT INTO memories (id, scope, content, created_at, updated_at) VALUES ('me', 'global', 'Prefers metric units', 0, 7)").execute(&db).await.unwrap();

        let s = pass(&db, &reqwest::Client::new()).await.unwrap();
        assert_eq!(s.changed, 3, "chat a, the board and the memory: {s:?}");
        let docs: Vec<String> = sqlx::query_scalar("SELECT path FROM kb_documents WHERE project_id = '__brain__' ORDER BY path").fetch_all(&db).await.unwrap();
        assert_eq!(docs, ["board:bd", "chat:a", "memory:me"], "the locked, opted-out and private-project chats are never indexed");
        let hidden: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM kb_chunks WHERE text LIKE '%secret attachment%'").fetch_one(&db).await.unwrap();
        assert_eq!(hidden, 0, "hidden text stays out");

        let hits = find(&db, "zeolite conflict rule").await;
        assert_eq!(hits[0].kind, "chat");
        assert_eq!((hits[0].source_id.as_str(), hits[0].reference.as_deref()), ("a", Some("a-m0")), "the chat whose words match most comes first and opens at its first message");
        assert!(hits.iter().any(|h| h.kind == "board" && h.reference.as_deref() == Some("n1")));
        assert!(hits.iter().all(|h| !["b", "c", "d"].contains(&h.source_id.as_str())));

        // An edit is reflected after the next pass; a second pass with nothing new changes nothing.
        sqlx::query("UPDATE messages SET content = ?1 WHERE id = 'a-m1'").bind(json!([{ "type": "text", "text": "We decided first-write-wins instead." }]).to_string()).execute(&db).await.unwrap();
        assert_eq!(pass(&db, &reqwest::Client::new()).await.unwrap().changed, 1);
        assert!(find(&db, "first-write-wins").await.iter().any(|h| h.source_id == "a"));
        assert!(!find(&db, "last-write-wins").await.iter().any(|h| h.source_id == "a"));
        assert_eq!(pass(&db, &reqwest::Client::new()).await.unwrap().changed, 0);

        // Locking a chat takes it out on the next pass, and out of results at once.
        sqlx::query("UPDATE chats SET lock_kind = 'app' WHERE id = 'a'").execute(&db).await.unwrap();
        assert!(find(&db, "first-write-wins").await.is_empty(), "hidden before the pass runs");
        pass(&db, &reqwest::Client::new()).await.unwrap();
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM kb_documents WHERE path = 'chat:a'").fetch_one(&db).await.unwrap();
        assert_eq!(n, 0);

        // Opting a project back in indexes it now; opting a chat out drops it now.
        set_optout(&db, "project", "pr", false).await.unwrap();
        assert!(find(&db, "budget").await.iter().any(|h| h.source_id == "d"));
        set_optout(&db, "chat", "d", true).await.unwrap();
        assert!(find(&db, "budget").await.is_empty());

        // Deleting a source removes it through its tombstone.
        sqlx::query("DELETE FROM boards WHERE id = 'bd'").execute(&db).await.unwrap();
        pass(&db, &reqwest::Client::new()).await.unwrap();
        assert!(!find(&db, "supplier").await.iter().any(|h| h.kind == "board"));
    }

    #[tokio::test]
    async fn what_goes_from_a_chat_in_the_index_leaves_both_word_indexes() {
        use crate::db::words;
        let db = db().await;
        chat(&db, "a", "t", None, &[("user", "keep qzvxone here"), ("assistant", "and qzvxlima there")]).await;
        chat(&db, "b", "t", None, &[("user", "qzvxdelta")]).await;
        chat(&db, "c", "t", None, &[("user", "qzvxfour")]).await;
        let http = reqwest::Client::new();
        pass(&db, &http).await.unwrap();
        words::install(&db).await.unwrap();
        words::clear(&db, now_ts(), None).await.unwrap();
        // The indexes' own rows that hold the word, from its fifth letter (as in `db::words`).
        let held = |word: &'static str| {
            sqlx::query_as::<_, (i64, i64)>("SELECT (SELECT COUNT(*) FROM messages_fts_data WHERE instr(block, CAST(?1 AS BLOB))), (SELECT COUNT(*) FROM kb_chunks_fts_data WHERE instr(block, CAST(?1 AS BLOB)))")
                .bind(&word[4..]).fetch_one(&db)
        };
        for (word, gone) in [
            ("qzvxone", r#"UPDATE messages SET content = '[{"type":"text","text":"another"}]' WHERE id = 'a-m0'"#),
            ("qzvxlima", "DELETE FROM messages WHERE id = 'a-m1'"),
            ("qzvxdelta", "DELETE FROM chats WHERE id = 'b'"),
        ] {
            sqlx::query(gone).execute(&db).await.unwrap();
            let was = held(word).await.unwrap();
            assert!(was.0 > 0 && was.1 > 0, "{word}: {was:?}");
            // The messages' index may well be done before the pass comes by.
            words::clear(&db, now_ts() + words::SOON, None).await.unwrap();
            pass(&db, &http).await.unwrap();
            words::clear(&db, now_ts() + words::SOON, None).await.unwrap();
            assert_eq!(held(word).await.unwrap(), (0, 0), "{word}");
        }
        set_optout(&db, "chat", "c", true).await.unwrap();
        words::clear(&db, now_ts() + words::SOON, None).await.unwrap();
        let is = held("qzvxfour").await.unwrap();
        assert!(is.0 > 0 && is.1 == 0, "left out of Everything, still a message: {is:?}");
    }

    #[tokio::test]
    async fn filters_narrow_by_kind_date_and_project_and_no_words_is_a_timeline() {
        let db = db().await;
        chat(&db, "a", "Old", None, &[("user", "printer jam fix")]).await;
        sqlx::query("UPDATE messages SET created_at = 10 WHERE chat_id = 'a'").execute(&db).await.unwrap();
        chat(&db, "b", "New", None, &[("user", "printer toner order")]).await;
        sqlx::query("UPDATE messages SET created_at = 5000 WHERE chat_id = 'b'").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO memories (id, scope, content, created_at, updated_at) VALUES ('me', 'global', 'printer is a Brother', 0, 3000)").execute(&db).await.unwrap();
        pass(&db, &reqwest::Client::new()).await.unwrap();
        let q = |f: fn(&mut Query)| {
            let db = db.clone();
            let mut q = Query { q: "printer".into(), ..Default::default() };
            f(&mut q);
            async move { search(&db, &reqwest::Client::new(), &q).await.unwrap().into_iter().map(|h| h.source_id).collect::<Vec<_>>() }
        };
        assert_eq!(q(|q| q.kinds = vec!["memory".into()]).await, ["me"]);
        assert_eq!(q(|q| q.from = Some(1000)).await.len(), 2);
        assert_eq!(q(|q| { q.from = Some(1000); q.to = Some(4000) }).await, ["me"]);
        assert_eq!(q(|q| q.sort = Some("date".into())).await, ["b", "me", "a"], "newest first");
        assert_eq!(q(|q| { q.q = String::new(); }).await, ["b", "me", "a"], "no words: the timeline");
        assert!(q(|q| q.project_id = Some("nope".into())).await.is_empty());
    }

    #[tokio::test]
    async fn facts_come_out_of_quiet_chats_through_the_model_and_link_back() {
        let db = db().await;
        // A model that answers with one decision and one to-do.
        let app = axum::Router::new().route(
            "/chat/completions",
            axum::routing::post(|| async {
                axum::Json(json!({ "choices": [{ "index": 0, "message": { "role": "assistant", "content": "[{\"kind\":\"decision\",\"text\":\"Use last-write-wins\",\"ref\":2},{\"kind\":\"todo\",\"text\":\"Write the conflict test\",\"ref\":1}]" }, "finish_reason": "stop" }] }))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        sqlx::query("INSERT INTO providers (id, name, base_url, default_model, created_at) VALUES ('m', 'm', ?1, 'cheap', 0)").bind(&base).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', ?1)")
            .bind(json!({ "brain": { "extractProviderId": "m", "quietMinutes": 0, "extractOlder": true } }).to_string())
            .execute(&db).await.unwrap();
        chat(&db, "a", "Sync", None, &[("user", "Remember to test conflicts"), ("assistant", "Agreed: last-write-wins.")]).await;
        let s = pass(&db, &reqwest::Client::new()).await.unwrap();
        assert_eq!(s.extracted, 1, "{s:?}");
        let f = facts(&db, Some("decision"), Some("what did I decide about sync?")).await.unwrap();
        assert_eq!(f.len(), 1, "found by the chat's title, though the decision never says sync");
        assert!(facts(&db, None, Some("pottery")).await.unwrap().is_empty());
        assert_eq!((f[0].kind.as_str(), f[0].message_id.as_deref()), ("decision", Some("a-m1")));
        let todos = facts(&db, Some("todo"), None).await.unwrap();
        assert_eq!((todos[0].text.as_str(), todos[0].message_id.as_deref()), ("Write the conflict test", Some("a-m0")));
        assert_eq!(pass(&db, &reqwest::Client::new()).await.unwrap().extracted, 0, "unchanged chats are not read again");
        let a = ask(&db, &reqwest::Client::new(), "what did I decide about sync?", &[]).await.unwrap();
        assert_eq!(a["sources"][0]["text"], "Use last-write-wins", "decisions first");
        assert_eq!(a["sources"][0]["ref"], "a-m1");
        set_optout(&db, "chat", "a", true).await.unwrap();
        assert!(facts(&db, None, None).await.unwrap().is_empty(), "leaving a chat out takes its facts with it");
    }

    #[tokio::test]
    async fn reading_a_long_chat_again_keeps_what_its_early_messages_decided() {
        let db = db().await;
        let answer = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let says = answer.clone();
        let app = axum::Router::new().route("/v1/chat/completions", axum::routing::post(move || async move {
            axum::Json(json!({ "choices": [{ "index": 0, "message": { "role": "assistant", "content": *says.lock().unwrap() } }] }))
        }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        model_at(&db, l.local_addr().unwrap().port()).await;
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let (http, s) = (reqwest::Client::new(), Setting { extract_provider_id: Some("p".into()), extract_model: Some("m".into()), ..Default::default() });
        let texts = || async { sqlx::query_scalar::<_, String>("SELECT text FROM brain_facts ORDER BY at").fetch_all(&db).await.unwrap() };
        let people = || async { sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM brain_mentions").fetch_one(&db).await.unwrap() };

        chat(&db, "c", "Shed", None, &[("user", "Sam Reed says paint it blue")]).await;
        // One entry without its text does not lose the other.
        *answer.lock().unwrap() = json!({ "facts": [{ "kind": "todo" }, { "kind": "decision", "text": "Paint it blue", "ref": 1 }], "people": [{ "name": "Sam Reed", "ref": 1 }], "topics": [] }).to_string();
        extract_chat(&db, &http, &s, "c").await.unwrap();
        assert_eq!((texts().await, people().await), (vec!["Paint it blue".to_string()], 1));
        // The chat grows past what one reading holds.
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('late', 'c', 'user', ?1, 9000)")
            .bind(json!([{ "type": "text", "text": "z".repeat(EXTRACT_CHARS) }]).to_string()).execute(&db).await.unwrap();
        *answer.lock().unwrap() = json!({ "facts": [{ "kind": "decision", "text": "Two shelves", "ref": 1 }], "people": [], "topics": [] }).to_string();
        for _ in 0..2 {
            extract_chat(&db, &http, &s, "c").await.unwrap();
            assert_eq!((texts().await, people().await), (vec!["Paint it blue".to_string(), "Two shelves".into()], 1), "the early one stands, the read one is replaced");
        }
        for cut in ["", "{\"facts\": [{\"kind\": \"decision\", \"te"] {
            *answer.lock().unwrap() = cut.into();
            extract_chat(&db, &http, &s, "c").await.unwrap();
            assert_eq!(texts().await.len(), 2, "an answer that can't be read wipes nothing");
        }
        *answer.lock().unwrap() = "[]".into();
        extract_chat(&db, &http, &s, "c").await.unwrap();
        assert_eq!(texts().await, ["Paint it blue"], "none left in what was read");
    }

    #[test]
    fn a_deleted_decision_is_known_again_in_other_words() {
        let before = [("Paint the shed blue".to_string(), Some("m1".to_string()), true), ("Order cedar boards from the mill".into(), Some("m1".into()), false)];
        assert!(was_deleted("Paint the shed blue.", "m9", &before), "the same words, wherever they are put");
        assert!(was_deleted("The shed will be painted blue", "m1", &before));
        assert!(!was_deleted("Order the cedar boards from the mill in May", "m1", &before), "its neighbour stands");
        assert!(!was_deleted("The house will be painted white", "m2", &before));
    }

    #[tokio::test]
    async fn a_deleted_decision_stays_deleted_when_its_chat_is_read_again() {
        let db = db().await;
        let app = axum::Router::new().route("/v1/chat/completions", axum::routing::post(|| async {
            let said = json!({ "facts": [{ "kind": "decision", "text": "Paint it blue", "ref": 1 }, { "kind": "todo", "text": "Buy two brushes", "ref": 1 }] }).to_string();
            axum::Json(json!({ "choices": [{ "index": 0, "message": { "role": "assistant", "content": said } }] }))
        }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        model_at(&db, l.local_addr().unwrap().port()).await;
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let (http, s) = (reqwest::Client::new(), Setting { extract_provider_id: Some("p".into()), extract_model: Some("m".into()), ..Default::default() });
        let texts = || async { facts(&db, None, None).await.unwrap().into_iter().map(|f| f.text).collect::<Vec<_>>() };
        chat(&db, "c", "Shed", None, &[("user", "paint it blue, and buy two brushes")]).await;
        ensure_project(&db).await.unwrap();
        extract_chat(&db, &http, &s, "c").await.unwrap();
        let wrong = facts(&db, Some("decision"), None).await.unwrap().remove(0);
        delete_fact(&db, &wrong.id).await.unwrap();
        assert!(delete_fact(&db, &wrong.id).await.is_err(), "it is gone");
        for _ in 0..2 {
            extract_chat(&db, &http, &s, "c").await.unwrap();
            assert_eq!(texts().await, ["Buy two brushes"]);
        }
        // Left out and let back in, too.
        set_optout(&db, "chat", "c", true).await.unwrap();
        set_optout(&db, "chat", "c", false).await.unwrap();
        extract_chat(&db, &http, &s, "c").await.unwrap();
        assert_eq!(texts().await, ["Buy two brushes"]);
    }

    #[tokio::test]
    async fn a_meeting_notebooks_decisions_and_todos_are_listed_too() {
        let db = db().await;
        sqlx::query("INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p', 'P', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO boards (id, project_id, title, created_at, updated_at) VALUES ('b', 'p', 'B', 0, 0)").execute(&db).await.unwrap();
        let sum = json!({ "decisions": [{ "text": "Speaker 1 picks the pump", "at": 1 }, "Meet weekly"], "todos": [{ "text": "Order the seals", "who": "Speaker 1", "at": 2 }] }).to_string();
        sqlx::query("INSERT INTO notebooks (id, board_id, title, speakers, summary, created_at, updated_at) VALUES ('n', 'b', 'Pump call', '{\"0\":\"Ana\"}', ?1, 5, 5)").bind(&sum).execute(&db).await.unwrap();
        let texts = |kind: &'static str| { let db = db.clone(); async move { facts(&db, Some(kind), None).await.unwrap().into_iter().map(|f| f.text).collect::<Vec<_>>() } };
        assert_eq!(texts("decision").await, ["Ana picks the pump", "Meet weekly"]);
        assert_eq!(texts("todo").await, ["Order the seals (Ana)"]);
        let f = facts(&db, None, Some("weekly")).await.unwrap().remove(0);
        assert_eq!((f.from(), f.source_id(), f.message_id.as_deref(), f.chat_title.as_str()), ("board", "b", Some("nb:n:"), "Pump call"));
        delete_fact(&db, &f.id).await.unwrap();
        assert_eq!(texts("decision").await, ["Ana picks the pump"], "a deleted one stays deleted, however often it is read");
        set_optout(&db, "project", "p", true).await.unwrap();
        assert!(texts("todo").await.is_empty(), "nothing from a project that is left out");
    }

    #[tokio::test]
    async fn a_title_is_found_whatever_the_case_of_its_accented_letters() {
        let db = db().await;
        chat(&db, "c", "ÉCOLE d'été", None, &[("user", "nothing about it")]).await;
        ensure_project(&db).await.unwrap();
        index_one(&db, &None, "chat", "c").await.unwrap();
        let hits = search(&db, &reqwest::Client::new(), &Query { q: "école".into(), ..Default::default() }).await.unwrap();
        assert_eq!(hits.len(), 1);
    }

    #[test]
    fn an_answer_with_people_and_topics_reads_and_the_old_list_still_does() {
        let f = parse_answer("Here: {\"facts\":[{\"kind\":\"decision\",\"text\":\"Build it\",\"ref\":1}],\"people\":[{\"name\":\"Sam\",\"ref\":2},\"Ana\"],\"topics\":[{\"name\":\"shed\"},{\"name\":\"\"}]}", 2);
        assert_eq!(f.facts.len(), 1);
        assert_eq!(f.people, vec![("Sam".to_string(), Some(1)), ("Ana".to_string(), None)]);
        assert_eq!(f.topics, vec![("shed".to_string(), None)]);
        let old = parse_answer("[{\"kind\":\"todo\",\"text\":\"x\",\"ref\":1}]", 1);
        assert_eq!((old.facts.len(), old.people.len()), (1, 0));
        assert_eq!(parse_answer("nothing", 1), Found::default());
    }

    #[tokio::test]
    async fn a_recordings_words_are_found_with_only_its_card_on_the_board() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO boards (id, title, created_at, updated_at) VALUES ('bd', 'Site', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO notebooks (id, board_id, title, segments, summary, created_at, updated_at) VALUES ('nbk', 'bd', 'Visit', '[{\"start\":65000,\"end\":70000,\"speaker\":0,\"text\":\"The seals are worn.\"}]', '{\"summary\":\"Worn seals.\",\"decisions\":[],\"todos\":[]}', 0, 0)").execute(&db).await.unwrap();
        let find = |d: Doc, w: &str| d.pieces.into_iter().filter(|p| p.text.contains(w)).map(|p| p.reference).collect::<Vec<_>>();
        assert_eq!(find(load_board(&db, "bd").await.unwrap().unwrap(), "seals are worn"), ["nb:nbk:65000"]);
        assert_eq!(find(load_board(&db, "bd").await.unwrap().unwrap(), "Worn seals"), ["nb:nbk:"]);
        // Laid out on pages too: once, at the item.
        sqlx::query("UPDATE boards SET items = '[{\"t\":\"text\",\"id\":\"nbk-1\",\"nb\":\"nbk\",\"s\":\"1:05 Speaker 1: The seals are worn.\"}]'").execute(&db).await.unwrap();
        assert_eq!(find(load_board(&db, "bd").await.unwrap().unwrap(), "seals are worn"), ["nbk-1"]);
    }

    #[tokio::test]
    async fn sam_is_found_in_a_chat_a_guest_message_and_a_notebook_and_asks_can_be_narrowed_to_him() {
        let db = db().await;
        let app = axum::Router::new().route(
            "/chat/completions",
            axum::routing::post(|| async {
                axum::Json(json!({ "choices": [{ "index": 0, "message": { "role": "assistant", "content": "{\"facts\":[{\"kind\":\"decision\",\"text\":\"Build the shed in May\",\"ref\":2}],\"people\":[{\"name\":\"Sam\",\"ref\":1}],\"topics\":[{\"name\":\"shed\",\"ref\":1}]}" }, "finish_reason": "stop" }] }))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        sqlx::query("INSERT INTO providers (id, name, base_url, default_model, created_at) VALUES ('m', 'm', ?1, 'cheap', 0)").bind(&base).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', ?1)").bind(json!({ "brain": { "extractProviderId": "m", "quietMinutes": 0, "extractOlder": true } }).to_string()).execute(&db).await.unwrap();
        chat(&db, "a", "Garden", None, &[("user", "Ask Sam about the shed"), ("assistant", "Decided: build the shed in May.")]).await;
        chat(&db, "b", "Left out", None, &[("user", "Ask Sam about the shed too"), ("assistant", "Decided: paint it.")]).await;
        chat(&db, "g", "Shared", None, &[("user", "I like the shed")]).await;
        sqlx::query("UPDATE messages SET author = 'Sam Taylor' WHERE chat_id = 'g'").execute(&db).await.unwrap();
        set_optout(&db, "chat", "b", true).await.unwrap();
        // A notebook with Sam as a named speaker.
        sqlx::query("INSERT INTO boards (id, title, created_at, updated_at) VALUES ('bd', 'Meeting', 0, 5)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO notebooks (id, board_id, title, segments, speakers, created_at, updated_at) VALUES ('nb', 'bd', 'Site visit', ?1, ?2, 100, 200)")
            .bind(json!([{ "start": 0, "end": 5, "speaker": 0, "text": "The shed needs a concrete base" }, { "start": 5, "end": 9, "speaker": 1, "text": "Agreed" }]).to_string())
            .bind(json!({ "0": "Sam" }).to_string())
            .execute(&db).await.unwrap();
        let http = reqwest::Client::new();
        let s = pass(&db, &http).await.unwrap();
        assert!(s.errors.is_empty(), "{s:?}");
        let people = crate::brain_people::list(&db, Some("person"), None, false, false).await.unwrap();
        assert_eq!(people.len(), 1, "one Sam from the chat, the guest and the notebook: {people:?}");
        assert_eq!((people[0]["name"].as_str(), people[0]["sources"].as_i64()), (Some("Sam Taylor"), Some(3)), "the left-out chat added nothing");
        let page = crate::brain_people::page(&db, &http, people[0]["id"].as_str().unwrap()).await.unwrap();
        assert_eq!(page["notebookLines"][0]["text"], "The shed needs a concrete base");
        assert_eq!(page["notebookLines"].as_array().unwrap().len(), 1, "only Sam's lines");
        let topics = crate::brain_people::list(&db, Some("topic"), None, false, true).await.unwrap();
        let tp = crate::brain_people::page(&db, &http, topics[0]["id"].as_str().unwrap()).await.unwrap();
        assert_eq!(topics[0]["name"], "shed");
        assert_eq!(tp["facts"][0]["text"], "Build the shed in May", "the topic page lists its decision");
        assert_eq!(tp["notebookLines"].as_array().unwrap().len(), 1);
        // Asking narrowed to Sam and the shed answers with sources that are in both; an unknown name is refused.
        let a = ask(&db, &http, "what did Sam and I decide about the shed?", &["Sam".into(), "shed".into()]).await.unwrap();
        let src: Vec<String> = a["sources"].as_array().unwrap().iter().map(|s| s["sourceId"].as_str().unwrap().to_string()).collect();
        assert!(src.contains(&"a".to_string()) && !src.contains(&"b".to_string()), "{src:?}");
        assert_eq!(a["sources"][0]["text"], "Build the shed in May");
        assert!(ask(&db, &http, "x", &["Nobody".into()]).await.is_err());
        let hits = search(&db, &http, &Query { q: "shed".into(), entities: vec!["Sam".into()], ..Default::default() }).await.unwrap();
        assert!(hits.iter().all(|h| ["a", "g", "bd"].contains(&h.source_id.as_str())), "with the recording Sam speaks in: {hits:?}");
    }

    #[tokio::test]
    async fn vectors_come_only_from_a_local_model_and_a_cloud_one_falls_back_to_keywords() {
        let db = db().await;
        let app = axum::Router::new().route(
            "/embeddings",
            axum::routing::post(|axum::Json(body): axum::Json<Value>| async move {
                let n = body["input"].as_array().map_or(1, |a| a.len());
                axum::Json(json!({ "data": (0..n).map(|i| json!({ "index": i, "embedding": [1.0, 0.5, 0.25] })).collect::<Vec<_>>() }))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        sqlx::query("INSERT INTO providers (id, name, base_url, created_at) VALUES ('e', 'e', ?1, 0)").bind(&base).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', ?1)")
            .bind(json!({ "brain": { "embedProviderId": "e", "embedModel": "nomic", "extract": false } }).to_string())
            .execute(&db).await.unwrap();
        chat(&db, "a", "Garden", None, &[("user", "tomatoes need staking")]).await;
        let http = reqwest::Client::new();
        pass(&db, &http).await.unwrap();
        let w: i64 = sqlx::query_scalar("SELECT length(embedding) FROM kb_chunks WHERE project_id = '__brain__'").fetch_one(&db).await.unwrap();
        assert_eq!(w, 12, "three f32s from the local model");
        let hits = search(&db, &http, &Query { q: "vegetables".into(), ..Default::default() }).await.unwrap();
        assert_eq!(hits[0].source_id, "a", "found by meaning, with no shared word");

        // What the settings offer follows the same rule.
        sqlx::query("INSERT INTO providers (id, name, base_url, created_at) VALUES ('cloud', 'c', 'https://api.example.com/v1', 0)").execute(&db).await.unwrap();
        assert_eq!(status(&db).await.unwrap()["localProviders"], json!(["e"]));

        sqlx::query("UPDATE providers SET base_url = 'https://api.example.com/v1' WHERE id = 'e'").execute(&db).await.unwrap();
        let now = status(&db).await.unwrap();
        assert_eq!((&now["localProviders"], now["embeddingNote"].is_string()), (&json!([]), true));
        let s = pass(&db, &http).await.unwrap();
        assert!(s.errors.iter().any(|e| e.contains("only embeds with a local model")), "{s:?}");
        let w: i64 = sqlx::query_scalar("SELECT length(embedding) FROM kb_chunks WHERE project_id = '__brain__'").fetch_one(&db).await.unwrap();
        assert_eq!(w, 0, "re-indexed by keyword only, nothing sent to the cloud model");
        assert!(search(&db, &http, &Query { q: "vegetables".into(), ..Default::default() }).await.unwrap().is_empty());
        assert_eq!(search(&db, &http, &Query { q: "tomatoes".into(), ..Default::default() }).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn project_files_are_searched_where_they_are_indexed_and_follow_the_project_opt_out() {
        let db = db().await;
        sqlx::query("INSERT INTO projects (id, name, directory, created_at, updated_at) VALUES ('p', 'Lab', '/lab', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO kb_documents (id, project_id, path, title, hash, indexed_at) VALUES ('d', 'p', 'notes/zeolite.md', 'zeolite.md', 'h', 9)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO kb_chunks (id, project_id, document_id, ordinal, text, embedding, created_at) VALUES ('c', 'p', 'd', 0, 'zeolite calcined at 550 C', x'', 0)").execute(&db).await.unwrap();
        let hits = find(&db, "zeolite").await;
        assert_eq!(hits.len(), 1);
        let h = &hits[0];
        assert_eq!((h.kind.as_str(), h.project_id.as_deref(), h.path.as_deref(), h.at), ("file", Some("p"), Some("/lab/notes/zeolite.md"), 9));
        // The folder of the whole app holds the project's, so the same file is read there too: still one result.
        sqlx::query("INSERT OR REPLACE INTO projects (id, name, directory, created_at, updated_at) VALUES (?1, 'All', '', 0, 0)").bind(knowledge::GLOBAL_KB_ID).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO kb_documents (id, project_id, path, title, hash, indexed_at) VALUES ('g', ?1, 'lab/notes/zeolite.md', 'zeolite.md', 'h', 9)").bind(knowledge::GLOBAL_KB_ID).execute(&db).await.unwrap();
        for (id, text) in [("g1", "zeolite calcined at 550 C"), ("g2", "zeolite washed twice")] {
            sqlx::query("INSERT INTO kb_chunks (id, project_id, document_id, ordinal, text, embedding, created_at) VALUES (?1, ?2, 'g', 0, ?3, x'', 0)").bind(id).bind(knowledge::GLOBAL_KB_ID).bind(text).execute(&db).await.unwrap();
        }
        let hits = find(&db, "zeolite").await;
        assert_eq!(hits.len(), 2, "each passage once");
        assert_eq!(hits[0].source_id, hits[1].source_id, "as one file");
        set_optout(&db, "project", "p", true).await.unwrap();
        assert!(find(&db, "zeolite").await.is_empty(), "left out where the folder of the whole app reads it too");
        sqlx::query("UPDATE kb_documents SET status = 'removed' WHERE id = 'g'").execute(&db).await.unwrap();
        assert_eq!(status(&db).await.unwrap()["sources"]["file"]["documents"], 1, "one taken out of the index isn't counted");
    }
}
