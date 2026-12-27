//! Compete run commands (0.23.3). The engine is [`crate::compete`].

use crate::compete::run;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use serde_json::Value;
use tauri::{AppHandle, State};

/// Arm a compete run for the chat's next message: the window sends the task
/// itself right after; `send` is the API's (it starts the turn there).
#[tauri::command(root = "crate")]
pub async fn start_compete(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
    task: String,
    #[allow(unused_variables)] send: Option<bool>,
) -> AppResult<Value> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let r = run::arm(&state.db, &chat_id, task.trim()).await?;
    run::announce(&app, &r);
    Ok(run::view(&r))
}

/// A chat's compete runs, newest first.
#[tauri::command(root = "crate")]
pub async fn list_compete(state: State<'_, AppState>, chat_id: String) -> AppResult<Vec<Value>> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    Ok(run::list(&state.db, &chat_id).await?.iter().map(run::view).collect())
}

/// One run.
#[tauri::command(root = "crate")]
pub async fn get_compete(state: State<'_, AppState>, id: String) -> AppResult<Value> {
    crate::chat_lock::ensure_row_open(&state.db, "compete_runs", &id).await?;
    Ok(run::view(&run::get(&state.db, &id).await?))
}

/// A candidate's diff, as a patch `git apply` takes.
#[tauri::command(root = "crate")]
pub async fn compete_diff(state: State<'_, AppState>, id: String, k: usize) -> AppResult<String> {
    crate::chat_lock::ensure_row_open(&state.db, "compete_runs", &id).await?;
    let r = run::get(&state.db, &id).await?;
    r.candidates.into_iter().find(|c| c.k == k).map(|c| c.diff).ok_or_else(|| AppError::NotFound(format!("candidate {k}")))
}

/// Stop a run: it ends, its copies go, and the lead's edits are released.
#[tauri::command(root = "crate")]
pub async fn stop_compete(app: AppHandle, state: State<'_, AppState>, id: String) -> AppResult<Value> {
    crate::chat_lock::ensure_row_open(&state.db, "compete_runs", &id).await?;
    Ok(run::view(&run::stop_by_user(&app, &id).await?))
}

/// Pick a candidate: apply a ranked run's, or swap an applied run's winner.
#[tauri::command(root = "crate")]
pub async fn pick_compete(app: AppHandle, state: State<'_, AppState>, id: String, candidate: usize, reason: Option<String>) -> AppResult<Value> {
    crate::chat_lock::ensure_row_open(&state.db, "compete_runs", &id).await?;
    let chat_id = run::get(&state.db, &id).await?.chat_id;
    let live = state.active_streams.read().await.contains_key(&chat_id);
    let r = run::repick(&state.db, &id, candidate, reason.as_deref(), live).await?;
    run::announce(&app, &r);
    Ok(run::view(&r))
}
