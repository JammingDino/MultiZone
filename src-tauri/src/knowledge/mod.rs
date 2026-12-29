//! RAG / local document knowledge (0.4.3).
//!
//! Knowledge is project-scoped and sourced from the project's `directory`. One
//! index per project: indexing walks that folder, reads text-bearing files,
//! splits them into overlapping chunks, embeds each chunk via the project's
//! chosen provider+model, and stores the vectors as raw f32 BLOBs in `kb_chunks`.
//! Retrieval (`search`) embeds the query the same way and ranks chunks by
//! brute-force cosine similarity — no native vector extension, which is ample at
//! desktop scale (tens of thousands of chunks score in a few milliseconds).
//!
//! The embedding model is bound to the index: every chunk and every query must
//! share one vector space, so changing the project's `kb_embedding_model`
//! requires a re-index (the UI surfaces this).

pub mod watcher;

use crate::commands::{new_id, now_ts};
use crate::db::models::{Project, Provider};
use crate::error::{AppError, AppResult};
use crate::llm::client::LlmClient;
use serde::Serialize;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Files larger than this are skipped — they're almost always data dumps or
/// generated artifacts, not prose worth retrieving.
const MAX_FILE_BYTES: u64 = 2_000_000;
/// A PDF's bytes are mostly fonts and images, so `MAX_FILE_BYTES` applies to
/// its text; this only keeps a huge file from being parsed at all.
const MAX_PDF_BYTES: u64 = 50_000_000;
/// Target chunk size in characters, with overlap so a passage split across a
/// boundary still surfaces from either side.
pub(crate) const CHUNK_CHARS: usize = 1200;
const CHUNK_OVERLAP: usize = 200;
/// Inputs per `/embeddings` request. Keeps payloads reasonable while amortizing
/// round-trips over many chunks.
const EMBED_BATCH: usize = 64;

/// Directory names never descended into during the walk.
const SKIP_DIRS: &[&str] = &[
    ".git", ".svn", ".hg", "node_modules", "target", "dist", "build", "out",
    ".next", ".cache", ".venv", "venv", "__pycache__", ".idea", ".vscode",
];

/// Extensions treated as indexable text. `.pdf` is handled separately via
/// `pdf-extract`; everything else here is read as UTF-8.
const TEXT_EXTS: &[&str] = &[
    "md", "markdown", "txt", "text", "rst", "org",
    "rs", "ts", "tsx", "js", "jsx", "mjs", "cjs", "py", "go", "java", "kt",
    "c", "h", "cpp", "hpp", "cc", "cs", "swift", "rb", "php", "scala", "sh",
    "bash", "zsh", "ps1", "lua", "sql", "r", "jl", "dart", "vue", "svelte",
    "json", "jsonc", "yaml", "yml", "toml", "ini", "cfg", "conf", "env",
    "xml", "html", "htm", "css", "scss", "less", "csv", "tsv", "tex",
];

/// Outcome of an index run, surfaced to the UI.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexSummary {
    /// Files (re)embedded this run.
    pub indexed: usize,
    /// Files skipped because their content hash was unchanged since last index.
    pub unchanged: usize,
    /// Files removed from the index because they no longer exist on disk.
    pub removed: usize,
    /// Files that failed to read/embed; their messages are collected here.
    pub failed: usize,
    pub total_chunks: usize,
    pub dimensions: Option<usize>,
    pub errors: Vec<String>,
}

/// A retrieved chunk, ordered most-relevant first.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    /// Path relative to the project's indexed directory — what the model is
    /// shown, and what is stored in `kb_documents`.
    pub path: String,
    /// The same file as an absolute path (0.9.10). A relative path is the right
    /// thing to show a model but useless to the OS, and a citation has to be
    /// openable in the file manager. `None` if the project's directory has been
    /// unset or moved since indexing.
    pub abs_path: Option<String>,
    pub title: String,
    pub ordinal: i64,
    pub text: String,
    pub score: f32,
}

// ── vector <-> blob ───────────────────────────────────────────────────────────

pub(crate) fn vec_to_blob(v: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len() * 4);
    for f in v {
        out.extend_from_slice(&f.to_le_bytes());
    }
    out
}

pub(crate) fn blob_to_vec(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

/// Cosine similarity. Returns 0 if either vector is zero-length or all-zero.
pub(crate) fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for i in 0..a.len() {
        dot += a[i] * b[i];
        na += a[i] * a[i];
        nb += b[i] * b[i];
    }
    if na == 0.0 || nb == 0.0 {
        return 0.0;
    }
    dot / (na.sqrt() * nb.sqrt())
}

// ── text handling ─────────────────────────────────────────────────────────────

/// Deterministic content hash for change detection across runs. SipHash with
/// fixed keys (std's `DefaultHasher`) is stable within and across app launches —
/// enough to tell "did this file change", which is all we need here.
pub(crate) fn content_hash(s: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    format!("{:016x}", h.finish())
}

fn ext_lower(path: &Path) -> Option<String> {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
}

/// Refuse a knowledge source the indexer can't read, naming it and the types it
/// reads, rather than saving a file that is never listed or searched.
pub fn check_readable(name: &str) -> Result<(), String> {
    if is_indexable(Path::new(name)) {
        return Ok(());
    }
    Err(format!("{name} can't be read as knowledge. Readable types: pdf, {}", TEXT_EXTS.join(", ")))
}

fn is_indexable(path: &Path) -> bool {
    match ext_lower(path) {
        Some(e) => e == "pdf" || TEXT_EXTS.contains(&e.as_str()),
        None => false,
    }
}

/// Read a file's text. PDFs go through `pdf-extract`; everything else is read by
/// its byte-order mark (UTF-8, or UTF-16 as Windows Notepad saves "Unicode"),
/// else as UTF-8, or as Windows-1252 when it isn't (an older text file, a
/// Windows export), so its accented words and curly quotes are still found.
/// A NUL byte in a file without a UTF-16 mark means binary, whatever the name
/// says: None, and the file is skipped.
fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(u64::MAX)
}

/// What is indexed, an agent can search.
pub(crate) fn off_limits(path: &Path) -> bool {
    crate::own_data::refuse(path).is_some() || crate::key_guard::shut(path) || crate::tools::outputs::within(path)
}

/// Another program has the file open for itself (Windows refuses the read): it is there, only not to be read now.
fn in_use(path: &Path) -> bool {
    cfg!(windows) && std::fs::File::open(path).is_err_and(|e| matches!(e.raw_os_error(), Some(32 | 33)))
}

/// A text file's words, whatever wrote it: UTF-8, UTF-16 with its mark, else the Windows character set. None for what isn't text.
pub(crate) fn decode_text(bytes: Vec<u8>) -> Option<String> {
    if let Some((enc, bom)) = encoding_rs::Encoding::for_bom(&bytes) {
        return Some(enc.decode_without_bom_handling(&bytes[bom..]).0.into_owned());
    }
    if bytes.contains(&0) {
        return None;
    }
    Some(String::from_utf8(bytes).unwrap_or_else(|e| encoding_rs::WINDOWS_1252.decode_without_bom_handling(e.as_bytes()).0.into_owned()))
}

pub(crate) fn read_document_text(path: &Path) -> Option<String> {
    let ext = ext_lower(path)?;
    if off_limits(path) {
        return None;
    }
    if ext == "pdf" {
        return crate::tools::web_util::pdf_text(&std::fs::read(path).ok()?).ok().filter(|s| !s.trim().is_empty());
    }
    let text = decode_text(std::fs::read(path).ok()?)?;
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

/// Split text into overlapping chunks of roughly `CHUNK_CHARS`, preferring to
/// break on a paragraph or line boundary near the target so chunks stay
/// semantically whole. Operates on char boundaries (UTF-8 safe).
pub(crate) fn chunk_text(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= CHUNK_CHARS {
        let t = text.trim();
        return if t.is_empty() { Vec::new() } else { vec![t.to_string()] };
    }

    let mut chunks = Vec::new();
    let mut start = 0usize;
    while start < chars.len() {
        let hard_end = (start + CHUNK_CHARS).min(chars.len());
        // Prefer a break (paragraph, then newline, then space) in the last
        // quarter of the window so we don't slice mid-sentence.
        let mut end = hard_end;
        if hard_end < chars.len() {
            let window_start = start + (CHUNK_CHARS * 3 / 4);
            if let Some(b) = find_break(&chars, window_start, hard_end) {
                end = b;
            }
        }
        let piece: String = chars[start..end].iter().collect();
        let piece = piece.trim();
        if !piece.is_empty() {
            chunks.push(piece.to_string());
        }
        if end >= chars.len() {
            break;
        }
        // Step forward with overlap, but always make progress.
        start = end.saturating_sub(CHUNK_OVERLAP).max(start + 1);
    }
    chunks
}

/// Find the best place to break within `[from, to)`: last double-newline, else
/// last newline, else last space. Returns the index just after the break.
fn find_break(chars: &[char], from: usize, to: usize) -> Option<usize> {
    let mut last_newline = None;
    let mut last_space = None;
    let mut i = from;
    while i + 1 < to {
        if chars[i] == '\n' && chars[i + 1] == '\n' {
            return Some(i + 2);
        }
        if chars[i] == '\n' {
            last_newline = Some(i + 1);
        }
        if chars[i] == ' ' {
            last_space = Some(i + 1);
        }
        i += 1;
    }
    last_newline.or(last_space)
}

/// Recursively collect indexable files under `root`, skipping noise directories,
/// hidden entries, oversized files, and whatever `.gitignore` / `.ignore` files
/// leave out (the `ignore` crate, ripgrep's walker) — in a git repo or not.
/// Only ignore files inside `root` count: a `.gitignore` above it, the user's
/// global excludes or a repo's `.git/info/exclude` (a `*` in `~/.gitignore`
/// is common) would otherwise empty a knowledge base the user pointed at.
fn collect_files(root: &Path) -> Vec<PathBuf> {
    let walker = ignore::WalkBuilder::new(root)
        .hidden(true) // dotfiles and dot-folders, as before
        .require_git(false)
        .parents(false)
        .git_global(false)
        .git_exclude(false)
        .filter_entry(|e| {
            let is_dir = e.file_type().is_some_and(|t| t.is_dir());
            !(is_dir && e.depth() > 0 && SKIP_DIRS.contains(&e.file_name().to_string_lossy().as_ref()))
        })
        .build();
    walker
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
        .map(|e| e.into_path())
        .filter(|p| is_indexable(p))
        // An oversized PDF goes on, for the run to say why it isn't searchable.
        .filter(|p| ext_lower(p).as_deref() == Some("pdf") || file_len(p) <= MAX_FILE_BYTES)
        .collect()
}

// ── global knowledge base ─────────────────────────────────────────────────────

/// Reserved project id backing the *global* knowledge base — the index over the
/// app's default directory, usable by chats that aren't in a project. It's a
/// hidden `projects` row (filtered out of `list_projects`) so the global KB
/// reuses every per-project mechanism (config, indexing, search) unchanged.
pub const GLOBAL_KB_ID: &str = "__global_kb__";

/// Create the hidden global-KB project row if it doesn't exist yet. Idempotent.
pub async fn ensure_global_project(db: impl sqlx::SqliteExecutor<'_>) -> AppResult<()> {
    let now = now_ts();
    sqlx::query(
        "INSERT OR IGNORE INTO projects (id, name, default_context_enabled, created_at, updated_at)
         VALUES (?1, 'Global Knowledge', 0, ?2, ?2)",
    )
    .bind(GLOBAL_KB_ID)
    .bind(now)
    .execute(db)
    .await?;
    Ok(())
}

/// The default embedding provider+model new projects inherit, taken from the
/// global-KB row. Returns `(None, None)` when the global KB isn't configured.
pub async fn default_embedding_config(db: &SqlitePool) -> (Option<String>, Option<String>) {
    let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT kb_provider_id, kb_embedding_model FROM projects WHERE id = ?1",
    )
    .bind(GLOBAL_KB_ID)
    .fetch_optional(db)
    .await
    .ok()
    .flatten();
    row.unwrap_or((None, None))
}

// ── provider/client helpers ──────────────────────────────────────────────────

pub(crate) async fn load_project(db: &SqlitePool, project_id: &str) -> AppResult<Project> {
    let cols = crate::commands::projects::PROJECT_COLS;
    sqlx::query_as::<_, Project>(&format!("SELECT {cols} FROM projects WHERE id = ?1"))
        .bind(project_id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("project {project_id}")))
}

pub(crate) async fn load_provider(db: &SqlitePool, provider_id: &str) -> AppResult<Provider> {
    sqlx::query_as::<_, Provider>(
        "SELECT id, name, base_url, api_key, default_model, created_at, max_parallel FROM providers WHERE id = ?1",
    )
    .bind(provider_id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("provider {provider_id}")))
}

/// Resolve a project's embedding config into a ready client + model name, or a
/// descriptive error if it isn't configured.
pub(crate) async fn embedding_target<'a>(
    db: &SqlitePool,
    http: &'a reqwest::Client,
    project: &Project,
) -> AppResult<(LlmClient<'a>, String)> {
    let provider_id = project
        .kb_provider_id
        .as_deref()
        .ok_or_else(|| AppError::Provider("no embedding provider set for this project".into()))?;
    let model = project
        .kb_embedding_model
        .clone()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| AppError::Provider("no embedding model set for this project".into()))?;
    let provider = load_provider(db, provider_id).await?;
    let client = LlmClient::new(http, &provider.base_url, provider.api_key.as_deref());
    Ok((client, model))
}

/// Embed inputs in batches, flattening into one vector list in input order.
pub(crate) async fn embed_all(
    client: &LlmClient<'_>,
    model: &str,
    inputs: &[String],
    patience: &mut u32,
) -> AppResult<Vec<Vec<f32>>> {
    let mut out = Vec::with_capacity(inputs.len());
    for batch in inputs.chunks(EMBED_BATCH) {
        let vecs = client.embed_patiently(model, batch, patience).await?;
        out.extend(vecs);
    }
    Ok(out)
}

// ── public API ────────────────────────────────────────────────────────────────

/// Whether a project currently has any indexed chunks. Drives whether the
/// `search_knowledge` tool is offered to a chat.
pub async fn has_index(db: &SqlitePool, project_id: &str) -> bool {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM kb_chunks WHERE project_id = ?1")
        .bind(project_id)
        .fetch_one(db)
        .await
        .unwrap_or(0);
    count > 0
}

/// The `# Knowledge` system-prompt block for a chat whose scope has an index.
///
/// Without this the retrieval tool was effectively dead weight: it was appended
/// to the tool array and never mentioned anywhere else, so a model saw
/// `search_local_files` sitting beside `read`, `read`,
/// `glob` and `grep` with no indication that an index existed,
/// what was in it, or when to prefer it. It reliably reached for the file tools
/// it already understood and the embedding index went unused. Every other
/// context system here (skills, memory, the leader roster, the agent loop) earns
/// its use through a prompt block; this is knowledge's.
///
/// Deliberately free of counts and timestamps. This sits in the system prompt,
/// which precedes the whole history, and prefix caches match byte-exact — a
/// document count that ticks up on every re-index would invalidate the cache for
/// the entire conversation, which is the mistake `compact_hint` made before it
/// was bucketed (see docs/COMPETITORS.md). What it names — the scope and the
/// routing rule — changes only when the project itself does.
pub async fn build_knowledge_block(db: &SqlitePool, project_id: &str) -> Option<String> {
    let (name, dir): (Option<String>, Option<String>) =
        sqlx::query_as("SELECT name, directory FROM projects WHERE id = ?1")
            .bind(project_id)
            .fetch_optional(db)
            .await
            .ok()
            .flatten()?;

    let scope = if project_id == GLOBAL_KB_ID {
        "the user's default files folder".to_string()
    } else {
        match (name, dir.as_deref().filter(|d| !d.trim().is_empty())) {
            (Some(n), Some(d)) => format!("the **{n}** project's folder (`{d}`)"),
            (Some(n), None) => format!("the **{n}** project's folder"),
            (None, Some(d)) => format!("`{d}`"),
            (None, None) => "this project's folder".to_string(),
        }
    };

    Some(format!(
        "# Knowledge\n\
         The documents in {scope} have been indexed for semantic search, and you can query \
         that index with `search_local_files`. It searches by *meaning*, so you can ask for \
         what you want in plain language instead of guessing the wording a file uses, and it \
         returns the matching passages with the file each came from.\n\
         \n\
         Use it first whenever the answer might be in the user's own files — before opening \
         anything by hand. It is faster and cheaper than listing folders and reading files to \
         find where something is discussed, and it searches documents you have not opened and \
         would have no reason to guess at.\n\
         \n\
         Choose between it and the file tools this way:\n\
         - Conceptual or open-ended (\"what did we decide about X\", \"how does Y work\", \
         \"where is Z discussed\") → `search_local_files`.\n\
         - An exact string, symbol, or error message you already know → `grep`.\n\
         - A path you already have, or one search just gave you → `read`.\n\
         \n\
         Cite what you use: the results carry `ref` numbers, so mark a claim drawn from a \
         passage with its `[n]` the same way you would a web source."
    ))
}

/// The word index as migration 060 made it keeps its own copy of every passage. This one reads them from `kb_chunks`.
/// A row not in it yet (`fill_words`) must not be taken out of it: that would spoil the index, hence the WHEN. Before the
/// delete, while the text is still there to read: the 'delete' command, for afterwards, does not note that words were wiped
/// (FTS5's secure-delete, which older versions turn on for a delete), and SQLite's own check then calls the index damaged.
const WORDS_WITHOUT_COPY: &str = "
DROP TRIGGER IF EXISTS kb_chunks_fts_ai;
DROP TRIGGER IF EXISTS kb_chunks_fts_ad;
DROP TRIGGER IF EXISTS kb_chunks_fts_bd;
DROP TABLE IF EXISTS kb_chunks_fts;
CREATE VIRTUAL TABLE kb_chunks_fts USING fts5(text, content='kb_chunks', content_rowid='rowid', tokenize='unicode61 remove_diacritics 2');
CREATE TRIGGER kb_chunks_fts_ai AFTER INSERT ON kb_chunks
BEGIN
  INSERT INTO kb_chunks_fts(rowid, text) VALUES (new.rowid, new.text);
END;
CREATE TRIGGER kb_chunks_fts_bd BEFORE DELETE ON kb_chunks WHEN EXISTS (SELECT 1 FROM kb_chunks_fts_docsize WHERE id = old.rowid)
BEGIN
  DELETE FROM kb_chunks_fts WHERE rowid = old.rowid;
END;";

/// Once per database, after the start: give up the word index's copy of the passages, 39% of what Everything takes. Not a
/// migration, which would hold up the start for seconds. Killed at any point, the next start goes on where it stopped;
/// until the end a search finds less. The file keeps the freed space for what comes next ("Compact the database" returns it).
/// shortcut: the swap wipes the old copy in one write (others wait 0.6 s with 200,000 messages); wipe it in parts if libraries grow to millions.
pub async fn drop_words_copy(db: &SqlitePool) -> AppResult<()> {
    let _one = crate::db::words::ONE.lock().await;
    let sql: String = sqlx::query_scalar("SELECT sql FROM sqlite_master WHERE name = 'kb_chunks_fts'").fetch_one(db).await?;
    if !sql.contains("content='kb_chunks'") {
        // Read before the write lock is taken: wiping it is then mostly from memory, and others wait less.
        let _: Option<i64> = sqlx::query_scalar("SELECT SUM(length(c0)) FROM kb_chunks_fts_content").fetch_one(db).await?;
        empty_words(db).await?;
    }
    fill_words(db).await
}

async fn empty_words(db: &SqlitePool) -> AppResult<()> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    sqlx::query(WORDS_WITHOUT_COPY).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

/// After compacting: the word index goes by the passages' row numbers. SQLite keeps those of a table with an index, but doesn't
/// promise it. Where it doesn't, it numbers the rows from 1 in the order they had, so either the numbers in use are others
/// than before or no passage has moved: to compare them is enough. Built again only if they differ; cut off in that, the next
/// start goes on with it ([`drop_words_copy`]).
pub(crate) async fn fit_words(db: &SqlitePool) -> AppResult<()> {
    let fits: bool = sqlx::query_scalar(WORDS_FIT).fetch_one(db).await?;
    if !fits {
        tracing::warn!("the word index no longer fits its passages: built again");
        empty_words(db).await?;
        fill_words(db).await?;
    }
    Ok(())
}

const WORDS_FIT: &str = "SELECT (SELECT COUNT(*) FROM kb_chunks) = (SELECT COUNT(*) FROM kb_chunks_fts_docsize)
    AND NOT EXISTS (SELECT 1 FROM kb_chunks WHERE rowid NOT IN (SELECT id FROM kb_chunks_fts_docsize))";

/// Put every passage that is not in the word index into it, a few at a time.
async fn fill_words(db: &SqlitePool) -> AppResult<()> {
    let mut began = std::time::Instant::now();
    let left: Vec<i64> = sqlx::query_scalar("SELECT rowid FROM kb_chunks WHERE rowid NOT IN (SELECT id FROM kb_chunks_fts_docsize) ORDER BY rowid").fetch_all(db).await?;
    for part in left.chunks(1000) {
        // Looked at again: some may be gone by now, or come in by themselves.
        sqlx::query(
            "INSERT INTO kb_chunks_fts(rowid, text) SELECT rowid, text FROM kb_chunks
              WHERE rowid BETWEEN ?1 AND ?2 AND rowid NOT IN (SELECT id FROM kb_chunks_fts_docsize WHERE id BETWEEN ?1 AND ?2)",
        )
        .bind(part[0])
        .bind(part[part.len() - 1])
        .execute(db)
        .await?;
        // SQLite keeps no queue: whoever waits to write looks every 0.1 s, and has its turn only if the lock is free just then.
        if began.elapsed() > std::time::Duration::from_millis(200) {
            tokio::time::sleep(std::time::Duration::from_millis(110)).await;
            began = std::time::Instant::now();
        }
    }
    Ok(())
}

/// (Re)index a project's directory. Unchanged files (same content hash) are
/// skipped; changed/new files are re-embedded; files gone from disk are pruned.
/// Per-file failures are recorded without aborting the whole run.
/// One index run at a time. Two over the same files (Index pressed while the
/// watcher re-indexes) each created the new documents, and one failed on the
/// other's rows with a foreign-key or "database is locked" error.
/// shortcut: one lock for every scope, so a long index holds up another project's; key it by project if that bites.
static INDEX_RUN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Take a document out of the index and keep it out: its row stays, marked, so that the watcher and the next
/// start don't read the file in again. Only [`let_back`] (Read again, or adding the file again) undoes it.
/// False when there is no such document.
pub(crate) async fn leave_out(db: &SqlitePool, document_id: &str) -> AppResult<bool> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let r = sqlx::query("UPDATE kb_documents SET status = 'removed', hash = '', chunk_count = 0, error = NULL WHERE id = ?1 AND status <> 'removed'")
        .bind(document_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM kb_chunks WHERE document_id = ?1").bind(document_id).execute(&mut *tx).await?;
    crate::db::words::note(&mut tx, crate::db::words::SOON).await?;
    tx.commit().await?;
    Ok(r.rows_affected() > 0)
}

/// Forget what was taken out of a project's index — all of it, or the files named — so the next run reads it.
pub(crate) async fn let_back(db: &SqlitePool, project_id: &str, names: Option<&[String]>) -> AppResult<()> {
    let names = names.map(serde_json::to_string).transpose()?;
    sqlx::query("DELETE FROM kb_documents WHERE project_id = ?1 AND status = 'removed' AND (?2 IS NULL OR path IN (SELECT value FROM json_each(?2)))")
        .bind(project_id)
        .bind(names)
        .execute(db)
        .await?;
    Ok(())
}

/// The first statement of a write: the project still embeds with what this run started with. A Save that
/// changed the model cleared the index without waiting for the run (4 Dec sweep 8); the run stops here
/// instead of filling the cleared index with the old model's vectors. A write, so nothing lands between.
async fn still_current(conn: &mut sqlx::SqliteConnection, project: &Project) -> AppResult<()> {
    let r = sqlx::query(
        "UPDATE projects SET kb_provider_id = kb_provider_id WHERE id = ?1 AND kb_provider_id IS ?2 AND kb_embedding_model IS ?3",
    )
    .bind(&project.id)
    .bind(&project.kb_provider_id)
    .bind(&project.kb_embedding_model)
    .execute(conn)
    .await?;
    if r.rows_affected() == 0 {
        return Err(AppError::Invalid(
            "The embedding model changed while this index ran, so it stopped. Index again to use the new model.".into(),
        ));
    }
    Ok(())
}

/// Each PDF read since the app opened: its time and size then, and its text's hash.
type PdfRead = ((Option<std::time::SystemTime>, u64), String);
static PDFS_READ: std::sync::LazyLock<std::sync::Mutex<HashMap<PathBuf, PdfRead>>> = std::sync::LazyLock::new(Default::default);

/// Projects with an index run going or queued, for the status's `indexing`.
static INDEXING: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

struct Indexing(String);
impl Drop for Indexing {
    fn drop(&mut self) {
        let mut v = INDEXING.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = v.iter().position(|p| *p == self.0) {
            v.remove(i);
        }
    }
}

/// Whether an index run of this project is going or waiting its turn.
pub fn is_indexing(project_id: &str) -> bool {
    INDEXING.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|p| p == project_id)
}

pub async fn index_project(
    db: &SqlitePool,
    http: &reqwest::Client,
    project_id: &str,
) -> AppResult<IndexSummary> {
    INDEXING.lock().unwrap_or_else(|e| e.into_inner()).push(project_id.to_string());
    let _shown = Indexing(project_id.to_string());
    let _one_at_a_time = INDEX_RUN.lock().await;
    let project = load_project(db, project_id).await?;
    let dir = project
        .directory
        .clone()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| AppError::Provider("this project has no folder. Pick one in the project's settings".into()))?;
    let root = PathBuf::from(&dir);
    if !root.is_dir() {
        return Err(AppError::Provider(format!("the project folder does not exist: {dir}")));
    }
    // With no embedding model the files are still split and indexed, for search by words.
    let target = match has_model(&project) {
        true => Some(embedding_target(db, http, &project).await?),
        false => None,
    };
    // Files read before a model was set have no vectors: read them again, unchanged or not.
    let wordless: std::collections::HashSet<String> = sqlx::query_scalar(
        "SELECT DISTINCT document_id FROM kb_chunks WHERE project_id = ?1 AND length(embedding) = 0",
    )
    .bind(project_id)
    .fetch_all(db)
    .await?
    .into_iter()
    .collect();
    // From before the first file is read: one saved while the run goes on is newer than this, also in its first millisecond.
    let mut started = now_ts() - 1;
    let mut patience = crate::llm::client::EMBED_RETRIES;
    // Why the embedding server can't be reached: each try waits up to 10 seconds, so the files after it don't ask again.
    let mut unreachable: Option<String> = None;
    let files = collect_files(&root);
    let mut stored_dims: Option<usize> = project.kb_dimensions.map(|d| d as usize);

    // Run twice at most: a second time from empty when the model turns out to
    // answer in another vector space than the index holds.
    'run: loop {
        // Existing index: path -> (document id, content hash).
        let existing: HashMap<String, (String, String)> = sqlx::query_as::<_, (String, String, String)>(
            "SELECT path, id, hash FROM kb_documents WHERE project_id = ?1",
        )
        .bind(project_id)
        .fetch_all(db)
        .await?
        .into_iter()
        .map(|(path, id, hash)| (path, (id, hash)))
        .collect();

        let out: std::collections::HashSet<String> = sqlx::query_scalar("SELECT path FROM kb_documents WHERE project_id = ?1 AND status = 'removed'")
            .bind(project_id)
            .fetch_all(db)
            .await?
            .into_iter()
            .collect();

        let mut summary = IndexSummary::default();
        let mut seen_paths: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut dimensions = stored_dims;

        for abs in &files {
            let abs = abs.clone();
            let rel = abs
                .strip_prefix(&root)
                .unwrap_or(&abs)
                .to_string_lossy()
                .replace('\\', "/");
            if out.contains(&rel) {
                seen_paths.insert(rel);
                continue;
            }

            // A PDF is added to be read, so one too big to index says so.
            // A file gone since the walk reads as nothing below and is pruned, not called too large.
            let len = std::fs::metadata(&abs).map_or(0, |m| m.len());
            let pdf = ext_lower(&abs).as_deref() == Some("pdf");
            let limit = if pdf { MAX_PDF_BYTES } else { MAX_FILE_BYTES };
            if len > limit {
                summary.failed += 1;
                summary.errors.push(format!(
                    "{rel}: too large to index ({:.1} MB; the limit is {} MB)",
                    len as f64 / 1e6,
                    limit / 1_000_000
                ));
                continue;
            }
            // A long PDF takes a second or more to read, and every save in the folder starts a run: one
            // untouched since it was last read is not read again.
            let version = pdf.then(|| (std::fs::metadata(&abs).and_then(|m| m.modified()).ok(), len));
            if let (Some(v), Some((id, hash))) = (&version, existing.get(&rel)) {
                let same = PDFS_READ.lock().unwrap_or_else(|e| e.into_inner()).get(&abs).is_some_and(|r| r.0 == *v && r.1 == *hash);
                if same && (target.is_none() || !wordless.contains(id)) && !off_limits(&abs) {
                    seen_paths.insert(rel);
                    summary.unchanged += 1;
                    continue;
                }
            }
            // Kept as last read, and still counted as changed, so the next start tries again.
            if in_use(&abs) {
                seen_paths.insert(rel.clone());
                started = started.min(changed_at(&abs) - 1);
                summary.failed += 1;
                summary.errors.push(format!("{rel}: another program is using it"));
                continue;
            }
            // Seen only once it reads as text: a file emptied, made binary or gone
            // since the walk is pruned rather than left searchable as it was.
            let text = match read_document_text(&abs) {
                Some(t) => t,
                // A binary file named like text is noise; a PDF with no text was added to be searched.
                None if ext_lower(&abs).as_deref() == Some("pdf") => {
                    summary.failed += 1;
                    summary.errors.push(format!("{rel}: no text could be read (a scanned or damaged PDF)"));
                    continue;
                }
                None => continue,
            };
            if pdf && text.len() as u64 > MAX_FILE_BYTES {
                summary.failed += 1;
                summary.errors.push(format!(
                    "{rel}: too much text to index ({:.1} MB of text; the limit is {} MB)",
                    text.len() as f64 / 1e6,
                    MAX_FILE_BYTES / 1_000_000
                ));
                continue;
            }
            seen_paths.insert(rel.clone());
            let hash = content_hash(&text);
            if let Some(v) = version {
                PDFS_READ.lock().unwrap_or_else(|e| e.into_inner()).insert(abs.clone(), (v, hash.clone()));
            }

            // Unchanged since last index → leave its chunks in place.
            if let Some((id, prev_hash)) = existing.get(&rel) {
                if prev_hash == &hash && (target.is_none() || !wordless.contains(id)) {
                    summary.unchanged += 1;
                    continue;
                }
            }

            let chunks = chunk_text(&text);
            if chunks.is_empty() {
                continue;
            }

            let doc_id = existing
                .get(&rel)
                .map(|(id, _)| id.clone())
                .unwrap_or_else(new_id);
            let title = abs
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_else(|| rel.clone());
            let now = now_ts();

            let embedded = match (&target, &unreachable) {
                (None, _) => Ok(vec![Vec::new(); chunks.len()]),
                (_, Some(why)) => Err(why.clone()),
                (Some((client, model)), None) => embed_all(client, model, &chunks, &mut patience).await.map_err(|e| {
                    if matches!(&e, AppError::Http(h) if h.is_connect()) {
                        unreachable = Some(e.to_string());
                    }
                    e.to_string()
                }),
            };
            let vectors = match embedded {
                Ok(v) => v,
                Err(e) => {
                    summary.failed += 1;
                    summary.errors.push(format!("{rel}: {e}"));
                    // Kept for search by words, and given its vectors on a later run: a changed file must not
                    // go on answering with its old text, nor a new one stay unfound until the folder changes again.
                    vec![Vec::new(); chunks.len()]
                }
            };
            if let Some(v) = vectors.first().filter(|v| !v.is_empty()) {
                if stored_dims.is_some_and(|d| d != v.len()) {
                    // Same model name, another vector space (a local server
                    // swapped the model behind it): the old vectors can never
                    // match a query again, so start over from empty.
                    tracing::info!("{project_id}: embeddings are now {} wide, the index {}; re-indexing all", v.len(), stored_dims.unwrap_or(0));
                    sqlx::query("DELETE FROM kb_documents WHERE project_id = ?1 AND status <> 'removed'").bind(project_id).execute(db).await?;
                    stored_dims = None;
                    continue 'run;
                }
                dimensions = Some(v.len());
            }
            // Replace this document's chunks atomically.
            let mut tx = db.begin_with(crate::db::WRITE).await?;
            still_current(&mut tx, &project).await?;
            // Taken out while this file was being embedded: it stays out.
            let taken_out: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM kb_documents WHERE id = ?1 AND status = 'removed')")
                .bind(&doc_id)
                .fetch_one(&mut *tx)
                .await?;
            if taken_out {
                continue;
            }
            if sqlx::query("DELETE FROM kb_chunks WHERE document_id = ?1").bind(&doc_id).execute(&mut *tx).await?.rows_affected() > 0 {
                crate::db::words::note(&mut tx, crate::db::words::DAILY).await?;
            }
            sqlx::query(
                "INSERT INTO kb_documents (id, project_id, path, title, hash, chunk_count, status, error, indexed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'indexed', NULL, ?7)
                 ON CONFLICT(project_id, path) DO UPDATE SET
                   title = excluded.title, hash = excluded.hash,
                   chunk_count = excluded.chunk_count, status = 'indexed',
                   error = NULL, indexed_at = excluded.indexed_at",
            )
            .bind(&doc_id)
            .bind(project_id)
            .bind(&rel)
            .bind(&title)
            .bind(&hash)
            .bind(chunks.len() as i64)
            .bind(now)
            .execute(&mut *tx)
            .await?;
            for (ordinal, (chunk, vector)) in chunks.iter().zip(vectors.iter()).enumerate() {
                sqlx::query(
                    "INSERT INTO kb_chunks (id, project_id, document_id, ordinal, text, embedding, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                )
                .bind(new_id())
                .bind(project_id)
                .bind(&doc_id)
                .bind(ordinal as i64)
                .bind(chunk)
                .bind(vec_to_blob(vector))
                .bind(now)
                .execute(&mut *tx)
                .await?;
            }
            tx.commit().await?;
            summary.indexed += 1;
            summary.total_chunks += chunks.len();
        }

        // Prune documents whose files are gone (chunks cascade-delete).
        for (path, (id, _)) in &existing {
            if !seen_paths.contains(path) {
                sqlx::query("DELETE FROM kb_documents WHERE id = ?1")
                    .bind(id)
                    .execute(db)
                    .await?;
                summary.removed += 1;
            }
        }

        summary.dimensions = dimensions;
        let mut tx = db.begin_with(crate::db::WRITE).await?;
        still_current(&mut tx, &project).await?;
        sqlx::query("UPDATE projects SET kb_dimensions = ?1, kb_indexed_at = ?2 WHERE id = ?3")
            .bind(dimensions.map(|d| d as i64))
            .bind(started)
            .bind(project_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;

        return Ok(summary);
    }
}

/// Whether the folder differs from what was last read: an indexed file gone, one changed or
/// moved in since, or one still without the vectors its model could not make. Only file times
/// are looked at, never what is in them.
pub(crate) async fn stale(db: &SqlitePool, project_id: &str, root: &Path) -> AppResult<bool> {
    let project = load_project(db, project_id).await?;
    let Some(at) = project.kb_indexed_at else { return Ok(false) };
    if has_model(&project)
        && sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM kb_chunks WHERE project_id = ?1 AND length(embedding) = 0)").bind(project_id).fetch_one(db).await?
    {
        return Ok(true);
    }
    let paths: Vec<String> = sqlx::query_scalar("SELECT path FROM kb_documents WHERE project_id = ?1").bind(project_id).fetch_all(db).await?;
    let root = root.to_path_buf();
    tokio::task::spawn_blocking(move || paths.iter().any(|p| !root.join(p).is_file()) || collect_files(&root).iter().any(|f| changed_at(f) > at))
        .await
        .map_err(|e| AppError::Other(e.to_string()))
}

/// When a file last changed in any way, in ms: a rename or move keeps its old modified time.
fn changed_at(path: &Path) -> i64 {
    let Ok(m) = std::fs::metadata(path) else { return i64::MAX };
    let ms = |t: std::io::Result<std::time::SystemTime>| t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64);
    #[cfg(unix)]
    let moved = {
        use std::os::unix::fs::MetadataExt;
        m.ctime() * 1000 + m.ctime_nsec() / 1_000_000
    };
    #[cfg(not(unix))]
    let moved = ms(m.created());
    ms(m.modified()).max(moved)
}

/// Whether the project has an embedding provider and model chosen.
fn has_model(project: &Project) -> bool {
    project.kb_provider_id.is_some() && project.kb_embedding_model.as_deref().is_some_and(|m| !m.trim().is_empty())
}

/// The top-`k` chunks for `query`: the cosine ranking over embeddings, fused
/// with a keyword ranking (FTS5, bm25) by reciprocal rank, so a rare exact term
/// the embeddings miss still comes back. With no keyword hits the order is the
/// cosine order, as it always was. `score` stays the cosine similarity. A
/// project with no embedding model is searched by words alone, at score 0.
pub async fn search(
    db: &SqlitePool,
    http: &reqwest::Client,
    project_id: &str,
    query: &str,
    k: usize,
) -> AppResult<Vec<SearchHit>> {
    let project = load_project(db, project_id).await?;
    if !has_model(&project) {
        return word_search(db, &project, query, k).await;
    }
    let (client, model) = embedding_target(db, http, &project).await?;
    let query_vec = client
        .embed(&model, std::slice::from_ref(&query.to_string()))
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| AppError::Provider("embedding provider returned no vector".into()))?;
    if let Some(d) = project.kb_dimensions.filter(|d| *d as usize != query_vec.len()) {
        return Err(AppError::Provider(format!(
            "the embedding model now returns {}-dimensional vectors but this index holds {d}; re-index the knowledge base",
            query_vec.len()
        )));
    }

    let rows = sqlx::query_as::<_, (i64, String, String, i64, String, Vec<u8>)>(
        "SELECT c.rowid, d.path, d.title, c.ordinal, c.text, c.embedding
         FROM kb_chunks c JOIN kb_documents d ON d.id = c.document_id
         WHERE c.project_id = ?1",
    )
    .bind(project_id)
    .fetch_all(db)
    .await?;

    // Stored paths are relative to the project directory; resolve them back to
    // absolute so a citation can be revealed in the file manager.
    let root = project
        .directory
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(PathBuf::from);

    let mut scored: Vec<(i64, SearchHit)> = rows
        .into_iter()
        .map(|(rowid, path, title, ordinal, text, blob)| {
            let score = cosine(&query_vec, &blob_to_vec(&blob));
            let abs_path = root
                .as_ref()
                .map(|r| r.join(&path).to_string_lossy().to_string());
            (rowid, SearchHit { path, abs_path, title, ordinal, text, score })
        })
        .collect();
    scored.sort_by(|a, b| b.1.score.partial_cmp(&a.1.score).unwrap_or(std::cmp::Ordering::Equal));

    let keyword: Vec<i64> = match keyword_query(query) {
        // A query FTS5 still refuses is no keyword hits, not a failed search.
        Some(q) => sqlx::query_scalar(
            "SELECT f.rowid FROM kb_chunks_fts f JOIN kb_chunks c ON c.rowid = f.rowid
             WHERE kb_chunks_fts MATCH ?1 AND c.project_id = ?2
             ORDER BY bm25(kb_chunks_fts) LIMIT ?3",
        )
        .bind(q)
        .bind(project_id)
        .bind(KEYWORD_DEPTH as i64)
        .fetch_all(db)
        .await
        .unwrap_or_default(),
        None => Vec::new(),
    };
    let order = fuse(&scored.iter().map(|(id, _)| *id).collect::<Vec<_>>(), &keyword);
    let mut by_id: std::collections::HashMap<i64, SearchHit> = scored.into_iter().collect();
    Ok(order.into_iter().filter_map(|id| by_id.remove(&id)).take(k).collect())
}

/// Search by words: the same stemmed, bm25-ranked query "search everything" makes.
async fn word_search(db: &SqlitePool, project: &Project, query: &str, k: usize) -> AppResult<Vec<SearchHit>> {
    let Some(q) = crate::brain::stem_query(query) else { return Ok(Vec::new()) };
    let rows: Vec<(String, String, i64, String)> = sqlx::query_as(
        "SELECT d.path, d.title, c.ordinal, c.text FROM kb_chunks_fts f
         JOIN kb_chunks c ON c.rowid = f.rowid JOIN kb_documents d ON d.id = c.document_id
         WHERE kb_chunks_fts MATCH ?1 AND c.project_id = ?2
         ORDER BY bm25(kb_chunks_fts) LIMIT ?3",
    )
    .bind(q)
    .bind(&project.id)
    .bind(k as i64)
    .fetch_all(db)
    .await?;
    let root = project.directory.as_deref().map(str::trim).filter(|d| !d.is_empty()).map(PathBuf::from);
    Ok(rows
        .into_iter()
        .map(|(path, title, ordinal, text)| {
            let abs_path = root.as_ref().map(|r| r.join(&path).to_string_lossy().to_string());
            SearchHit { path, abs_path, title, ordinal, text, score: 0.0 }
        })
        .collect())
}

/// How deep the keyword ranking goes before fusion.
const KEYWORD_DEPTH: usize = 50;
/// The usual reciprocal-rank-fusion constant: it damps the head of each list
/// so one list's first place cannot outvote everything else.
const RRF_K: f32 = 60.0;

/// Reciprocal rank fusion of the cosine order (every chunk) and the keyword
/// order (the chunks FTS matched). With no keyword hits the cosine order comes
/// back unchanged; a tie keeps the cosine order.
pub(crate) fn fuse(semantic: &[i64], keyword: &[i64]) -> Vec<i64> {
    if keyword.is_empty() {
        return semantic.to_vec();
    }
    let rank = |list: &[i64]| -> std::collections::HashMap<i64, usize> {
        list.iter().enumerate().map(|(i, id)| (*id, i)).collect()
    };
    let (sem, kw) = (rank(semantic), rank(keyword));
    let score = |id: &i64| -> f32 {
        let part = |r: Option<&usize>| r.map_or(0.0, |r| 1.0 / (RRF_K + *r as f32 + 1.0));
        part(sem.get(id)) + part(kw.get(id))
    };
    let mut out = semantic.to_vec();
    // Keyword hits are always chunks of this project, so normally already in
    // `semantic`; one that is not (indexed mid-query) is still kept.
    out.extend(keyword.iter().filter(|id| !sem.contains_key(id)));
    out.sort_by(|a, b| score(b).partial_cmp(&score(a)).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// A question as an FTS5 query that cannot throw: every word quoted (which
/// strips FTS5's operators of meaning) and OR-ed, since a natural question
/// shares few of its words with the passage that answers it; bm25 then ranks
/// the rare ones first. Words of one character carry nothing and are dropped.
pub(crate) fn keyword_query(query: &str) -> Option<String> {
    let words: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-' && c != '.')
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| w.chars().count() > 1)
        .map(|w| format!("\"{}\"", w.replace('"', "\"\"")))
        .collect();
    if words.is_empty() { None } else { Some(words.join(" OR ")) }
}

#[cfg(test)]
mod fusion_tests {
    use super::*;

    #[test]
    fn without_keyword_hits_the_cosine_order_stands() {
        assert_eq!(fuse(&[3, 1, 2], &[]), vec![3, 1, 2]);
    }

    #[test]
    fn a_keyword_hit_the_embeddings_ranked_low_comes_up() {
        // Chunk 9 is last by cosine but the only keyword hit: it beats every
        // chunk that only one list liked less.
        let semantic: Vec<i64> = (1..=9).collect();
        let fused = fuse(&semantic, &[9]);
        assert_eq!(fused[0], 9);
        assert_eq!(&fused[1..], &[1, 2, 3, 4, 5, 6, 7, 8], "the rest keep their cosine order");
        // Agreement wins: first in both beats first in one.
        assert_eq!(fuse(&[1, 2, 3], &[2, 1])[0], 1);
        assert_eq!(fuse(&[1, 2, 3], &[3, 2]), vec![3, 2, 1], "liked by both lists beats first in only one");
    }

    #[tokio::test]
    async fn a_project_with_no_model_is_searched_by_words() {
        let dir = std::env::temp_dir().join(format!("mz-words-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("cells.md"), "Mitochondria produce ATP by respiration.").unwrap();
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO projects (id, name, directory, created_at, updated_at) VALUES ('p','p',?1,0,0)")
            .bind(dir.to_string_lossy().to_string()).execute(&db).await.unwrap();
        let http = reqwest::Client::new();
        assert_eq!(index_project(&db, &http, "p").await.unwrap().indexed, 1);
        let hits = search(&db, &http, "p", "what produces ATP?", 5).await.unwrap();
        assert_eq!(hits[0].path, "cells.md");
        assert!(hits[0].abs_path.as_deref().unwrap().ends_with("cells.md"));
        assert!(search(&db, &http, "p", "volcanoes", 5).await.unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_question_becomes_a_query_that_cannot_throw() {
        assert_eq!(keyword_query("What about \"zeolite-7\" AND x?").as_deref(), Some("\"What\" OR \"about\" OR \"zeolite-7\" OR \"AND\""));
        assert_eq!(keyword_query("? ! a"), None);
        assert_eq!(keyword_query("max_tokens config.yaml").as_deref(), Some("\"max_tokens\" OR \"config.yaml\""));
    }

    #[tokio::test]
    async fn the_keyword_index_follows_the_chunks() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::query("PRAGMA foreign_keys = ON").execute(&db).await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p','p',0,0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO kb_documents (id, project_id, path, title, hash, indexed_at) VALUES ('d','p','a.md','a','h',0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO kb_chunks (id, project_id, document_id, ordinal, text, embedding, created_at) VALUES ('c','p','d',0,'the zeolite-7 catalyst',x'',0)").execute(&db).await.unwrap();
        let hits = |q: &'static str| {
            let db = db.clone();
            async move {
                sqlx::query_scalar::<_, i64>("SELECT rowid FROM kb_chunks_fts WHERE kb_chunks_fts MATCH ?1")
                    .bind(keyword_query(q).unwrap()).fetch_all(&db).await.unwrap().len()
            }
        };
        assert_eq!(hits("what about zeolite-7?").await, 1);
        sqlx::query("DELETE FROM projects WHERE id = 'p'").execute(&db).await.unwrap();
        assert_eq!(hits("zeolite-7").await, 0, "a cascade delete takes the keyword entry with it");
    }

    /// A library from before 0.23.16, and one whose move was cut off: what comes in or goes out meanwhile, and all of it after.
    #[tokio::test]
    async fn the_word_index_gives_up_its_copy_and_keeps_every_word() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p','p',0,0);
             INSERT INTO kb_documents (id, project_id, path, title, hash, indexed_at) VALUES ('d','p','a.md','a','h',0);",
        ).execute(&db).await.unwrap();
        let add = |id: i64| { let db = db.clone(); async move {
            sqlx::query("INSERT INTO kb_chunks (id, project_id, document_id, ordinal, text, embedding, created_at) VALUES ('c' || ?1,'p','d',0,'common word' || ?1,x'',0)").bind(id).execute(&db).await.unwrap();
        } };
        let remove = |id: i64| { let db = db.clone(); async move {
            sqlx::query("DELETE FROM kb_chunks WHERE id = 'c' || ?1").bind(id).execute(&db).await.unwrap();
        } };
        // Every row the index finds, and SQLite's own comparison of the index with the passages.
        let found = |q: &'static str| { let db = db.clone(); async move {
            sqlx::query("INSERT INTO kb_chunks_fts(kb_chunks_fts, rank) VALUES ('integrity-check', 1)").execute(&db).await.unwrap();
            sqlx::query_scalar::<_, i64>("SELECT rowid FROM kb_chunks_fts WHERE kb_chunks_fts MATCH ?1 ORDER BY rowid").bind(q).fetch_all(&db).await.unwrap()
        } };
        for i in 1..=2500 { add(i).await; }
        remove(7).await;
        // Cut off after the swap: nothing is in the index yet.
        sqlx::query(WORDS_WITHOUT_COPY).execute(&db).await.unwrap();
        add(2501).await;
        remove(8).await;
        remove(2501).await;
        add(2502).await;
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT rowid FROM kb_chunks_fts WHERE kb_chunks_fts MATCH 'common'").fetch_all(&db).await.unwrap(), [2501], "the last row's number is used again");
        for _ in 0..2 {
            drop_words_copy(&db).await.unwrap();
            let all: Vec<i64> = sqlx::query_scalar("SELECT rowid FROM kb_chunks ORDER BY rowid").fetch_all(&db).await.unwrap();
            assert_eq!((all.len(), found("common").await), (2499, all));
        }
        add(2503).await;
        // As when a chat is deleted: the last row came in by itself, so its part of the index is left empty.
        let mut tx = db.begin_with(crate::db::WRITE).await.unwrap();
        let wipe = "INSERT INTO kb_chunks_fts(kb_chunks_fts, rank) VALUES ('secure-delete', ?1)"; // as older versions do
        sqlx::query(wipe).bind(true).execute(&mut *tx).await.unwrap();
        sqlx::query("DELETE FROM kb_chunks WHERE id IN ('c9', 'c2503')").execute(&mut *tx).await.unwrap();
        sqlx::query(wipe).bind(false).execute(&mut *tx).await.unwrap();
        tx.commit().await.unwrap();
        assert!(found("word9").await.is_empty() && found("word8").await.is_empty());
        assert_eq!(found("word2502").await, [2501]);
        assert!(sqlx::query("SELECT 1 FROM kb_chunks_fts_content").execute(&db).await.is_err(), "no second copy");
    }

    /// Passages 1 to 3000 but for every seventh, in the word index as migration 060 made it.
    async fn library(dir: &Path) -> SqlitePool {
        let db = crate::db::init(dir).await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p','p',0,0);
             INSERT INTO kb_documents (id, project_id, path, title, hash, indexed_at) VALUES ('d','p','a.md','a','h',0);
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 3000)
             INSERT INTO kb_chunks (id, project_id, document_id, ordinal, text, embedding, created_at) SELECT 'c' || i, 'p', 'd', i, 'common word' || i, x'', 0 FROM n;
             DELETE FROM kb_chunks WHERE ordinal % 7 = 0;",
        ).execute(&db).await.unwrap();
        db
    }

    /// Every passage is found by its own word and no other, and SQLite's comparison of the index with the passages is content.
    async fn sound(db: &SqlitePool) {
        sqlx::query("INSERT INTO kb_chunks_fts(kb_chunks_fts, rank) VALUES ('integrity-check', 1)").execute(db).await.unwrap();
        for i in [1, 8, 1501, 2999] {
            let hit: Vec<String> = sqlx::query_scalar("SELECT c.id FROM kb_chunks_fts f JOIN kb_chunks c ON c.rowid = f.rowid WHERE kb_chunks_fts MATCH ?1").bind(format!("word{i}")).fetch_all(db).await.unwrap();
            assert_eq!(hit, [format!("c{i}")]);
        }
        let n: (i64, i64) = sqlx::query_as("SELECT (SELECT COUNT(*) FROM kb_chunks), (SELECT COUNT(*) FROM kb_chunks_fts WHERE kb_chunks_fts MATCH 'common')").fetch_one(db).await.unwrap();
        assert_eq!(n.0, n.1);
    }

    #[tokio::test]
    async fn compacting_keeps_the_word_index_right() {
        let dir = tempfile::tempdir().unwrap();
        let db = library(dir.path()).await;
        drop_words_copy(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        for i in [1, 2, 3, 5, 9] {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m' || ?1, 'c', 'user', '[]', 0)").bind(i).execute(&db).await.unwrap();
        }
        sqlx::query("DELETE FROM messages WHERE id = 'm2'").execute(&db).await.unwrap();
        // The messages' index goes by their row numbers too.
        let rows = || sqlx::query_as::<_, (i64, String)>("SELECT rowid, id FROM kb_chunks UNION ALL SELECT rowid, id FROM messages ORDER BY id").fetch_all(&db);
        let was = rows().await.unwrap();
        // A setting of the index itself: gone if it is built again.
        sqlx::query("INSERT INTO kb_chunks_fts(kb_chunks_fts, rank) VALUES ('usermerge', 5)").execute(&db).await.unwrap();
        let same = || sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM kb_chunks_fts_config WHERE k = 'usermerge')").fetch_one(&db);
        crate::commands::settings::vacuum(&db, &dir.path().join("multizone.db")).await.unwrap();
        assert_eq!(rows().await.unwrap(), was, "SQLite gave rows new numbers: the messages' search index must be looked at after VACUUM too");
        assert!(same().await.unwrap(), "it fits, so it stays");
        sound(&db).await;
        sqlx::query("DELETE FROM kb_chunks WHERE ordinal % 11 = 0").execute(&db).await.unwrap();
        sound(&db).await;

        // Numbered anew from 1 without gaps, as SQLite does with a table that has no index.
        sqlx::query("UPDATE kb_chunks SET rowid = r.n FROM (SELECT id, row_number() OVER (ORDER BY rowid) AS n FROM kb_chunks) r WHERE r.id = kb_chunks.id").execute(&db).await.unwrap();
        let hit = || sqlx::query_scalar::<_, String>("SELECT c.id FROM kb_chunks_fts f JOIN kb_chunks c ON c.rowid = f.rowid WHERE kb_chunks_fts MATCH 'word1501'").fetch_optional(&db);
        assert_ne!(hit().await.unwrap().as_deref(), Some("c1501"));
        crate::commands::settings::vacuum(&db, &dir.path().join("multizone.db")).await.unwrap();
        assert!(!same().await.unwrap(), "built again");
        sound(&db).await;
        sqlx::query("DELETE FROM kb_chunks WHERE ordinal % 13 = 0").execute(&db).await.unwrap();
        sound(&db).await;
    }

    /// `cargo test --lib looking_at_a_big_word_index -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "a measurement"]
    async fn looking_at_a_big_word_index() {
        let dir = tempfile::tempdir().unwrap();
        let (db, file) = (library(dir.path()).await, dir.path().join("multizone.db"));
        // 200,000 passages of about 900 letters, each with a vector of 768 numbers.
        sqlx::raw_sql(
            "WITH RECURSIVE n(i) AS (SELECT 3001 UNION ALL SELECT i + 1 FROM n WHERE i < 200429), w(j) AS (SELECT 1 UNION ALL SELECT j + 1 FROM w WHERE j < 150)
             INSERT INTO kb_chunks (id, project_id, document_id, ordinal, text, embedding, created_at)
               SELECT lower(hex(randomblob(16))), 'p', 'd', i, 'common word' || i || (SELECT group_concat(' w' || (abs(random()) % 50000 + w.j % 3 + n.i % 3), '') FROM w), randomblob(3072), 0 FROM n;",
        ).execute(&db).await.unwrap();
        drop_words_copy(&db).await.unwrap();
        let time = |what: &'static str, from: std::time::Instant| println!("{what}: {:.0} ms", from.elapsed().as_secs_f64() * 1e3);
        let n: (i64, i64) = sqlx::query_as("SELECT COUNT(*), (SELECT COUNT(*) FROM kb_chunks_fts_docsize) FROM kb_chunks").fetch_one(&db).await.unwrap();
        println!("{n:?} passages, {} MB", std::fs::metadata(&file).unwrap().len() / 1_000_000);
        for _ in 0..2 {
            let t = std::time::Instant::now();
            crate::commands::settings::vacuum(&db, &file).await.unwrap();
            time("compact", t);
            for _ in 0..3 {
                let t = std::time::Instant::now();
                assert!(sqlx::query_scalar::<_, bool>(WORDS_FIT).fetch_one(&db).await.unwrap());
                time("the look", t);
            }
        }
        db.close().await;
        let db = crate::db::init(dir.path()).await.unwrap();
        let t = std::time::Instant::now();
        assert!(sqlx::query_scalar::<_, bool>(WORDS_FIT).fetch_one(&db).await.unwrap());
        time("the look, just opened", t);
        sqlx::query("DELETE FROM kb_chunks_fts_docsize WHERE id = 5").execute(&db).await.unwrap();
        let t = std::time::Instant::now();
        fit_words(&db).await.unwrap();
        time("built again", t);
        assert!(sqlx::query_scalar::<_, bool>(WORDS_FIT).fetch_one(&db).await.unwrap());
    }

    /// In a large library the move takes seconds. SQLite gives a waiting writer no place in a queue: it looks again every
    /// 0.1 s, so one that found the lock taken each time waited until the end, or was refused after ten seconds.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_message_is_saved_while_the_move_goes_on() {
        let dir = tempfile::tempdir().unwrap();
        let db = library(dir.path()).await;
        sqlx::raw_sql(WORDS_WITHOUT_COPY).execute(&db).await.unwrap();
        sqlx::raw_sql(
            "DROP TRIGGER kb_chunks_fts_ai;
             WITH RECURSIVE n(i) AS (SELECT 3001 UNION ALL SELECT i + 1 FROM n WHERE i < 40000),
             w(t) AS (SELECT group_concat('w' || value, ' ') FROM (WITH RECURSIVE k(value) AS (SELECT 1 UNION ALL SELECT value + 1 FROM k WHERE value < 600) SELECT value FROM k))
             INSERT INTO kb_chunks (id, project_id, document_id, ordinal, text, embedding, created_at) SELECT 'c' || i, 'p', 'd', i, 'common word' || i || ' ' || t, x'', 0 FROM n, w;",
        ).execute(&db).await.unwrap();
        let looks = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect_with(db.connect_options().as_ref().clone().busy_timeout(std::time::Duration::ZERO)).await.unwrap();
        let mover = tokio::spawn({ let db = db.clone(); async move { fill_words(&db).await } });
        let (mut refused, mut longest) = (0, 0);
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            let turn = sqlx::query("UPDATE projects SET updated_at = updated_at + 1").execute(&looks).await.is_ok();
            if mover.is_finished() {
                break;
            }
            refused = if turn { 0 } else { refused + 1 };
            longest = longest.max(refused);
        }
        mover.await.unwrap().unwrap();
        assert!(longest < 8, "refused {longest} times in a row");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_move_goes_on_after_a_busy_database_and_beside_compacting() {
        let dir = tempfile::tempdir().unwrap();
        let db = library(dir.path()).await;
        let file = dir.path().join("multizone.db");
        // Swapped, and then somebody else writes for longer than it waits.
        sqlx::raw_sql(WORDS_WITHOUT_COPY).execute(&db).await.unwrap();
        let hasty = sqlx::sqlite::SqlitePoolOptions::new().connect_with(sqlx::sqlite::SqliteConnectOptions::new().filename(&file).busy_timeout(std::time::Duration::from_millis(50))).await.unwrap();
        let busy = db.begin_with(crate::db::WRITE).await.unwrap();
        assert!(drop_words_copy(&hasty).await.is_err());
        busy.rollback().await.unwrap();
        drop_words_copy(&hasty).await.unwrap();
        sound(&db).await;

        // Compact pressed at any moment of the move.
        for ms in [0, 3, 10, 30] {
            sqlx::raw_sql(WORDS_WITHOUT_COPY).execute(&db).await.unwrap();
            let compact = async {
                tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
                crate::commands::settings::vacuum(&hasty, &file).await
            };
            let (moved, compacted) = tokio::join!(drop_words_copy(&hasty), compact);
            moved.unwrap();
            compacted.unwrap();
            sound(&db).await;
        }
    }
}

#[cfg(test)]
mod index_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// An embeddings endpoint whose vector width can change mid-test, as a
    /// local server swapping the model behind one name does.
    async fn embedder(width: Arc<AtomicUsize>) -> String {
        let app = axum::Router::new().route(
            "/embeddings",
            axum::routing::post(move |axum::Json(body): axum::Json<serde_json::Value>| {
                let w = width.load(Ordering::SeqCst);
                async move {
                    let n = body["input"].as_array().map_or(1, |a| a.len());
                    let data: Vec<_> = (0..n).map(|i| serde_json::json!({ "index": i, "embedding": vec![1.0f32; w] })).collect();
                    axum::Json(serde_json::json!({ "data": data }))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }

    async fn docs(db: &SqlitePool) -> Vec<String> {
        sqlx::query_scalar("SELECT path FROM kb_documents WHERE project_id = 'p' ORDER BY path").fetch_all(db).await.unwrap()
    }

    /// Save changes the model mid-run (what `apply_kb_config` does: drop the documents, set the model, clear
    /// the indexed time) without waiting for the run: the run stops rather than refill the index.
    #[tokio::test]
    async fn a_model_changed_mid_run_stops_the_run_and_leaves_the_index_to_redo() {
        let dir = tempfile::tempdir().unwrap();
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let (c, save_db) = (calls.clone(), db.clone());
        let app = axum::Router::new().route(
            "/embeddings",
            axum::routing::post(move |axum::Json(body): axum::Json<serde_json::Value>| {
                let (c, db) = (c.clone(), save_db.clone());
                async move {
                    if c.fetch_add(1, Ordering::SeqCst) == 3 {
                        sqlx::query("DELETE FROM kb_documents WHERE project_id = 'p'").execute(&db).await.unwrap();
                        sqlx::query("UPDATE projects SET kb_embedding_model = 'm2', kb_dimensions = NULL, kb_indexed_at = NULL WHERE id = 'p'").execute(&db).await.unwrap();
                    }
                    let n = body["input"].as_array().map_or(1, |a| a.len());
                    let data: Vec<_> = (0..n).map(|i| serde_json::json!({ "index": i, "embedding": vec![1.0f32; 4] })).collect();
                    axum::Json(serde_json::json!({ "data": data }))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        sqlx::query("INSERT INTO providers (id, name, base_url, created_at) VALUES ('e', 'e', ?1, 0)").bind(&base).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO projects (id, name, directory, kb_provider_id, kb_embedding_model, created_at, updated_at) VALUES ('p', 'p', ?1, 'e', 'm', 0, 0)")
            .bind(dir.path().to_string_lossy().to_string())
            .execute(&db)
            .await
            .unwrap();
        for i in 0..10 {
            std::fs::write(dir.path().join(format!("d{i}.md")), format!("Document {i}.")).unwrap();
        }
        let http = reqwest::Client::new();
        let err = index_project(&db, &http, "p").await.unwrap_err().to_string();
        assert!(err.contains("model changed"), "{err}");
        assert!(docs(&db).await.is_empty(), "nothing the old model embedded is left");
        let at: Option<i64> = sqlx::query_scalar("SELECT kb_indexed_at FROM projects WHERE id = 'p'").fetch_one(&db).await.unwrap();
        assert_eq!(at, None, "still reads as needing an index");
        let s = index_project(&db, &http, "p").await.unwrap();
        assert_eq!((s.indexed, docs(&db).await.len()), (10, 10), "the next run indexes everything with the new model");
    }

    #[test]
    fn text_is_read_by_its_byte_order_mark_or_as_windows_1252() {
        let dir = tempfile::tempdir().unwrap();
        let f = |n: &str, b: &[u8]| {
            std::fs::write(dir.path().join(n), b).unwrap();
            read_document_text(&dir.path().join(n))
        };
        let mut utf16 = vec![0xff, 0xfe];
        utf16.extend("café notes".encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(f("u16.txt", &utf16).as_deref(), Some("café notes"), "UTF-16 with a mark is text, not binary");
        let mut utf16be = vec![0xfe, 0xff];
        utf16be.extend("tides".encode_utf16().flat_map(u16::to_be_bytes));
        assert_eq!(f("u16be.txt", &utf16be).as_deref(), Some("tides"));
        assert_eq!(f("bom.md", b"\xef\xbb\xbf# Notes").as_deref(), Some("# Notes"), "the mark is not part of the text");
        assert_eq!(f("win.txt", b"\x93quoted\x94 caf\xe9").as_deref(), Some("\u{201c}quoted\u{201d} café"));
        assert_eq!(f("bin.txt", b"text\0\x01"), None);
    }

    /// A one-page PDF showing `text`, padded with `pad` bytes of an unused stream (a font, say).
    fn pdf_with_text(text: &str, pad: usize) -> Vec<u8> {
        let content = format!("BT /F1 9 Tf 40 800 Td ({text}) Tj ET");
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [4 0 R] /Count 1 >>".to_string(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 3 0 R >> >> /Contents 5 0 R >>".to_string(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            format!("<< /Length {pad} >>\nstream\n{}\nendstream", " ".repeat(pad)),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
        for o in offsets {
            out.extend(format!("{o:010} 00000 n \n").bytes());
        }
        out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).bytes());
        out
    }

    #[tokio::test]
    async fn the_index_reads_latin1_skips_binary_prunes_emptied_files_and_follows_a_model_swap() {
        let dir = tempfile::tempdir().unwrap();
        let width = Arc::new(AtomicUsize::new(4));
        let base = embedder(width.clone()).await;
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO providers (id, name, base_url, created_at) VALUES ('e', 'e', ?1, 0)").bind(&base).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO projects (id, name, directory, kb_provider_id, kb_embedding_model, created_at, updated_at) VALUES ('p', 'p', ?1, 'e', 'm', 0, 0)")
            .bind(dir.path().to_string_lossy().to_string())
            .execute(&db)
            .await
            .unwrap();
        let http = reqwest::Client::new();
        let f = |n: &str| dir.path().join(n);
        std::fs::write(f("a.md"), "The zeolite catalyst.").unwrap();
        std::fs::write(f("b.txt"), b"cr\xe8me br\xfbl\xe9e").unwrap();
        std::fs::write(f("c.md"), b"looks like text\0\x01\x02").unwrap();

        std::fs::write(f("scan.pdf"), "%PDF-1.4 no text here").unwrap();
        std::fs::File::create(f("huge.pdf")).unwrap().set_len(MAX_PDF_BYTES + 1).unwrap();
        // Over 2 MB of bytes but little text: indexed. Over 2 MB of text: refused.
        std::fs::write(f("fonts.pdf"), pdf_with_text("tides", 2_100_000)).unwrap();
        std::fs::write(f("book.pdf"), pdf_with_text(&"x".repeat(2_100_000), 0)).unwrap();
        std::fs::write(f("huge.md"), vec![b'x'; MAX_FILE_BYTES as usize + 1]).unwrap();

        let s = index_project(&db, &http, "p").await.unwrap();
        assert_eq!(docs(&db).await, ["a.md", "b.txt", "fonts.pdf"], "Latin-1 is read, a NUL byte means binary");
        assert_eq!(s.failed, 3, "a PDF with no text, too much text or too big is reported, the binary or huge .md is not: {:?}", s.errors);
        assert!(s.errors.iter().any(|e| e.starts_with("scan.pdf: no text could be read")), "{:?}", s.errors);
        assert!(s.errors.iter().any(|e| e.starts_with("huge.pdf: too large to index (50.0 MB; the limit is 50 MB)")), "{:?}", s.errors);
        assert!(s.errors.iter().any(|e| e.starts_with("book.pdf: too much text to index (2.1 MB of text; the limit is 2 MB)")), "{:?}", s.errors);
        for n in ["scan.pdf", "huge.pdf", "book.pdf", "fonts.pdf"] {
            std::fs::remove_file(f(n)).unwrap();
        }
        index_project(&db, &http, "p").await.unwrap();
        let latin: String = sqlx::query_scalar("SELECT text FROM kb_chunks c JOIN kb_documents d ON d.id = c.document_id WHERE d.path = 'b.txt'").fetch_one(&db).await.unwrap();
        assert_eq!(latin, "crème brûlée");

        std::fs::write(f("a.md"), "").unwrap();
        let s = index_project(&db, &http, "p").await.unwrap();
        assert_eq!((s.removed, docs(&db).await), (1, vec!["b.txt".to_string()]), "an emptied file leaves the index");
        let fts: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM kb_chunks_fts WHERE kb_chunks_fts MATCH 'zeolite'").fetch_one(&db).await.unwrap();
        assert_eq!(fts, 0, "and its keyword entry with it");

        // The model behind the name now answers 8 wide: everything is re-embedded, not just what changed.
        width.store(8, Ordering::SeqCst);
        std::fs::write(f("d.md"), "Delta.").unwrap();
        let s = index_project(&db, &http, "p").await.unwrap();
        assert_eq!((s.indexed, s.dimensions), (2, Some(8)));
        let widths: Vec<i64> = sqlx::query_scalar("SELECT DISTINCT length(embedding) / 4 FROM kb_chunks").fetch_all(&db).await.unwrap();
        assert_eq!(widths, [8]);

        // A query in another space is refused with a reason, not ranked at zero.
        width.store(16, Ordering::SeqCst);
        let e = search(&db, &http, "p", "delta", 3).await.unwrap_err().to_string();
        assert!(e.contains("re-index"), "{e}");
    }

    /// Each try at a server that can't be reached waits for the connection, up to 10 seconds.
    #[tokio::test]
    async fn a_server_that_cannot_be_reached_is_tried_once_a_run() {
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        struct Down;
        impl reqwest::dns::Resolve for Down {
            fn resolve(&self, _: reqwest::dns::Name) -> reqwest::dns::Resolving {
                ASKED.fetch_add(1, Ordering::SeqCst);
                Box::pin(async { Err::<reqwest::dns::Addrs, _>("no such computer".into()) })
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO providers (id, name, base_url, created_at) VALUES ('e', 'e', 'http://embedder.invalid/v1', 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO projects (id, name, directory, kb_provider_id, kb_embedding_model, created_at, updated_at) VALUES ('p', 'p', ?1, 'e', 'm', 0, 0)")
            .bind(dir.path().to_string_lossy().to_string()).execute(&db).await.unwrap();
        for n in ["a.md", "b.md", "c.md"] {
            std::fs::write(dir.path().join(n), format!("Words of {n}.")).unwrap();
        }
        let http = reqwest::Client::builder().dns_resolver(Arc::new(Down)).build().unwrap();
        for run in 1..=2 {
            let s = index_project(&db, &http, "p").await.unwrap();
            assert_eq!((s.indexed, s.failed, s.errors.len()), (3, 3, 3), "kept for search by words, each one said: {:?}", s.errors);
            assert_eq!(ASKED.load(Ordering::SeqCst), run, "once a run, and again the next");
        }
    }

    /// pdf-extract panics on PDFs it doesn't understand: the run names the file and reads the rest.
    #[tokio::test]
    async fn a_pdf_the_reader_chokes_on_is_named_and_the_rest_is_still_indexed() {
        let dir = tempfile::tempdir().unwrap();
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO projects (id, name, directory, created_at, updated_at) VALUES ('p', 'p', ?1, 0, 0)")
            .bind(dir.path().to_string_lossy().to_string()).execute(&db).await.unwrap();
        let bad = String::from_utf8(pdf_with_text("tides", 0)).unwrap().replace("/BaseFont /Helvetica", "/Encoding /Nonsense ");
        std::fs::write(dir.path().join("odd.pdf"), bad).unwrap();
        std::fs::write(dir.path().join("a.md"), "Alpha.").unwrap();
        let http = reqwest::Client::new();
        let s = index_project(&db, &http, "p").await.unwrap();
        assert_eq!((s.indexed, s.failed), (1, 1), "{:?}", s.errors);
        assert!(s.errors[0].starts_with("odd.pdf: no text could be read"), "{:?}", s.errors);
    }

    #[tokio::test]
    async fn a_changed_file_does_not_answer_with_its_old_text_when_embedding_fails() {
        let dir = tempfile::tempdir().unwrap();
        let base = embedder(Arc::new(AtomicUsize::new(4))).await;
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO providers (id, name, base_url, created_at) VALUES ('e', 'e', ?1, 0)").bind(&base).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO projects (id, name, directory, kb_provider_id, kb_embedding_model, created_at, updated_at) VALUES ('p', 'p', ?1, 'e', 'm', 0, 0)")
            .bind(dir.path().to_string_lossy().to_string()).execute(&db).await.unwrap();
        let http = reqwest::Client::new();
        std::fs::write(dir.path().join("a.md"), "The exam is on Monday.").unwrap();
        index_project(&db, &http, "p").await.unwrap();
        // The embedding server is gone when the file changes.
        sqlx::query("UPDATE providers SET base_url = 'http://127.0.0.1:1'").execute(&db).await.unwrap();
        std::fs::write(dir.path().join("a.md"), "The exam is on Friday.").unwrap();
        let s = index_project(&db, &http, "p").await.unwrap();
        assert_eq!(s.failed, 1);
        let texts: Vec<String> = sqlx::query_scalar("SELECT text FROM kb_chunks").fetch_all(&db).await.unwrap();
        assert_eq!(texts, ["The exam is on Friday."]);
        // Back again: it gets its vectors, though its text hasn't changed since.
        sqlx::query("UPDATE providers SET base_url = ?1").bind(&base).execute(&db).await.unwrap();
        assert_eq!(index_project(&db, &http, "p").await.unwrap().indexed, 1);
        let width: i64 = sqlx::query_scalar("SELECT length(embedding) / 4 FROM kb_chunks").fetch_one(&db).await.unwrap();
        assert_eq!(width, 4);
    }

    /// A project `p` over a fresh folder, embedded by the server at `base`.
    async fn embedded_project(base: &str) -> (SqlitePool, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO providers (id, name, base_url, created_at) VALUES ('e', 'e', ?1, 0)").bind(base).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO projects (id, name, directory, kb_provider_id, kb_embedding_model, created_at, updated_at) VALUES ('p', 'p', ?1, 'e', 'm', 0, 0)")
            .bind(dir.path().to_string_lossy().to_string()).execute(&db).await.unwrap();
        (db, dir)
    }

    #[tokio::test]
    async fn a_new_file_that_could_not_be_embedded_is_found_by_words_and_tried_again() {
        let (db, dir) = embedded_project("http://127.0.0.1:1").await;
        let http = reqwest::Client::new();
        std::fs::write(dir.path().join("a.md"), "The zeolite catalyst.").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let s = index_project(&db, &http, "p").await.unwrap();
        assert_eq!((s.failed, docs(&db).await), (1, vec!["a.md".to_string()]), "and it is still said to have failed");
        assert!(stale(&db, "p", dir.path()).await.unwrap(), "the next start tries again, though no file changed");
        let base = embedder(Arc::new(AtomicUsize::new(4))).await;
        sqlx::query("UPDATE providers SET base_url = ?1").bind(&base).execute(&db).await.unwrap();
        index_project(&db, &http, "p").await.unwrap();
        assert!(!stale(&db, "p", dir.path()).await.unwrap());
    }

    #[tokio::test]
    async fn a_file_saved_while_the_index_runs_is_not_taken_for_read() {
        // The embedding server saves the file again while it holds the old words.
        let file = Arc::new(std::sync::Mutex::new(PathBuf::new()));
        let at = file.clone();
        let app = axum::Router::new().route("/embeddings", axum::routing::post(move || async move {
            std::fs::write(&*at.lock().unwrap(), "Friday.").unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            axum::Json(serde_json::json!({ "data": [{ "index": 0, "embedding": [1.0] }] }))
        }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let (db, dir) = embedded_project(&base).await;
        *file.lock().unwrap() = dir.path().join("a.md");
        std::fs::write(dir.path().join("a.md"), "Monday.").unwrap();
        index_project(&db, &reqwest::Client::new(), "p").await.unwrap();
        assert!(stale(&db, "p", dir.path()).await.unwrap(), "the index holds Monday, the file says Friday");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_file_another_program_holds_keeps_its_last_text() {
        use std::os::windows::fs::OpenOptionsExt;
        let (db, dir) = embedded_project(&embedder(Arc::new(AtomicUsize::new(4))).await).await;
        let (http, path) = (reqwest::Client::new(), dir.path().join("a.md"));
        std::fs::write(&path, "The exam is on Monday.").unwrap();
        index_project(&db, &http, "p").await.unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
        let s = index_project(&db, &http, "p").await.unwrap();
        assert_eq!((s.removed, s.failed, docs(&db).await), (0, 1, vec!["a.md".to_string()]));
        drop(held);
        assert!(stale(&db, "p", dir.path()).await.unwrap(), "read again at the next start");
    }

    #[tokio::test]
    async fn a_pdf_untouched_since_it_was_read_is_not_read_again() {
        let base = embedder(Arc::new(AtomicUsize::new(4))).await;
        let (db, dir) = embedded_project(&base).await;
        let http = reqwest::Client::new();
        let path = dir.path().join("book.pdf");
        let pdf = pdf_with_text("tides", 10);
        std::fs::write(&path, &pdf).unwrap();
        let then = std::fs::metadata(&path).unwrap().modified().unwrap();
        index_project(&db, &http, "p").await.unwrap();
        // Same size and time, but nothing a reader could read: a run that opened it would say so.
        std::fs::write(&path, vec![b'x'; pdf.len()]).unwrap();
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(then).unwrap();
        let s = index_project(&db, &http, "p").await.unwrap();
        assert_eq!((s.unchanged, s.failed), (1, 0), "{:?}", s.errors);
        std::fs::write(&path, pdf_with_text("moons", 10)).unwrap();
        assert_eq!(index_project(&db, &http, "p").await.unwrap().indexed, 1, "a changed one is");
    }

    #[tokio::test]
    async fn a_server_that_takes_the_call_and_never_answers_does_not_hold_the_index_for_good() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (db, dir) = embedded_project(&format!("http://{}", l.local_addr().unwrap())).await;
        std::fs::write(dir.path().join("a.md"), "Alpha.").unwrap();
        // Index runs take turns across the whole process, so this one also waits for other tests'. One held for good never ends.
        let run = tokio::time::timeout(std::time::Duration::from_secs(180), async { index_project(&db, &reqwest::Client::new(), "p").await }).await;
        assert_eq!(run.expect("the run ends").unwrap().failed, 1);
    }

    #[tokio::test]
    async fn a_folder_changed_while_nothing_watched_reads_as_stale() {
        let dir = tempfile::tempdir().unwrap();
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO projects (id, name, directory, created_at, updated_at) VALUES ('p', 'p', ?1, 0, 0)")
            .bind(dir.path().to_string_lossy().to_string()).execute(&db).await.unwrap();
        let http = reqwest::Client::new();
        let tick = || std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(dir.path().join("a.md"), "Alpha.").unwrap();
        std::fs::write(dir.path().join("b.md"), "Beta.").unwrap();
        tick();
        index_project(&db, &http, "p").await.unwrap();
        assert!(!stale(&db, "p", dir.path()).await.unwrap());
        // A document taken out of the index by hand stays out: its file hasn't changed.
        let b: String = sqlx::query_scalar("SELECT id FROM kb_documents WHERE path = 'b.md'").fetch_one(&db).await.unwrap();
        assert!(leave_out(&db, &b).await.unwrap() && !leave_out(&db, &b).await.unwrap());
        assert!(!stale(&db, "p", dir.path()).await.unwrap());
        // Nor does a later run bring it back, changed or not; only asking for it does.
        std::fs::write(dir.path().join("b.md"), "Beta changed.").unwrap();
        index_project(&db, &http, "p").await.unwrap();
        let chunks = || async { sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM kb_chunks WHERE document_id = ?1").bind(&b).fetch_one(&db).await.unwrap() };
        assert_eq!(chunks().await, 0, "taken out stays out");
        let_back(&db, "p", None).await.unwrap();
        assert_eq!(index_project(&db, &http, "p").await.unwrap().indexed, 1, "read again");
        tick();
        std::fs::write(dir.path().join("a.md"), "Changed.").unwrap();
        assert!(stale(&db, "p", dir.path()).await.unwrap(), "edited");
        index_project(&db, &http, "p").await.unwrap();
        std::fs::remove_file(dir.path().join("a.md")).unwrap();
        assert!(stale(&db, "p", dir.path()).await.unwrap(), "deleted");
    }

    #[tokio::test]
    async fn a_finished_or_failed_run_no_longer_reads_as_indexing() {
        // Its own project id: INDEXING is process-wide and other tests index "p" in parallel.
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let http = reqwest::Client::new();
        assert!(index_project(&db, &http, "indexing-guard").await.is_err());
        assert!(!is_indexing("indexing-guard"));
    }

    #[tokio::test]
    async fn two_index_runs_at_once_both_finish_and_index_each_file_once() {
        let dir = tempfile::tempdir().unwrap();
        let base = embedder(Arc::new(AtomicUsize::new(4))).await;
        // A file database with several connections, as the app has: in memory there is no race.
        let opts = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(dir.path().join("t.db"))
            .create_if_missing(true)
            .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
            .busy_timeout(std::time::Duration::from_secs(10))
            .foreign_keys(true);
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(8).connect_with(opts).await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let files = dir.path().join("kb");
        std::fs::create_dir(&files).unwrap();
        for i in 0..30 {
            std::fs::write(files.join(format!("d{i}.md")), format!("Document {i}.")).unwrap();
        }
        sqlx::query("INSERT INTO providers (id, name, base_url, created_at) VALUES ('e', 'e', ?1, 0)").bind(&base).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO projects (id, name, directory, kb_provider_id, kb_embedding_model, created_at, updated_at) VALUES ('p', 'p', ?1, 'e', 'm', 0, 0)")
            .bind(files.to_string_lossy().to_string())
            .execute(&db)
            .await
            .unwrap();
        let http = reqwest::Client::new();
        let (a, b) = tokio::join!(index_project(&db, &http, "p"), index_project(&db, &http, "p"));
        let (a, b) = (a.unwrap(), b.unwrap());
        assert_eq!(a.indexed + b.indexed, 30, "each file embedded once");
        let chunks: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM kb_chunks").fetch_one(&db).await.unwrap();
        assert_eq!((docs(&db).await.len(), chunks), (30, 30));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_sources_are_named() {
        assert!(check_readable("notes.MD").is_ok() && check_readable("a.pdf").is_ok());
        let e = check_readable("blob.bin").unwrap_err();
        assert!(e.starts_with("blob.bin") && e.contains("pdf, md"), "{e}");
        assert!(check_readable("Makefile").is_err());
    }

    #[test]
    fn the_walk_leaves_out_gitignored_skipped_and_hidden_files() {
        let tmp = tempfile::tempdir().unwrap();
        // The root itself inside a dot-folder is still walked.
        let root = tmp.path().join(".notes");
        for (rel, body) in [
            (".gitignore", "generated/\n*.log.md\n"),
            ("keep.md", "x"),
            ("sub/also.md", "x"),
            ("generated/out.md", "x"),
            ("run.log.md", "x"),
            ("node_modules/pkg.md", "x"),
            (".hidden.md", "x"),
            (".private/secret.md", "x"),
        ] {
            let p = root.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, body).unwrap();
        }
        let mut got: Vec<String> = collect_files(&root)
            .iter()
            .map(|p| p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"))
            .collect();
        got.sort();
        assert_eq!(got, ["keep.md", "sub/also.md"]);
    }

    #[test]
    fn an_ignore_file_above_the_knowledge_base_does_not_empty_it() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join(".gitignore"), "*\n").unwrap();
        let root = tmp.path().join("kb");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("a.md"), "x").unwrap();
        std::fs::write(root.join("sub/b.md"), "x").unwrap();
        std::fs::write(root.join(".gitignore"), "sub/\n").unwrap();
        let got: Vec<PathBuf> = collect_files(&root);
        assert_eq!(got, [root.join("a.md")], "the KB's own .gitignore still applies");
    }
}
