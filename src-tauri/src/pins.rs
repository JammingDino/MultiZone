//! Pins (0.23.13): chats and boards kept at the top of the sidebar's Recent list. A pin is not activity: it changes
//! neither the time nor the order of anything else.

use crate::commands::now_ts;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, State};

/// `kind` is "chat" or "board". Pinning again keeps its place; a chat or board that isn't there is a 404.
pub async fn set(db: &SqlitePool, kind: &str, id: &str, pinned: bool) -> AppResult<()> {
    let table = if kind == "board" { "boards" } else { "chats" };
    if sqlx::query_scalar::<_, i64>(&format!("SELECT 1 FROM {table} WHERE id = ?1")).bind(id).fetch_optional(db).await?.is_none() {
        return Err(AppError::NotFound(format!("{kind} {id}")));
    }
    if pinned {
        sqlx::query("INSERT OR IGNORE INTO pins (kind, id, pinned_at) VALUES (?1, ?2, ?3)").bind(kind).bind(id).bind(now_ts()).execute(db).await?;
    } else {
        sqlx::query("DELETE FROM pins WHERE kind = ?1 AND id = ?2").bind(kind).bind(id).execute(db).await?;
    }
    Ok(())
}

#[tauri::command(root = "crate")]
pub async fn set_chat_pinned(app: AppHandle, state: State<'_, AppState>, chat_id: String, pinned: bool) -> AppResult<()> {
    set(&state.db, "chat", &chat_id, pinned).await?;
    let _ = app.emit("chats-changed", serde_json::json!({}));
    Ok(())
}

#[tauri::command(root = "crate")]
pub async fn set_board_pinned(app: AppHandle, state: State<'_, AppState>, board_id: String, pinned: bool) -> AppResult<()> {
    set(&state.db, "board", &board_id, pinned).await?;
    // Every window reads its list again; an open tab reads the board, finds the drawing it has, and keeps it.
    crate::commands::boards::announce(&app, &board_id, false, None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_pin_is_kept_shown_and_goes_with_what_it_pins() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 'C', 0, 5)").execute(&db).await.unwrap();
        let board = crate::commands::boards::create(&db, &serde_json::json!({ "title": "B" })).await.unwrap();
        set(&db, "chat", "c", true).await.unwrap();
        set(&db, "board", &board.id, true).await.unwrap();
        let chat = || async { sqlx::query_as::<_, crate::db::models::Chat>(&format!("SELECT {} FROM chats", crate::commands::chats::CHAT_COLS)).fetch_one(&db).await.unwrap() };
        let c = chat().await;
        assert!(c.pinned_at.is_some() && c.updated_at == 5);
        set(&db, "chat", "c", true).await.unwrap();
        assert_eq!(chat().await.pinned_at, c.pinned_at, "pinned again: it stays where it was");
        let listed = crate::commands::boards::list(&db, None).await.unwrap();
        assert!(listed[0].pinned_at.is_some() && listed[0].updated_at == board.updated_at);
        set(&db, "chat", "c", false).await.unwrap();
        assert!(chat().await.pinned_at.is_none());
        crate::commands::boards::delete(&db, &board.id).await.unwrap();
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM pins").fetch_one(&db).await.unwrap(), 0);
        assert!(set(&db, "chat", "nope", true).await.is_err());
    }
}
