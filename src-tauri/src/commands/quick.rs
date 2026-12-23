//! Quick assistant commands (0.22.2) — the window, its chat, and handing a
//! chat to the main window. The engine is [`crate::quick`].

use crate::db::models::Chat;
use crate::error::{AppError, AppResult};
use crate::quick;
use crate::state::AppState;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, State};

/// The settings, whether the shortcut is held, and whether the window is up.
#[tauri::command(root = "crate")]
pub async fn quick_status(app: AppHandle, state: State<'_, AppState>) -> AppResult<quick::QuickStatus> {
    Ok(quick::status(&app, &state.db).await)
}

/// `show`, `hide` or `toggle` the quick window.
#[tauri::command(root = "crate")]
pub async fn quick_window(app: AppHandle, state: State<'_, AppState>, action: String) -> AppResult<quick::QuickStatus> {
    match action.as_str() {
        "show" => quick::show(&app).map_err(|e| AppError::Other(format!("couldn't open the quick window: {e}")))?,
        "hide" => quick::hide(&app),
        "toggle" => quick::toggle(&app),
        other => return Err(AppError::Invalid(format!("action must be show, hide or toggle, not {other}"))),
    }
    Ok(quick::status(&app, &state.db).await)
}

/// The chat the quick window types into: an empty Quick chat, or a new one.
#[tauri::command(root = "crate")]
pub async fn quick_chat(app: AppHandle, state: State<'_, AppState>) -> AppResult<Chat> {
    let chat = quick::chat(&state.db).await?;
    // The main window's sidebar and tag dots pick it up live.
    let _ = app.emit("chats-changed", json!({}));
    let _ = app.emit("chat-tags-updated", json!({ "chatId": chat.id }));
    Ok(chat)
}

/// Continue a quick chat in the main window: bring it up on that chat and put
/// the quick window away.
#[tauri::command(root = "crate")]
pub async fn quick_open_in_main(app: AppHandle, chat_id: String) -> AppResult<()> {
    if chat_id.trim().is_empty() {
        return Err(AppError::Invalid("chatId is required".into()));
    }
    // An unknown id showed the main window on nothing and answered 204.
    let db = &app.state::<AppState>().db;
    let found: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM chats WHERE id = ?1)").bind(&chat_id).fetch_one(db).await?;
    if !found {
        return Err(AppError::NotFound(format!("chat {chat_id}")));
    }
    #[cfg(desktop)]
    crate::tray::show_main(&app);
    let _ = app.emit("show-tab", json!({ "tab": format!("chat:{chat_id}"), "show": "tab" }));
    quick::hide(&app);
    Ok(())
}
