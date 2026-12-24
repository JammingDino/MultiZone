//! File-presentation commands (0.5.2). Back the inline HTML report preview:
//! reading a saved output file for the preview iframe, and opening a file or
//! URL in the OS default app / browser (the "open in browser" button and local
//! file links inside HTML output).

use crate::error::{AppError, AppResult};

/// Largest output file we'll load into the inline preview. Reports are small;
/// this guards against accidentally slurping a huge file into the renderer.
const MAX_PREVIEW_BYTES: u64 = 10 * 1024 * 1024;

/// Read a saved output file as text for the inline preview. Bounded so a large
/// file can't blow up the renderer. Invalid UTF-8 is replaced rather than erroring.
#[tauri::command(root = "crate")]
pub async fn read_output_file(path: String) -> AppResult<String> {
    let meta = tokio::fs::metadata(&path)
        .await
        .map_err(|e| AppError::Other(format!("couldn't read the file's details: {e}")))?;
    if meta.len() > MAX_PREVIEW_BYTES {
        return Err(AppError::Other(format!(
            "file is too large to preview ({} MB; max {} MB)",
            meta.len() / 1024 / 1024,
            MAX_PREVIEW_BYTES / 1024 / 1024
        )));
    }
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|e| AppError::Other(format!("couldn't read the file: {e}")))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Open a path or URL in the OS default application / browser. Used by the
/// "open in browser" button and by local file links clicked inside an HTML
/// report preview.
#[tauri::command(root = "crate")]
pub async fn open_path(path: String) -> AppResult<()> {
    #[cfg(target_os = "android")]
    if path.starts_with("https:") || path.starts_with("http:") || path.starts_with("mailto:") || path.starts_with("tel:") {
        return crate::share_intake::open_url(path).await.map_err(AppError::Other);
    }
    opener::open(&path).map_err(|e| AppError::Other(format!("couldn't open '{path}': {e}")))?;
    Ok(())
}

/// Show a file in the OS file manager with the item itself selected — Explorer
/// on Windows, Finder on macOS, the desktop's file manager on Linux.
///
/// This is what a *citation* wants (0.9.10). Clicking a web source opens the
/// page, so the file equivalent looks like it should open the file — but a
/// citation is a claim about provenance, and the useful answer to "where did
/// that come from" is the file in its folder, not its contents launched into
/// whatever application owns the extension. Opening is also the destructive
/// reading: clicking a `.xlsx` source to check a number should not start Excel,
/// and a citation pointing at a `.bat` or `.ps1` must never execute it.
#[tauri::command(root = "crate")]
pub async fn reveal_path(path: String) -> AppResult<()> {
    opener::reveal(&path)
        .map_err(|e| AppError::Other(format!("couldn't show '{path}' in its folder: {e}")))?;
    Ok(())
}
