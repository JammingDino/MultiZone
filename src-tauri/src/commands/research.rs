//! Research run commands (0.22.x). The engine is [`crate::research`].

use crate::error::AppResult;
use crate::research::{self, ResearchRun};
use crate::state::AppState;
use tauri::{AppHandle, Emitter, State};

/// Tell the window a run moved, on the same channel the turn reports it.
pub fn announce(app: &AppHandle, run: &ResearchRun) {
    let _ = app.emit("stream", serde_json::json!({ "chatId": run.chat_id, "event": { "type": "research", "run": run } }));
}

/// Arm a research run for the chat's next turn. The window sends the question
/// itself right after; `send` is the API's (it starts the turn there) and is
/// ignored here.
#[tauri::command(root = "crate")]
pub async fn start_research(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
    question: String,
    searches: Option<i64>,
    fetches: Option<i64>,
    team: Option<bool>,
    #[allow(unused_variables)] send: Option<bool>,
) -> AppResult<ResearchRun> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let live = state.active_streams.read().await.contains_key(&chat_id);
    let run = research::start(&state.db, &chat_id, &question, searches, fetches, team, live).await?;
    announce(&app, &run);
    Ok(run)
}

/// A chat's research runs, newest first.
#[tauri::command(root = "crate")]
pub async fn list_research(state: State<'_, AppState>, chat_id: String) -> AppResult<Vec<ResearchRun>> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    research::list(&state.db, &chat_id).await
}

/// Stop a run: a queued one never starts, a running one answers next step.
#[tauri::command(root = "crate")]
pub async fn stop_research(app: AppHandle, state: State<'_, AppState>, id: String) -> AppResult<ResearchRun> {
    let chat_id = research::get_open(&state.db, &id).await?.chat_id;
    let live = state.active_streams.read().await.contains_key(&chat_id);
    let run = research::stop(&state.db, &id, live).await?;
    announce(&app, &run);
    Ok(run)
}
