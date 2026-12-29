//! The workspace panel's file explorer (0.17.9).
//!
//! The right-hand panel shows the directory the chat's file tools are scoped
//! to — the project directory, or the app's default — as a tree the user can
//! open folder by folder. Listing is on demand per directory rather than a
//! whole-tree walk: a project with `node_modules` in it is not something to
//! read in one go.

use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{new_debouncer, DebounceEventResult, Debouncer};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};

use crate::error::{AppError, AppResult};
use crate::grants::{ChatPath, PathContext, PathStat};
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    /// Bytes, for files; `None` for directories.
    pub size: Option<u64>,
    /// Unix milliseconds of the last write, when the filesystem says.
    pub modified_ms: Option<u64>,
}

/// The directory the chat's file tools resolve paths against, if it has one. `""`: it was the chat's own copy of a
/// project (a goal's, a competition's), cleared away since, so there is nothing to list or watch.
#[tauri::command(root = "crate")]
pub async fn chat_working_dir(
    state: State<'_, AppState>,
    chat_id: String,
) -> AppResult<Option<String>> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    if crate::checkpoints::gone_copy(&state.db, &chat_id).await?.is_some() {
        return Ok(Some(String::new()));
    }
    crate::commands::messages::resolve_working_dir(&state.db, &chat_id).await
}

// ─── Paths handed to a chat (0.19.3) — see `grants` ───────────────────────────────

fn paths_changed(app: &AppHandle, chat_id: &str) {
    let _ = app.emit("chat-paths-changed", serde_json::json!({ "chatId": chat_id }));
}

/// Give the chat (and every agent under it) a folder or file. Takes effect from
/// the chat's next turn.
#[tauri::command(root = "crate")]
pub async fn grant_chat_path(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
    path: String,
    source: Option<String>,
) -> AppResult<ChatPath> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let out = crate::grants::grant(&state.db, &chat_id, &path, source.as_deref().unwrap_or("picker")).await?;
    paths_changed(&app, &chat_id);
    Ok(out)
}

#[tauri::command(root = "crate")]
pub async fn revoke_chat_path(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
    path: String,
) -> AppResult<bool> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let out = crate::grants::revoke(&state.db, &chat_id, &path).await?;
    paths_changed(&app, &chat_id);
    Ok(out)
}

/// Folders handed to chats lately, newest first, for the Home screen.
#[tauri::command(root = "crate")]
pub async fn recent_folders(state: State<'_, AppState>, limit: Option<usize>) -> AppResult<Vec<String>> {
    crate::grants::recent_folders(&state.db, limit.unwrap_or(6).clamp(1, 50)).await
}

/// Everything the chat may reach beyond its working directory, inherited
/// grants included and marked.
#[tauri::command(root = "crate")]
pub async fn list_chat_paths(state: State<'_, AppState>, chat_id: String) -> AppResult<Vec<ChatPath>> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    crate::grants::list(&state.db, &chat_id).await
}

/// Whether a pasted path exists, and is a folder. Metadata only.
#[tauri::command(root = "crate")]
pub async fn stat_path(path: String) -> AppResult<PathStat> {
    off_runtime(move || Ok(crate::grants::stat(&path))).await
}

/// Run filesystem work on the blocking pool. An `open` can wait indefinitely —
/// a network share, or macOS holding it behind a privacy prompt nobody has
/// answered — and on an async worker that stalls every other request queued
/// behind it, the HTTP API's accept loop included.
async fn off_runtime<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| AppError::Other(format!("filesystem task failed: {e}")))?
}

/// Which project, if any, a path belongs to — for opening a chat in it.
#[tauri::command(root = "crate")]
pub async fn path_context(state: State<'_, AppState>, path: String) -> AppResult<PathContext> {
    crate::grants::path_context(&state.db, &path).await
}

/// One directory's children, folders first, each group by name. Hidden
/// entries are included — a `.env` is exactly the kind of file worth seeing
/// beside a project — but the reader decides what to open.
#[tauri::command(root = "crate")]
pub async fn list_dir(path: String) -> AppResult<Vec<DirEntry>> {
    // Bounded: a guarded folder (Downloads) can sit on a macOS prompt. The panel retries.
    let dir = PathBuf::from(&path);
    if !crate::util::folder_read::probe(&dir).await {
        return Err(AppError::Other(format!("{WAITING} {}", dir.display())));
    }
    off_runtime(move || list_dir_now(path)).await
}

/// The start of `list_dir`'s error while a folder can't be read yet; the Files panel matches it.
pub const WAITING: &str = "Waiting for macOS permission to read";

fn list_dir_now(path: String) -> AppResult<Vec<DirEntry>> {
    let dir = Path::new(&path);
    if !dir.exists() {
        // A 404, so the Files pane can say the folder is gone rather than show this raw.
        return Err(AppError::NotFound(format!("folder {path}")));
    }
    if !dir.is_dir() {
        return Err(AppError::Invalid(format!("{path} isn't a folder")));
    }
    let mut out = Vec::new();
    let read = std::fs::read_dir(dir).map_err(|e| AppError::Other(format!("{path}: {e}")))?;
    for entry in read.flatten() {
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };
        let modified_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64);
        out.push(DirEntry {
            name: entry.file_name().to_string_lossy().into_owned(),
            path: entry.path().to_string_lossy().into_owned(),
            is_dir: meta.is_dir(),
            size: if meta.is_dir() { None } else { Some(meta.len()) },
            modified_ms,
        });
    }
    out.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(out)
}

// ─── Watching the explorer's root, so the tree follows the disk ───────────────────

/// Folders whose churn the tree never needs to hear about: a build or an
/// install rewrites thousands of files in them. The folder itself appearing is
/// still reported; only what happens inside it is not.
const QUIET_DIRS: &[&str] = &[".git", "node_modules", "target", "dist", "__pycache__", ".venv"];

/// A panel that has not asked again for this long is gone (its tab closed, or its device left).
/// Over two beats of a throttled background tab (FilesPanel asks every 30 s).
const PANEL_LEASE: Duration = Duration::from_secs(150);

/// Who is watching what: one watch per folder, however many Files panels (this window's, a
/// browser tab's, a phone's) show it, and none once no panel does.
struct Leases<W> {
    panels: BTreeMap<String, (PathBuf, Instant)>,
    watches: BTreeMap<PathBuf, W>,
    sweeping: bool,
}

impl<W> Leases<W> {
    const fn new() -> Self {
        Leases { panels: BTreeMap::new(), watches: BTreeMap::new(), sweeping: false }
    }

    /// Point `panel` at `root` (`None`: it closed). A folder that can't be watched changes nothing.
    fn set(&mut self, panel: &str, root: Option<PathBuf>, now: Instant, watch: impl FnOnce(&Path) -> AppResult<W>) -> AppResult<()> {
        match root {
            Some(root) => {
                if !self.watches.contains_key(&root) {
                    let w = watch(&root)?;
                    self.watches.insert(root.clone(), w);
                }
                self.panels.insert(panel.to_string(), (root, now));
            }
            None => {
                self.panels.remove(panel);
            }
        }
        self.sweep(now);
        Ok(())
    }

    fn sweep(&mut self, now: Instant) {
        self.panels.retain(|_, (_, seen)| now.duration_since(*seen) < PANEL_LEASE);
        let panels = &self.panels;
        self.watches.retain(|root, _| panels.values().any(|(r, _)| r == root));
    }
}

static EXPLORER: std::sync::Mutex<Leases<Debouncer<RecommendedWatcher>>> = std::sync::Mutex::new(Leases::new());

/// The folders whose listing changed, for a batch of changed paths: each
/// path's parent, deduped, skipping any inside a quiet folder below `root`.
fn changed_dirs(root: &Path, paths: impl IntoIterator<Item = PathBuf>) -> Vec<String> {
    let mut out = BTreeSet::new();
    for p in paths {
        let Some(dir) = p.parent() else { continue };
        let Ok(rel) = dir.strip_prefix(root) else { continue };
        if rel.components().any(|c| QUIET_DIRS.contains(&c.as_os_str().to_string_lossy().as_ref())) {
            continue;
        }
        out.insert(dir.to_string_lossy().into_owned());
    }
    out.into_iter().collect()
}

/// Watch a Files panel's root recursively and emit `files-changed` with the
/// folders whose listing changed. `panel` is the caller's own id; `None` for
/// the root drops it. A panel asks again every 30 s while it is open.
///
/// Sync on purpose: sync commands run in the order they arrive, so the stop a
/// closing tree sends cannot land before the watch it started.
#[tauri::command(root = "crate")]
pub fn watch_dir(app: AppHandle, id: String, root: Option<String>) -> AppResult<()> {
    let root = root.map(PathBuf::from);
    if let Some(r) = root.as_ref().filter(|r| !r.is_dir()) {
        return Err(AppError::Invalid(format!("{} isn't a folder", r.display())));
    }
    let mut leases = EXPLORER.lock().unwrap();
    leases.set(&id, root, Instant::now(), |root| watch(app, root))?;
    // A tab that closes says nothing, so something has to notice its lease running out.
    if !leases.sweeping && !leases.panels.is_empty() {
        leases.sweeping = true;
        std::thread::spawn(|| loop {
            std::thread::sleep(PANEL_LEASE / 2);
            let mut leases = EXPLORER.lock().unwrap();
            leases.sweep(Instant::now());
            if leases.panels.is_empty() {
                leases.sweeping = false;
                break;
            }
        });
    }
    Ok(())
}

fn watch(app: AppHandle, root: &Path) -> AppResult<Debouncer<RecommendedWatcher>> {
    let base = root.to_path_buf();
    let mut debouncer = new_debouncer(Duration::from_millis(300), move |res: DebounceEventResult| {
        let Ok(events) = res else { return };
        let dirs = changed_dirs(&base, events.into_iter().map(|e| e.path));
        if !dirs.is_empty() {
            let _ = app.emit("files-changed", serde_json::json!({ "dirs": dirs }));
        }
    })
    .map_err(|e| AppError::Other(format!("watching {}: {e}", root.display())))?;
    debouncer
        .watcher()
        .watch(root, RecursiveMode::Recursive)
        .map_err(|e| AppError::Other(format!("watching {}: {e}", root.display())))?;
    Ok(debouncer)
}

/// What the panel's viewer gets for a file (0.17.9).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileText {
    pub path: String,
    pub name: String,
    pub size: u64,
    /// The file as text. Always filled, even when `binary` — the viewer offers
    /// "open as text anyway" for a file whose bytes were misjudged, and it
    /// needs something to show.
    pub content: String,
    /// True when the bytes do not decode as text. Advisory: it picks the
    /// viewer's default, it does not forbid the editor.
    pub binary: bool,
    pub modified_ms: Option<u64>,
    /// What its first bytes say it is written in ([`MARKS`]); `None` is plain UTF-8, or an encoding the editor can't write.
    pub encoding: Option<&'static str>,
}

/// The encodings a file says it is in with its first bytes, and those bytes.
const MARKS: [(&str, &[u8]); 3] = [("utf-16le", &[0xFF, 0xFE]), ("utf-16be", &[0xFE, 0xFF]), ("utf-8-bom", &[0xEF, 0xBB, 0xBF])];

fn encoding_of(bytes: &[u8]) -> Option<&'static str> {
    MARKS.iter().find(|(_, mark)| bytes.starts_with(mark)).map(|(name, _)| *name)
}

/// The largest file the viewer will load. The editor is for the files an agent
/// writes — reports, scripts, notes — not for a database dump.
const MAX_VIEW_BYTES: u64 = 4 * 1024 * 1024;

/// A file's bytes as text, and whether calling it text is a stretch.
///
/// The old rule was "a NUL in the first 8 KB means binary", which is a fine
/// rule for a UTF-8 world and wrong for the files Windows actually writes: a
/// `.ini`, a PowerShell profile or anything saved from Notepad as "Unicode" is
/// UTF-16, which is half NUL bytes by construction. Those were refused as
/// binary — a text file the app simply did not recognise, which is the one
/// case a text viewer must not get wrong.
///
/// So the BOM is read first, and only bytes that decode as nothing at all are
/// called binary. Text without a BOM is still decoded lossily rather than
/// strictly, because a latin-1 log with one stray byte in it is a file to read,
/// not a file to refuse.
fn decode_text(bytes: &[u8]) -> (String, bool) {
    // UTF-16, either way round. `chunks_exact` drops a trailing odd byte,
    // which is a truncated file, not a reason to fail.
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> =
            rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return (String::from_utf16_lossy(&units), false);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> =
            rest.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        return (String::from_utf16_lossy(&units), false);
    }
    let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let binary = body.iter().take(8192).any(|b| *b == 0);
    (String::from_utf8_lossy(body).into_owned(), binary)
}

/// One file's text, for the workspace viewer and editor.
#[tauri::command(root = "crate")]
pub async fn read_workspace_file(path: String) -> AppResult<FileText> {
    let p = Path::new(&path);
    let meta = tokio::fs::metadata(p)
        .await
        .map_err(|e| AppError::Other(format!("{path}: {e}")))?;
    if !meta.is_file() {
        return Err(AppError::Invalid(format!("{path} is not a file")));
    }
    if meta.len() > MAX_VIEW_BYTES {
        return Err(AppError::Other(format!(
            "{path} is {} MB; the viewer opens files up to {} MB",
            meta.len() / 1024 / 1024,
            MAX_VIEW_BYTES / 1024 / 1024
        )));
    }
    let bytes = tokio::fs::read(p)
        .await
        .map_err(|e| AppError::Other(format!("{path}: {e}")))?;
    let (content, binary) = decode_text(&bytes);
    Ok(FileText {
        name: p.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default(),
        path,
        size: meta.len(),
        content,
        binary,
        modified_ms: saved_at(&meta),
        encoding: encoding_of(&bytes),
    })
}

/// The largest picture or PDF sent whole to a page on another device.
const MAX_SENT_BYTES: u64 = 25 * 1024 * 1024;

/// A picture or PDF as a data URL, for a page on another device: it has no `mzfile` links to load one by.
pub async fn read_file_data(path: &str) -> AppResult<String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let p = Path::new(path);
    let mime = crate::preview::content_type(p);
    if !mime.starts_with("image/") && mime != "application/pdf" {
        return Err(AppError::Invalid(format!("{path} is not a picture or a PDF")));
    }
    let meta = tokio::fs::metadata(p).await.map_err(|e| AppError::Other(format!("{path}: {e}")))?;
    if !meta.is_file() {
        return Err(AppError::Invalid(format!("{path} is not a file")));
    }
    if meta.len() > MAX_SENT_BYTES {
        return Err(AppError::Invalid(format!("It is {} MB. Up to {} MB opens on another device.", meta.len() / 1024 / 1024, MAX_SENT_BYTES / 1024 / 1024)));
    }
    let bytes = tokio::fs::read(p).await.map_err(|e| AppError::Other(format!("{path}: {e}")))?;
    Ok(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
}

fn saved_at(meta: &std::fs::Metadata) -> Option<u64> {
    let since = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(since.as_millis() as u64)
}

/// `content` as the bytes of a file that held `was`: its encoding, byte-order mark and line ends (a text box only knows
/// "\n"). None when `was` is not text that can be read whole: the viewer shows stand-ins for the rest, and a save would
/// put those in the file.
fn encode_as(was: &[u8], content: &str) -> Option<Vec<u8>> {
    let encode = |text: &str| -> Vec<u8> {
        if was.starts_with(&[0xFF, 0xFE]) {
            [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect()
        } else if was.starts_with(&[0xFE, 0xFF]) {
            [0xFE, 0xFF].into_iter().chain(text.encode_utf16().flat_map(u16::to_be_bytes)).collect()
        } else if was.starts_with(&[0xEF, 0xBB, 0xBF]) {
            [0xEF, 0xBB, 0xBF].into_iter().chain(text.bytes()).collect()
        } else {
            text.as_bytes().to_vec()
        }
    };
    let (shown, _) = decode_text(was);
    if encode(&shown) != was {
        return None;
    }
    let windows = shown.matches("\r\n").count() * 2 > shown.matches('\n').count();
    Some(if windows { encode(&content.replace("\r\n", "\n").replace('\n', "\r\n")) } else { encode(content) })
}

/// Save the editor's text back over the file. The file must already exist —
/// the editor edits what the tree shows; creating files is the agent's job —
/// and it is written whole, the way a text editor does. `modified_ms` is the
/// file's time as it was read: one changed since is a conflict, not written over.
#[tauri::command(root = "crate")]
pub async fn write_workspace_file(path: String, content: String, modified_ms: Option<u64>) -> AppResult<FileText> {
    let p = Path::new(&path);
    if !p.is_file() {
        return Err(AppError::Invalid(format!("{path} is not an existing file")));
    }
    // The lock agents' edits take: one of theirs between the check below and the write would be lost.
    let _lease = crate::tools::filesystem::lease(&[p.to_path_buf()]).await;
    // By name: digits in a path (an error code, to `lib/errors.ts`) had this read as a server's fault.
    let name = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let now = tokio::fs::metadata(p).await.ok().and_then(|m| saved_at(&m));
    if modified_ms.is_some() && now != modified_ms {
        return Err(AppError::Conflict(format!("{} was changed by something else after it was opened here. Nothing was saved.", name(p))));
    }
    let was = tokio::fs::read(p).await.map_err(|e| AppError::Other(format!("{path}: {e}")))?;
    let bytes = encode_as(&was, &content).ok_or_else(|| {
        AppError::Invalid(format!("{} is not in an encoding this editor can write (UTF-8 or UTF-16), so saving would damage it. Nothing was saved.", name(p)))
    })?;
    crate::util::atomic::write_async(p.to_path_buf(), bytes)
        .await
        .map_err(|e| AppError::Other(format!("{path}: {e}")))?;
    // Read back whole, also past the viewer's limit: it is saved. The time first: something else writing in between then
    // makes the next save a conflict.
    let modified_ms = tokio::fs::metadata(p).await.ok().and_then(|m| saved_at(&m));
    let now = tokio::fs::read(p).await.map_err(|e| AppError::Other(format!("{path}: {e}")))?;
    let (content, binary) = decode_text(&now);
    Ok(FileText { name: name(p), size: now.len() as u64, content, binary, modified_ms, path, encoding: encoding_of(&now) })
}

/// Write a file again that was deleted while it was open with unsaved words, on the user's own press. Only a new file, in
/// a folder that is still there and that the app already works in (links resolved), no larger than the viewer opens.
/// `encoding`: the one it was read in, as [`FileText`] said it.
#[tauri::command(root = "crate")]
pub async fn create_workspace_file(state: State<'_, AppState>, path: String, content: String, encoding: Option<String>) -> AppResult<FileText> {
    create_again(&state.db, path, content, encoding.as_deref()).await
}

async fn create_again(db: &sqlx::SqlitePool, path: String, content: String, encoding: Option<&str>) -> AppResult<FileText> {
    let mark = MARKS.iter().find(|(name, _)| Some(*name) == encoding).map_or(&[][..], |(_, mark)| mark);
    let bytes = encode_as(mark, &content).unwrap_or_else(|| content.clone().into_bytes());
    let p = Path::new(&path);
    let (Some(parent), Some(name)) = (p.parent().filter(|_| p.is_absolute()), p.file_name()) else {
        return Err(AppError::Invalid(format!("{path} is not a file's full path")));
    };
    let name = name.to_string_lossy().into_owned();
    if !parent.is_dir() {
        return Err(AppError::Invalid(format!("The folder it was in, {}, is gone too. Make the folder again, or copy your words somewhere else. Nothing was saved.", parent.display())));
    }
    if content.len() as u64 > MAX_VIEW_BYTES {
        return Err(AppError::Invalid(format!("{name} is over {} MB. Nothing was saved.", MAX_VIEW_BYTES / 1024 / 1024)));
    }
    let real = crate::grants::strip_verbatim(&crate::own_data::real(p));
    let default = crate::limit_resume::app_setting(db, "defaultDirectory").await;
    let allowed = crate::tools::outputs::within(&real)
        || default.as_str().filter(|d| !d.trim().is_empty()).is_some_and(|d| crate::grants::path_contains(&crate::own_data::real(Path::new(d)), &real))
        || crate::grants::within_known_roots(db, &real).await?;
    if !allowed {
        return Err(AppError::Invalid(format!("{name} isn't in a project's folder or one a chat was given, so it can't be made again here. Nothing was saved.")));
    }
    let _lease = crate::tools::filesystem::lease(&[p.to_path_buf()]).await;
    // `create_new`: never over something that is there now, a link included.
    let mut file = match tokio::fs::OpenOptions::new().write(true).create_new(true).open(p).await {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(AppError::Conflict(format!("Something made {name} again meanwhile. Nothing was saved.")))
        }
        Err(e) => return Err(AppError::Other(format!("{path}: {e}"))),
    };
    use tokio::io::AsyncWriteExt;
    file.write_all(&bytes).await.map_err(|e| AppError::Other(format!("{path}: {e}")))?;
    file.flush().await.map_err(|e| AppError::Other(format!("{path}: {e}")))?;
    drop(file);
    read_workspace_file(path).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_deleted_file_is_made_again_only_where_the_app_works() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let d = tempfile::tempdir().unwrap();
        let root = d.path().canonicalize().unwrap();
        let (inside, outside) = (root.join("project"), root.join("elsewhere"));
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        sqlx::query("INSERT INTO projects (id, name, directory, created_at, updated_at) VALUES ('p', 'p', ?1, 0, 0)").bind(inside.to_str().unwrap()).execute(&db).await.unwrap();
        let at = |p: &Path| p.to_string_lossy().into_owned();
        let file = inside.join("a.txt");
        assert_eq!(create_again(&db, at(&file), "mine".into(), None).await.unwrap().content, "mine");
        assert!(matches!(create_again(&db, at(&file), "over".into(), None).await, Err(AppError::Conflict(_))), "never over a file");
        // In the encoding it was read in, which it is then read in again.
        for (n, (encoding, mark)) in MARKS.into_iter().enumerate() {
            let file = inside.join(format!("{n}.txt"));
            let was = encode_as(mark, "é one\r\ntwo").unwrap();
            std::fs::write(&file, &was).unwrap();
            let read = read_workspace_file(at(&file)).await.unwrap();
            assert_eq!(read.encoding, Some(encoding));
            std::fs::remove_file(&file).unwrap();
            assert_eq!(create_again(&db, at(&file), read.content, read.encoding).await.unwrap().encoding, Some(encoding));
            assert_eq!(std::fs::read(&file).unwrap(), was);
        }
        assert!(create_again(&db, at(&outside.join("a.txt")), "x".into(), None).await.is_err());
        assert!(create_again(&db, at(&inside.join("gone/a.txt")), "x".into(), None).await.unwrap_err().to_string().contains("gone too"));
        assert!(create_again(&db, at(&inside.join("big")), "x".repeat(MAX_VIEW_BYTES as usize + 1), None).await.is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, inside.join("way")).unwrap();
            assert!(create_again(&db, at(&inside.join("way/b.txt")), "x".into(), None).await.is_err(), "a link out");
            std::os::unix::fs::symlink(outside.join("c.txt"), inside.join("c.txt")).unwrap();
            assert!(create_again(&db, at(&inside.join("c.txt")), "x".into(), None).await.is_err(), "a link to nowhere");
            assert!(!outside.join("b.txt").exists() && !outside.join("c.txt").exists());
        }
    }

    #[tokio::test]
    async fn list_dir_runs_off_the_runtime_and_puts_folders_first() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "x").unwrap();
        std::fs::create_dir(d.path().join("z")).unwrap();
        let got = list_dir(d.path().to_string_lossy().into_owned()).await.unwrap();
        let names: Vec<_> = got.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["z", "a.txt"]);
        assert!(list_dir(d.path().join("a.txt").to_string_lossy().into_owned()).await.is_err());
        // A deleted folder is a 404, which the Files pane words as "no longer exists".
        let gone = list_dir(d.path().join("gone").to_string_lossy().into_owned()).await;
        assert!(matches!(gone, Err(AppError::NotFound(_))), "{gone:?}");
    }

    #[tokio::test]
    async fn only_a_picture_or_a_pdf_is_sent_whole() {
        let d = tempfile::tempdir().unwrap();
        let at = |n: &str| d.path().join(n).to_string_lossy().into_owned();
        for n in ["a.PNG", "a.pdf", "a.env", "key"] {
            std::fs::write(at(n), b"abc").unwrap();
        }
        assert_eq!(read_file_data(&at("a.PNG")).await.unwrap(), "data:image/png;base64,YWJj");
        assert_eq!(read_file_data(&at("a.pdf")).await.unwrap(), "data:application/pdf;base64,YWJj");
        for n in ["a.env", "key", "none.png"] {
            assert!(read_file_data(&at(n)).await.is_err(), "{n}");
        }
        std::fs::File::create(at("big.png")).unwrap().set_len(MAX_SENT_BYTES + 1).unwrap();
        assert!(read_file_data(&at("big.png")).await.unwrap_err().to_string().contains("Up to 25 MB"));
    }

    /// The editor read UTF-16, a byte-order mark and Windows line ends, then wrote plain UTF-8 back over them.
    #[tokio::test]
    async fn a_save_keeps_how_the_file_was_written() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.ini");
        let path = p.to_string_lossy().into_owned();
        let utf16 = |t: &str| [0xFF, 0xFE].into_iter().chain(t.encode_utf16().flat_map(u16::to_le_bytes)).collect::<Vec<u8>>();
        for (was, now) in [
            (utf16("[net]\r\nport=1"), utf16("[net]\r\nport=2")),
            (b"\xEF\xBB\xBF[net]\nport=1".to_vec(), b"\xEF\xBB\xBF[net]\nport=2".to_vec()),
            (b"[net]\r\nport=1\r\n".to_vec(), b"[net]\r\nport=2\r\n".to_vec()),
            (b"[net]\nport=1\n".to_vec(), b"[net]\nport=2\n".to_vec()),
        ] {
            std::fs::write(&p, &was).unwrap();
            let shown = read_workspace_file(path.clone()).await.unwrap().content.replace("\r\n", "\n"); // as a text box holds it
            write_workspace_file(path.clone(), shown.replace("port=1", "port=2"), None).await.unwrap();
            assert_eq!(std::fs::read(&p).unwrap(), now);
        }
        // "café" as Latin-1: the viewer shows a stand-in for the é, and a save would have written the stand-in.
        std::fs::write(&p, b"caf\xE9").unwrap();
        let shown = read_workspace_file(path.clone()).await.unwrap().content;
        assert!(write_workspace_file(path, format!("{shown}!"), None).await.is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"caf\xE9");
    }

    #[tokio::test]
    async fn a_save_does_not_write_over_a_newer_file() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.md");
        let path = p.to_string_lossy().into_owned();
        std::fs::write(&p, "one").unwrap();
        let opened = read_workspace_file(path.clone()).await.unwrap().modified_ms;
        std::fs::write(&p, "two, by an agent").unwrap();
        std::fs::File::options().write(true).open(&p).unwrap().set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
        let out = write_workspace_file(path.clone(), "mine".into(), opened).await;
        assert!(matches!(out, Err(AppError::Conflict(_))), "{out:?}");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "two, by an agent");
        write_workspace_file(path, "mine".into(), None).await.unwrap(); // asked to anyway
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "mine");
    }

    /// The viewer shows files up to 4 MB, but a save may take one past that: it was written, then reported as failed.
    #[tokio::test]
    async fn a_file_that_grows_past_what_the_viewer_opens_is_saved() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("big.txt");
        let path = p.to_string_lossy().into_owned();
        std::fs::write(&p, "small").unwrap();
        let mut opened = read_workspace_file(path.clone()).await.unwrap().modified_ms;
        for extra in [1, 2] {
            let text = "x".repeat(MAX_VIEW_BYTES as usize + extra);
            opened = write_workspace_file(path.clone(), text.clone(), opened).await.unwrap().modified_ms;
            assert_eq!(std::fs::read_to_string(&p).unwrap(), text);
        }
    }

    /// The case that sent this back to the drawing board: a UTF-16 `.ini` is
    /// half NUL bytes, and the old sniff called it binary.
    #[test]
    fn a_utf16_file_is_text() {
        let mut le = vec![0xFF, 0xFE];
        for u in "[net]\r\nport=8080".encode_utf16() {
            le.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(decode_text(&le), ("[net]\r\nport=8080".to_string(), false));

        let mut be = vec![0xFE, 0xFF];
        for u in "ok".encode_utf16() {
            be.extend_from_slice(&u.to_be_bytes());
        }
        assert_eq!(decode_text(&be), ("ok".to_string(), false));
    }

    #[test]
    fn a_bom_is_not_part_of_the_text() {
        assert_eq!(decode_text("hello".as_bytes()), ("hello".to_string(), false));
        let with_bom = [&[0xEF, 0xBB, 0xBF][..], "hello".as_bytes()].concat();
        assert_eq!(decode_text(&with_bom), ("hello".to_string(), false));
    }

    /// Still binary, and still decoded: the viewer offers the editor anyway,
    /// so the content is never thrown away on the way out.
    #[test]
    fn real_binary_is_flagged_but_not_emptied() {
        let png = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D];
        let (content, binary) = decode_text(&png);
        assert!(binary, "a PNG header is not text");
        assert!(!content.is_empty(), "and the viewer still gets something to show");
    }

    /// Two panels on two folders are both watched; a folder's watch goes with its last panel,
    /// whether it closed or just went quiet.
    #[test]
    fn every_open_panel_keeps_its_watch() {
        let mut l: Leases<()> = Leases::new();
        let t = Instant::now();
        let root = |p: &str| Some(PathBuf::from(p));
        let watched = |l: &Leases<()>| l.watches.keys().map(|p| p.display().to_string()).collect::<Vec<_>>();
        l.set("desk", root("/a"), t, |_| Ok(())).unwrap();
        l.set("phone", root("/b"), t, |_| Ok(())).unwrap();
        l.set("tab", root("/b"), t, |_| panic!("already watched")).unwrap();
        assert_eq!(watched(&l), ["/a", "/b"]);
        l.set("phone", None, t, |_| Ok(())).unwrap();
        assert_eq!(watched(&l), ["/a", "/b"]);
        l.set("desk", root("/a"), t + PANEL_LEASE, |_| Ok(())).unwrap(); // the tab never said goodbye
        assert_eq!(watched(&l), ["/a"]);
    }

    /// A new `node_modules` shows up in its parent; what an install writes
    /// inside it does not, and neither does anything outside the root.
    #[test]
    fn changed_dirs_reports_parents_deduped_and_skips_quiet_folders() {
        let root = Path::new("proj");
        let dirs = changed_dirs(
            root,
            [
                root.join("a.txt"),
                root.join("b.txt"),
                root.join("node_modules"),
                root.join("node_modules").join("x").join("y.js"),
                root.join("src").join(".git").join("HEAD"),
                root.join("src").join("main.rs"),
                PathBuf::from("elsewhere").join("z.txt"),
            ],
        );
        let expect: Vec<String> = [root.to_path_buf(), root.join("src")]
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        assert_eq!(dirs, expect);
    }

    /// A latin-1 log with one stray byte is a file to read, not to refuse.
    #[test]
    fn a_stray_byte_does_not_make_a_file_binary() {
        let (content, binary) = decode_text(&[b'c', b'a', b'f', b'\xe9', b'\n']);
        assert!(!binary);
        assert!(content.starts_with("caf"));
    }
}
