//! Live shared chats, as the window and the API see them (docs/LIVE_SHARING.md).
//! The engine and the guest routes are [`crate::remote::share`].

use crate::error::AppResult;
use crate::remote::share;
use crate::state::AppState;
use serde_json::Value;
use tauri::{AppHandle, State};

/// The chat's share: link and code, guests with spend against cap, who's here.
#[tauri::command]
pub async fn get_chat_share(state: State<'_, AppState>, chat_id: String) -> AppResult<Value> {
    share::status(&state.db, &chat_id).await
}

/// Share the chat (or change the live share): `cap_usd` per guest per day, `hours` the link works for.
#[tauri::command]
pub async fn start_chat_share(app: AppHandle, state: State<'_, AppState>, chat_id: String, cap_usd: Option<f64>, hours: Option<i64>) -> AppResult<Value> {
    share::start(&state.db, &chat_id, cap_usd, hours).await?;
    share::touch(&app, &chat_id, "host", "Host", "host", None);
    share::status(&state.db, &chat_id).await
}

/// Change the cap or the link's lifetime, or replace the code (`new_code`).
#[tauri::command]
pub async fn update_chat_share(app: AppHandle, state: State<'_, AppState>, chat_id: String, cap_usd: Option<f64>, hours: Option<i64>, new_code: Option<bool>) -> AppResult<Value> {
    share::update(&state.db, &chat_id, cap_usd, hours, new_code.unwrap_or(false)).await?;
    share::changed(&app, &chat_id, false);
    share::status(&state.db, &chat_id).await
}

/// Stop sharing: every guest is out and the link is dead.
#[tauri::command]
pub async fn end_chat_share(app: AppHandle, state: State<'_, AppState>, chat_id: String) -> AppResult<()> {
    share::end(&state.db, &chat_id).await?;
    share::changed(&app, &chat_id, true);
    Ok(())
}

/// Remove a guest: their token stops working and the invite code changes.
#[tauri::command]
pub async fn remove_chat_guest(app: AppHandle, state: State<'_, AppState>, chat_id: String, guest_id: String) -> AppResult<Value> {
    share::remove_guest(&state.db, &chat_id, &guest_id).await?;
    share::leave(&app, &chat_id, &guest_id);
    share::status(&state.db, &chat_id).await
}

/// The host is in the shared chat (and maybe typing), for the guests' "who's here".
#[tauri::command]
pub async fn chat_share_presence(app: AppHandle, state: State<'_, AppState>, chat_id: String, typing: Option<bool>) -> AppResult<()> {
    if share::is_shared(&state.db, &chat_id).await {
        share::touch(&app, &chat_id, "host", "Host", "host", typing);
    }
    Ok(())
}
