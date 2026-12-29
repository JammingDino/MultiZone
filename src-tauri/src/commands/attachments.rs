use crate::commands::{new_id, now_ts};
use crate::db::models::Attachment;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use base64::Engine;
use futures_util::TryStreamExt;
use image::ImageReader;
use sqlx::Row;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;
use tauri::State;

static DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn set_dir(dir: PathBuf) {
    let _ = DIR.set(dir);
}

/// In the app's own folder for them (unit tests: in the temporary folder). A database copied from elsewhere names files
/// that aren't its to delete.
fn ours(path: &Path) -> bool {
    #[cfg(test)]
    let dir = DIR.get_or_init(std::env::temp_dir);
    #[cfg(not(test))]
    let Some(dir) = DIR.get() else { return false };
    path != dir && path.starts_with(dir) && !path.components().any(|c| c == Component::ParentDir)
}

/// The files of the chats whose `column` (`id` or `project_id`) is `value`, each with whether such a chat is locked.
/// Asked before the chats are deleted.
pub(crate) async fn files_of(db: &mut sqlx::SqliteConnection, column: &str, value: &str) -> Result<Vec<(String, bool)>, sqlx::Error> {
    sqlx::query_as(&format!(
        "{} SELECT a.storage_path, MAX(c.id IN (SELECT id FROM locked)) FROM attachments a
           JOIN chats c ON c.id = COALESCE(a.chat_id, (SELECT chat_id FROM messages WHERE id = a.message_id))
          WHERE c.{column} = ?1 GROUP BY a.storage_path",
        crate::chat_lock::LOCKED_CTE
    ))
    .bind(value)
    .fetch_all(db)
    .await
}

/// Delete what [`files_of`] found, now that the chats `gone` are deleted. A file that anything still points at stays,
/// and so does one that can't be told.
pub(crate) async fn remove_unused(db: &sqlx::SqlitePool, files: Vec<(String, bool)>, gone: &[String]) {
    let name = |path: &str| Path::new(path).file_stem().and_then(|n| n.to_str()).unwrap_or("").to_string();
    // A locked chat's own file doesn't outlive it because a text names it: it may be in the clear.
    let ask: Vec<String> = files.iter().filter(|f| !f.1).map(|f| name(&f.0)).collect();
    let named = named(db, &ask, gone).await;
    for (path, locked) in files {
        let p = Path::new(&path);
        let shared = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM attachments WHERE storage_path = ?1)").bind(&path).fetch_one(db).await;
        let used = !matches!(shared, Ok(false)) || !locked && named.as_ref().map_or(true, |n| n.contains(&name(&path)));
        if used || !ours(p) {
            continue;
        }
        let done = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
        if let Err(e) = done.or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }) {
            tracing::warn!("could not remove a deleted chat's file {path}: {e}");
        }
    }
}

/// Which of the files' `names` (ids) are in any text the database holds: a goal's note, a board, a memory, another chat?
/// Read through once for all of them. What still hangs on the chats `gone` doesn't count: `after_delete` clears it next.
async fn named(db: &sqlx::SqlitePool, names: &[String], gone: &[String]) -> AppResult<HashSet<String>> {
    let mut found = HashSet::new();
    if names.iter().all(String::is_empty) {
        return Ok(found);
    }
    let columns: Vec<(String, String)> = sqlx::query_as(
        "SELECT t.name, c.name FROM pragma_table_list t JOIN pragma_table_info(t.name) c
          WHERE t.schema = 'main' AND t.type = 'table' AND t.name NOT LIKE 'sqlite_%' AND c.type LIKE '%TEXT%'",
    )
    .fetch_all(db)
    .await?;
    let mut tables: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    for (table, column) in columns {
        tables.entry(table).or_default().push(column);
    }
    let gone = serde_json::to_string(gone)?;
    // All of them in one look at each text: asked one by one, a project's 600 pictures took minutes in a big library.
    let mut any: Vec<&str> = names.iter().map(String::as_str).filter(|n| !n.is_empty()).collect();
    any.sort_by_key(|n| std::cmp::Reverse(n.len())); // the longest is met first, and holds the shorter
    let any = any.into_iter().map(regex::escape).collect::<Vec<_>>().join("|");
    let any = regex::bytes::RegexBuilder::new(&any).size_limit(100 << 20).build().map_err(|e| AppError::Other(e.to_string()))?;
    for (table, columns) in tables {
        let texts = columns.iter().map(|c| format!("t.\"{c}\"")).collect::<Vec<_>>().join(", ");
        let others = match table.as_str() {
            "session_events" | "plans" | "staged_edits" | "pending_messages" | "checkpoints" => "t.chat_id",
            "work_notes" => "t.session_id",
            "memories" => "t.scope_id",
            _ => "NULL",
        };
        let sql = format!("SELECT {texts} FROM \"{table}\" t WHERE IFNULL({others}, '') NOT IN (SELECT value FROM json_each(?1))");
        let mut rows = sqlx::query(&sql).bind(&gone).fetch(db);
        while let Some(row) = rows.try_next().await? {
            for i in 0..columns.len() {
                let text: Option<&[u8]> = row.try_get_unchecked(i)?;
                for m in any.find_iter(text.unwrap_or_default()) {
                    let m = String::from_utf8_lossy(m.as_bytes());
                    found.extend(names.iter().filter(|n| m.contains(n.as_str())).cloned());
                }
            }
        }
    }
    Ok(found)
}

fn classify(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" => "image",
        "txt" | "md" | "markdown" | "csv" | "tsv" | "json" | "yaml" | "yml" | "toml" | "log"
        | "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "html" | "css" | "go" | "java" | "c" | "h"
        | "cpp" | "hpp" => "text",
        "pdf" => "pdf",
        _ => "other",
    }
}

#[tauri::command(root = "crate")]
pub async fn upload_attachment(
    state: State<'_, AppState>,
    chat_id: String,
    file_path: String,
) -> AppResult<Attachment> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let src = PathBuf::from(&file_path);
    if !src.exists() {
        return Err(AppError::Invalid(format!("file not found: {file_path}")));
    }
    let file_name = src
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "attachment".to_string());
    let ext = src
        .extension()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let file_type = classify(&ext);

    if file_type == "pdf" {
        return Err(AppError::Invalid(
            "PDFs must be uploaded via save_pdf_attachment (rendered by frontend PDF.js)".into(),
        ));
    }

    let id = new_id();
    let now = now_ts();
    let (storage_path, content, page_count): (String, Option<String>, Option<i64>) = match file_type
    {
        "image" => {
            let target = state
                .attachments_dir
                .join(format!("{id}.{}", if ext.is_empty() { "img" } else { &ext }));
            let img = ImageReader::open(&src)?.with_guessed_format()?.decode()?;
            let (w, h) = (img.width(), img.height());
            let long = w.max(h);
            if long > 2048 {
                let scale = 1024.0 / long as f32;
                let nw = (w as f32 * scale).round() as u32;
                let nh = (h as f32 * scale).round() as u32;
                let resized = img.resize(nw, nh, image::imageops::FilterType::Lanczos3);
                let out_path = state.attachments_dir.join(format!("{id}.jpg"));
                resized.to_rgb8().save_with_format(&out_path, image::ImageFormat::Jpeg)?;
                (out_path.to_string_lossy().to_string(), None, None)
            } else {
                std::fs::copy(&src, &target)?;
                (target.to_string_lossy().to_string(), None, None)
            }
        }
        "text" => {
            let text = std::fs::read_to_string(&src)?;
            let target = state.attachments_dir.join(format!("{id}.{ext}"));
            std::fs::write(&target, &text)?;
            (target.to_string_lossy().to_string(), Some(text), None)
        }
        _ => {
            let target = state
                .attachments_dir
                .join(format!("{id}.{}", if ext.is_empty() { "bin" } else { &ext }));
            std::fs::copy(&src, &target)?;
            (target.to_string_lossy().to_string(), None, None)
        }
    };

    sqlx::query(
        "INSERT INTO attachments (id, message_id, chat_id, file_name, file_type, storage_path, content, page_count, created_at)
         VALUES (?1, NULL, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )
    .bind(&id)
    .bind(&chat_id)
    .bind(&file_name)
    .bind(file_type)
    .bind(&storage_path)
    .bind(&content)
    .bind(page_count)
    .bind(now)
    .execute(&state.db)
    .await?;

    let row = sqlx::query_as::<_, Attachment>(
        "SELECT id, message_id, chat_id, file_name, file_type, storage_path, content, page_count, created_at
         FROM attachments WHERE id = ?1",
    )
    .bind(&id)
    .fetch_one(&state.db)
    .await?;
    Ok(row)
}

#[tauri::command(root = "crate")]
pub async fn save_pdf_attachment(
    state: State<'_, AppState>,
    chat_id: String,
    file_name: String,
    pages_b64: Vec<String>,
) -> AppResult<Attachment> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let id = new_id();
    let now = now_ts();
    let page_count = pages_b64.len() as i64;

    let dir = state.attachments_dir.join(&id);
    std::fs::create_dir_all(&dir)?;

    for (i, b64) in pages_b64.iter().enumerate() {
        let stripped = b64
            .strip_prefix("data:image/jpeg;base64,")
            .or_else(|| b64.strip_prefix("data:image/png;base64,"))
            .unwrap_or(b64);
        let bytes = base64::engine::general_purpose::STANDARD.decode(stripped)?;
        let p = dir.join(format!("page_{:04}.jpg", i + 1));
        std::fs::write(&p, &bytes)?;
    }

    let storage_path = dir.to_string_lossy().to_string();
    sqlx::query(
        "INSERT INTO attachments (id, message_id, chat_id, file_name, file_type, storage_path, content, page_count, created_at)
         VALUES (?1, NULL, ?2, ?3, 'pdf', ?4, NULL, ?5, ?6)",
    )
    .bind(&id)
    .bind(&chat_id)
    .bind(&file_name)
    .bind(&storage_path)
    .bind(page_count)
    .bind(now)
    .execute(&state.db)
    .await?;

    let row = sqlx::query_as::<_, Attachment>(
        "SELECT id, message_id, chat_id, file_name, file_type, storage_path, content, page_count, created_at
         FROM attachments WHERE id = ?1",
    )
    .bind(&id)
    .fetch_one(&state.db)
    .await?;
    Ok(row)
}

/// Returns base64 data URLs for an attachment's images. For PDFs, returns one per page.
#[tauri::command(root = "crate")]
pub async fn get_attachment_images(
    state: State<'_, AppState>,
    attachment_id: String,
) -> AppResult<Vec<String>> {
    images_of(&state.db, &attachment_id).await
}

async fn images_of(db: &sqlx::SqlitePool, attachment_id: &str) -> AppResult<Vec<String>> {
    let row = sqlx::query_as::<_, Attachment>(
        "SELECT id, message_id, COALESCE(chat_id, (SELECT chat_id FROM messages WHERE id = message_id)) AS chat_id, file_name, file_type, storage_path, content, page_count, created_at
         FROM attachments WHERE id = ?1",
    )
    .bind(attachment_id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("attachment {attachment_id}")))?;
    if let Some(chat) = &row.chat_id {
        crate::chat_lock::ensure_open(db, chat).await?;
    }

    let mut out = Vec::new();
    match row.file_type.as_str() {
        "image" => {
            let bytes = std::fs::read(&row.storage_path)?;
            let mime = guess_image_mime(&row.storage_path);
            out.push(format!(
                "data:{};base64,{}",
                mime,
                base64::engine::general_purpose::STANDARD.encode(&bytes)
            ));
        }
        "pdf" => {
            let dir = PathBuf::from(&row.storage_path);
            let mut entries: Vec<_> = std::fs::read_dir(&dir)?
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().map(|e| e == "jpg").unwrap_or(false))
                .collect();
            entries.sort();
            for p in entries {
                let bytes = std::fs::read(&p)?;
                out.push(format!(
                    "data:image/jpeg;base64,{}",
                    base64::engine::general_purpose::STANDARD.encode(&bytes)
                ));
            }
        }
        _ => {}
    }
    Ok(out)
}

fn guess_image_mime(path: &str) -> &'static str {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".gif") {
        "image/gif"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else if lower.ends_with(".bmp") {
        "image/bmp"
    } else {
        "image/jpeg"
    }
}

/// Where an export goes: a file, or on Android the document its save dialog made.
#[derive(Debug, PartialEq)]
enum ExportTarget {
    File(PathBuf),
    Document(tauri::Url),
}

/// Read what the save dialog returned. Android's only ever returns the `content://` URI of a document in some other app's
/// store (Downloads, Drive), so there anything else is refused, this app's own provider included. Elsewhere it is a path.
fn export_target(picked: &str, android: bool) -> AppResult<ExportTarget> {
    if android {
        return tauri::Url::parse(picked)
            .ok()
            .filter(|u| u.scheme() == "content")
            .filter(|u| u.host_str().is_some_and(|h| !h.is_empty() && !h.contains('%') && !h.starts_with("com.multizone.")))
            .map(ExportTarget::Document)
            .ok_or_else(|| AppError::Invalid("that is not a place the save dialog offers".into()));
    }
    let p = PathBuf::from(picked);
    match p.parent() {
        Some(parent) if !parent.exists() => Err(AppError::Invalid(format!("folder does not exist: {}", parent.display()))),
        _ => Ok(ExportTarget::File(p)),
    }
}

/// Both export commands' write. The fs plugin scopes writes to a small set of app dirs, so a path returned by the native
/// save dialog is rejected there. Exports are always an explicit user action against a place the user just picked in the
/// OS dialog, so it is written directly here rather than widening the plugin scope to the whole disk.
async fn write_export(app: tauri::AppHandle, picked: &str, bytes: Vec<u8>) -> AppResult<()> {
    match export_target(picked, cfg!(target_os = "android"))? {
        ExportTarget::File(p) => Ok(crate::util::atomic::write(&p, &bytes)?),
        ExportTarget::Document(uri) => write_document(app, uri, bytes).await,
    }
}

/// Fill the document the save dialog created, emptied first: the user may have picked one that was there already.
#[cfg(target_os = "android")]
async fn write_document(app: tauri::AppHandle, uri: tauri::Url, bytes: Vec<u8>) -> AppResult<()> {
    use std::io::Write;
    use tauri_plugin_fs::{FsExt, OpenOptions};
    tauri::async_runtime::spawn_blocking(move || {
        let mut opts = OpenOptions::new();
        opts.write(true).truncate(true);
        app.fs().open(uri, opts)?.write_all(&bytes)
    })
    .await
    .map_err(|_| AppError::Other("the phone would not open the file for writing".into()))??;
    Ok(())
}

#[cfg(not(target_os = "android"))]
async fn write_document(_app: tauri::AppHandle, uri: tauri::Url, _bytes: Vec<u8>) -> AppResult<()> {
    Err(AppError::Invalid(format!("not a file: {uri}")))
}

/// Write bytes (base64 over the wire) to a place the user picked in a save dialog: a board frame exported as PNG or PDF.
#[tauri::command(root = "crate")]
pub async fn write_export_bytes(app: tauri::AppHandle, path: String, b64: String) -> AppResult<()> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64.trim())?;
    write_export(app, &path, bytes).await
}

/// Write text to a place the user picked in a save dialog, from an export flow.
#[tauri::command(root = "crate")]
pub async fn write_export_file(app: tauri::AppHandle, path: String, contents: String) -> AppResult<()> {
    write_export(app, &path, contents.into_bytes()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As its messages are: only for who has the chat open.
    #[tokio::test]
    async fn a_locked_chats_pictures_are_closed_with_it() {
        use crate::chat_lock::{as_holder, tests_support, Holder};
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        let pic = dir.path().join("p.png");
        std::fs::write(&pic, "png").unwrap();
        sqlx::query("INSERT INTO chats (id, title, lock_kind, created_at, updated_at) VALUES ('att-lock', 't', 'app', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('att-m', 'att-lock', 'user', '[]', 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO attachments (id, message_id, file_name, file_type, storage_path, created_at) VALUES ('by-message', 'att-m', 'p.png', 'image', ?1, 0)").bind(pic.to_str()).execute(&db).await.unwrap();
        for (id, chat) in [("in", Some("att-lock")), ("loose", None)] {
            sqlx::query("INSERT INTO attachments (id, chat_id, file_name, file_type, storage_path, created_at) VALUES (?1, ?2, 'p.png', 'image', ?3, 0)").bind(id).bind(chat).bind(pic.to_str()).execute(&db).await.unwrap();
        }
        let tab = Holder::Browser("att-tab".into());
        tests_support::open_session("att-lock"); // the window has it open: that is not this tab
        assert!(as_holder(tab.clone(), images_of(&db, "in")).await.unwrap_err().to_string().contains("locked"));
        assert!(as_holder(tab.clone(), images_of(&db, "by-message")).await.unwrap_err().to_string().contains("locked"), "its message says whose it is");
        assert_eq!(as_holder(tab.clone(), images_of(&db, "loose")).await.unwrap().len(), 1);
        tests_support::open_for(&tab, "att-lock");
        assert_eq!(as_holder(tab, images_of(&db, "in")).await.unwrap().len(), 1);
    }

    #[test]
    fn a_phone_writes_to_the_document_its_save_dialog_made() {
        // As Downloads and Drive hand them back; the escapes must survive, or the document is not found.
        for uri in [
            "content://com.android.providers.downloads.documents/document/msf%3A1000012",
            "content://com.google.android.apps.docs.storage/document/acc%3D1%3Bdoc%3Dencoded%3Dab%2Bcd%3D%3D",
        ] {
            match export_target(uri, true).unwrap() {
                ExportTarget::Document(u) => assert_eq!(u.as_str(), uri),
                t => panic!("{uri} read as {t:?}"),
            }
        }
    }

    #[test]
    fn a_phone_refuses_what_its_save_dialog_never_returns() {
        for bad in [
            "/data/data/com.multizone.desktop/multizone.db",
            "file:///sdcard/a.md",
            "a.md",
            "",
            "content:///document/1",
            "https://example.com/a.md",
            "content://com.multizone.desktop.fileprovider/my_images/a.md",
            "content://0@com.multizone.desktop.fileprovider/my_images/a.md",
            "content://com%2Emultizone.desktop.fileprovider/my_images/a.md",
        ] {
            assert!(export_target(bad, true).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_computer_still_writes_to_a_path() {
        let dir = std::env::temp_dir();
        let p = dir.join("export target.md");
        assert_eq!(export_target(p.to_str().unwrap(), false).unwrap(), ExportTarget::File(p));
        assert!(export_target(dir.join("no such folder/a.md").to_str().unwrap(), false).is_err());
        assert!(export_target("content://downloads/document/1", false).is_err());
    }

    /// Every way a chat goes. What a branch, a goal's note, a board or a queued message of another chat still names stays.
    #[tokio::test]
    async fn a_deleted_chat_takes_the_files_only_it_uses() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let dir = tempfile::tempdir().unwrap();
        for id in ["one", "two", "three", "stays"] {
            sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES (?1, 't', 0, 0)").bind(id).execute(&db).await.unwrap();
        }
        let file = |n: &str| dir.path().join(format!("{n}-1f6b0c.bin")); // no word that anything else says
        let names = ["own", "own2", "own3", "branch", "goal", "board", "queued", "memory", "outside"];
        for (n, chat) in names.iter().map(|n| (*n, if *n == "own2" { "two" } else if *n == "own3" { "three" } else { "one" })).chain([("branch", "stays")]) {
            std::fs::write(file(n), n).unwrap();
            sqlx::query("INSERT INTO attachments (id, chat_id, file_name, file_type, storage_path, created_at) VALUES (?1, ?2, 'f', 'other', ?3, 0)")
                .bind(new_id()).bind(chat).bind(if n == "outside" { "/usr/bin/../outside.bin".into() } else { file(n).display().to_string() })
                .execute(&db).await.unwrap();
        }
        std::fs::create_dir(dir.path().join("pdf-1f6b0c")).unwrap();
        std::fs::write(dir.path().join("pdf-1f6b0c/page_0001.jpg"), "p").unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m', 'one', 'user', '[]', 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO attachments (id, message_id, file_name, file_type, storage_path, created_at) VALUES ('pdf', 'm', 'f', 'pdf', ?1, 0)")
            .bind(dir.path().join("pdf-1f6b0c").display().to_string()).execute(&db).await.unwrap();
        for (sql, n) in [
            ("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, created_at, updated_at) VALUES ('g', ?1, '', '', '', '', 0, 0)", "x"),
            ("INSERT INTO goal_items (id, goal_id, title, position, chat_id, note, created_at, updated_at) VALUES ('i', 'g', 't', 0, 'one', ?1, 0, 0)", "goal"),
            ("INSERT INTO boards (id, title, items, created_at, updated_at) VALUES ('b', 't', ?1, 0, 0)", "board"),
            ("INSERT INTO pending_messages (id, chat_id, text) VALUES ('q', 'stays', ?1)", "queued"),
            ("INSERT INTO memories (id, scope, content, created_at, updated_at) VALUES ('mem', 'global', ?1, 0, 0)", "memory"),
            ("INSERT INTO pending_messages (id, chat_id, text) VALUES ('mine', 'one', ?1)", "own"),
        ] {
            sqlx::query(sql).bind(format!("- f: {}", file(n).display())).execute(&db).await.unwrap();
        }

        crate::commands::chats::delete_row(&db, "one").await.unwrap();
        for n in ["branch", "goal", "board", "queued", "memory"] {
            assert!(file(n).exists(), "{n}");
        }
        assert!(!file("own").exists() && !dir.path().join("pdf-1f6b0c").exists(), "nothing else uses them");
        // Deleted on the other device.
        let gone = crate::sync::Change { seq: 1, tbl: "chats".into(), id: "two".into(), chat_id: None, deleted: true, row: None };
        crate::sync::apply(&db, &[gone], Some("phone")).await.unwrap();
        assert!(!file("own2").exists() && file("own3").exists());
    }

    #[test]
    fn only_files_in_the_apps_own_folder_are_its_to_delete() {
        let dir = std::env::temp_dir();
        assert!(ours(&dir.join("a.bin")));
        for not in [dir.clone(), dir.join("../a.bin"), PathBuf::from("/usr/bin/true"), PathBuf::from("a.bin")] {
            assert!(!ours(&not), "{}", not.display());
        }
    }
}
