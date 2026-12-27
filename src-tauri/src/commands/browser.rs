//! The agent browser's pane (docs/BROWSER.md): watch it live, take over and
//! hand back, the steps on record, close it. The rules live in `crate::browser`.

use tauri::State;

use crate::browser::{self, Step, View};
use crate::error::{AppError, AppResult};
use crate::state::AppState;

/// What the chat's browser shows now; `image` (a JPEG data URL) unless `image: false`.
#[tauri::command(root = "crate")]
pub async fn browser_view(state: State<'_, AppState>, chat_id: String, image: Option<bool>) -> AppResult<View> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    Ok(browser::view(&chat_id, image.unwrap_or(true)).await)
}

/// Every step the agent's browser took in this chat, oldest first.
#[tauri::command(root = "crate")]
pub async fn browser_steps(state: State<'_, AppState>, chat_id: String) -> AppResult<Vec<Step>> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    Ok(browser::steps(&state.db, &chat_id).await?)
}

/// One step's screenshot, as a JPEG data URL.
#[tauri::command(root = "crate")]
pub async fn browser_shot(state: State<'_, AppState>, id: String) -> AppResult<String> {
    use base64::Engine;
    crate::chat_lock::ensure_row_open(&state.db, "browser_shots", &id).await?;
    let bytes = browser::shot(&state.db, &id).await.ok_or_else(|| AppError::NotFound(format!("no browser step {id}")))?;
    Ok(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Take over (`on: true`: the agent's next step waits) or hand back.
#[tauri::command(root = "crate")]
pub async fn browser_take_over(state: State<'_, AppState>, chat_id: String, on: bool) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    browser::set_taken_over(&chat_id, on).await.map_err(AppError::Other)
}

/// Put the chat's browser in a real window on this computer, the controls the user's (`on: true`),
/// or take the window away and hand back. `{shown, url, title, …}`.
#[tauri::command(root = "crate")]
pub async fn browser_window(state: State<'_, AppState>, chat_id: String, on: bool) -> AppResult<serde_json::Value> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let r = if on { browser::show(&chat_id, None).await } else { browser::hide(&chat_id).await };
    r.map_err(AppError::Other)
}

/// The user's own click, typing, key, scroll, address or back while they have taken over.
#[tauri::command(root = "crate")]
pub async fn browser_input(state: State<'_, AppState>, chat_id: String, input: serde_json::Value) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    browser::user_input(&chat_id, &input).await.map_err(AppError::Other)
}

/// Close the chat's browser and delete its profile. `{closed, profileDeleted}`.
#[tauri::command(root = "crate")]
pub async fn browser_close(state: State<'_, AppState>, chat_id: String) -> AppResult<serde_json::Value> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let r = browser::close(&chat_id).await;
    Ok(serde_json::json!({ "closed": r.is_some(), "profileDeleted": r.unwrap_or(false) }))
}

/// The zones' kept browser profiles (the folders on disk, with the zone's name when it still exists).
#[tauri::command(root = "crate")]
pub async fn browser_profiles(state: State<'_, AppState>) -> AppResult<serde_json::Value> {
    let names: std::collections::HashMap<String, String> = sqlx::query_as::<_, (String, String)>("SELECT id, name FROM zones").fetch_all(&state.db).await?.into_iter().collect();
    let list: Vec<serde_json::Value> = browser::kept_profiles()
        .await
        .into_iter()
        .map(|p| {
            let name = names.iter().find(|(id, _)| id.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).collect::<String>() == p.zone_id).map(|(_, n)| n.clone());
            let mut v = serde_json::to_value(&p).unwrap_or_default();
            v["zoneName"] = serde_json::json!(name);
            v
        })
        .collect();
    Ok(serde_json::json!(list))
}

/// Close that zone's browser if open and delete its kept profile (cookies, logins, history). `{wiped}`.
#[tauri::command(root = "crate")]
pub async fn browser_wipe_profile(zone_id: String) -> AppResult<serde_json::Value> {
    Ok(serde_json::json!({ "wiped": browser::wipe_kept(&zone_id).await }))
}
