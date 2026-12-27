//! Live shared chats, as the window and the API see them (docs/LIVE_SHARING.md).
//! The engine and the guest routes are [`crate::remote::share`].

use crate::error::AppResult;
use crate::remote::share;
use crate::state::AppState;
use serde_json::Value;
use tauri::{AppHandle, Emitter, State};

/// The chat's share: link and code, guests with spend against cap, who's here.
#[tauri::command(root = "crate")]
pub async fn get_chat_share(state: State<'_, AppState>, chat_id: String) -> AppResult<Value> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    share::status(&state.db, &chat_id).await
}

/// Share the chat (or change the live share): `cap_usd` per guest per day, `hours` the link works for.
#[tauri::command(root = "crate")]
pub async fn start_chat_share(app: AppHandle, state: State<'_, AppState>, chat_id: String, cap_usd: Option<f64>, hours: Option<i64>, public: Option<bool>) -> AppResult<Value> {
    share::start(&state.db, &chat_id, cap_usd, hours).await?;
    share::touch(&app, &chat_id, "host", "Host", "host", None);
    set_public(&app, &chat_id, public).await?;
    share::status(&state.db, &chat_id).await
}

/// Change the cap or the link's lifetime, or replace the code (`new_code`).
#[tauri::command(root = "crate")]
pub async fn update_chat_share(app: AppHandle, state: State<'_, AppState>, chat_id: String, cap_usd: Option<f64>, hours: Option<i64>, new_code: Option<bool>, public: Option<bool>) -> AppResult<Value> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    share::update(&state.db, &chat_id, cap_usd, hours, new_code.unwrap_or(false)).await?;
    set_public(&app, &chat_id, public).await?;
    share::changed(&app, &chat_id, false);
    share::status(&state.db, &chat_id).await
}

/// The public link (phase 3, `remote::funnel`): on starts Tailscale Funnel for
/// this share, off lets it go (the last public share turns Funnel off).
async fn set_public(app: &AppHandle, chat_id: &str, public: Option<bool>) -> AppResult<()> {
    match public {
        Some(true) => {
            crate::remote::funnel::enable(app, chat_id).await?;
        }
        Some(false) => crate::remote::funnel::release(chat_id).await,
        None => {}
    }
    Ok(())
}

/// Stop sharing: every guest is out and the link is dead.
#[tauri::command(root = "crate")]
pub async fn end_chat_share(app: AppHandle, state: State<'_, AppState>, chat_id: String) -> AppResult<()> {
    share::end(&state.db, &chat_id).await?;
    share::changed(&app, &chat_id, true);
    Ok(())
}

/// Remove a guest: their token stops working and the invite code changes.
#[tauri::command(root = "crate")]
pub async fn remove_chat_guest(app: AppHandle, state: State<'_, AppState>, chat_id: String, guest_id: String) -> AppResult<Value> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    share::remove_guest(&state.db, &chat_id, &guest_id).await?;
    share::leave(&app, &chat_id, &guest_id);
    share::status(&state.db, &chat_id).await
}

/// The host is in the shared chat (and maybe typing), for the guests' "who's here".
#[tauri::command(root = "crate")]
pub async fn chat_share_presence(app: AppHandle, state: State<'_, AppState>, chat_id: String, typing: Option<bool>) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    if share::is_shared(&state.db, &chat_id).await {
        share::touch(&app, &chat_id, "host", "Host", "host", typing);
    }
    Ok(())
}

// ─── Shared boards (phase 2) ────────────────────────────────────────────────

/// The board's share: its room chat's share status (with `chatId`, `boardId`), or `{active: false}`.
#[tauri::command(root = "crate")]
pub async fn get_board_share(state: State<'_, AppState>, board_id: String) -> AppResult<Value> {
    match share::active_board(&state.db, &board_id).await? {
        Some(s) => share::status(&state.db, &s.chat_id).await,
        None => Ok(serde_json::json!({ "active": false, "people": [], "boardId": board_id })),
    }
}

/// Share a board (or change its live share): guests draw on it and ask the agent in its room chat.
#[tauri::command(root = "crate")]
pub async fn start_board_share(app: AppHandle, state: State<'_, AppState>, board_id: String, cap_usd: Option<f64>, hours: Option<i64>, public: Option<bool>) -> AppResult<Value> {
    let s = share::start_board(&state.db, &board_id, cap_usd, hours).await?;
    share::touch(&app, &s.chat_id, "host", "Host", "host", None);
    set_public(&app, &s.chat_id, public).await?;
    crate::commands::boards::announce(&app, &board_id, false, None);
    let _ = app.emit("chats-changed", serde_json::json!({}));
    share::status(&state.db, &s.chat_id).await
}

/// Stop sharing a board: everyone is out and the link is dead.
#[tauri::command(root = "crate")]
pub async fn end_board_share(app: AppHandle, state: State<'_, AppState>, board_id: String) -> AppResult<()> {
    if let Some(s) = share::active_board(&state.db, &board_id).await? {
        share::end(&state.db, &s.chat_id).await?;
        share::changed(&app, &s.chat_id, true);
    }
    Ok(())
}

/// Make a guest view-only (`can_edit: false`) or let them draw and ask again.
#[tauri::command(root = "crate")]
pub async fn set_chat_guest_access(app: AppHandle, state: State<'_, AppState>, chat_id: String, guest_id: String, can_edit: bool) -> AppResult<Value> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    share::set_access(&state.db, &chat_id, &guest_id, can_edit).await?;
    share::changed(&app, &chat_id, false);
    share::status(&state.db, &chat_id).await
}

/// The host's cursor and selection on a shared board, for the guests.
#[tauri::command(root = "crate")]
pub async fn board_share_cursor(app: AppHandle, state: State<'_, AppState>, board_id: String, x: f64, y: f64, pg: Option<String>, sel: Option<Vec<String>>) -> AppResult<()> {
    let c = share::cursor_payload(&serde_json::json!({ "x": x, "y": y, "pg": pg, "sel": sel }))
        .ok_or_else(|| crate::error::AppError::Invalid("a cursor is {x, y, pg?, sel?}".into()))?;
    // A joined board (phase 4): our cursor goes to its host, as a guest's.
    if let Some(j) = crate::remote::joined::get(&state.db, &board_id).await {
        return crate::remote::joined::cursor(&state.db, &j, c).await;
    }
    let Some(s) = share::active_board(&state.db, &board_id).await? else { return Ok(()) };
    share::touch(&app, &s.chat_id, "host", "Host", "host", None);
    share::emit_cursor(&app, &s.chat_id, &board_id, "host", "Host", "host", c);
    Ok(())
}

/// Join another MultiZone app's shared board from its link (live sharing phase 4): a local copy
/// synced live with the host, and a local chat where this app's agent answers and draws. → `{boardId, chatId}`
#[tauri::command(root = "crate")]
pub async fn join_board(app: AppHandle, state: State<'_, AppState>, link: String, name: String) -> AppResult<Value> {
    let v = crate::remote::joined::join(&state.db, &link, &name).await?;
    crate::commands::boards::announce(&app, v["boardId"].as_str().unwrap_or_default(), false, None);
    let _ = app.emit("chats-changed", serde_json::json!({}));
    Ok(v)
}

/// Ask the host's agent from a joined board: the same guest route and limits as a browser guest.
#[tauri::command(root = "crate")]
pub async fn ask_host_agent(state: State<'_, AppState>, board_id: String, text: String) -> AppResult<()> {
    let j = joined_of(&state.db, &board_id).await?;
    crate::remote::joined::ask(&state.db, &j, &text).await
}

/// The host's room chat for a joined board, and whether its agent is answering.
#[tauri::command(root = "crate")]
pub async fn get_host_agent(state: State<'_, AppState>, board_id: String) -> AppResult<Value> {
    let j = joined_of(&state.db, &board_id).await?;
    crate::remote::joined::ensure_relay(&state.db, &j);
    crate::remote::joined::host_chat(&state.db, &j).await
}

async fn joined_of(db: &sqlx::SqlitePool, board_id: &str) -> AppResult<crate::remote::joined::Joined> {
    crate::remote::joined::get(db, board_id).await.ok_or_else(|| crate::error::AppError::Invalid("Only a joined board has a host's agent to ask.".into()))
}
