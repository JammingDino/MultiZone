use crate::commands::{new_id, now_ts};
use crate::db::models::Attachment;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use base64::Engine;
use image::ImageReader;
use std::path::PathBuf;
use tauri::State;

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
        "SELECT id, message_id, chat_id, file_name, file_type, storage_path, content, page_count, created_at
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
        for (id, chat) in [("in", Some("att-lock")), ("loose", None)] {
            sqlx::query("INSERT INTO attachments (id, chat_id, file_name, file_type, storage_path, created_at) VALUES (?1, ?2, 'p.png', 'image', ?3, 0)").bind(id).bind(chat).bind(pic.to_str()).execute(&db).await.unwrap();
        }
        let tab = Holder::Browser("att-tab".into());
        tests_support::open_session("att-lock"); // the window has it open: that is not this tab
        assert!(as_holder(tab.clone(), images_of(&db, "in")).await.unwrap_err().to_string().contains("locked"));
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
}
