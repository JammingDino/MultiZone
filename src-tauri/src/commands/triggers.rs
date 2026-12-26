//! Triggers and the Google connection, as the window and the API see them.
//! See `triggers` and `google`.

use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::triggers::{self, Trigger, TriggerInput, TriggerRun};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};

pub(super) async fn changed(app: &AppHandle) {
    triggers::folder::sync(app).await;
    let _ = app.emit("schedules-changed", json!({}));
    let _ = app.emit("triggers-changed", json!({}));
}

/// The automations; with `all` the schedules too (kind `schedule`, `asSchedule`).
#[tauri::command(root = "crate")]
pub async fn list_triggers(state: State<'_, AppState>, all: Option<bool>) -> AppResult<Vec<Trigger>> {
    triggers::list(&state.db, all.unwrap_or(false)).await
}

#[tauri::command(root = "crate")]
pub async fn upsert_trigger(app: AppHandle, state: State<'_, AppState>, trigger: TriggerInput) -> AppResult<Trigger> {
    let out = triggers::upsert(&state.db, trigger).await?;
    changed(&app).await;
    Ok(out)
}

#[tauri::command(root = "crate")]
pub async fn delete_trigger(app: AppHandle, state: State<'_, AppState>, id: String) -> AppResult<()> {
    let chats = triggers::delete(&state.db, &id).await?.ok_or_else(|| AppError::NotFound(format!("trigger {id}")))?;
    for chat in chats {
        crate::commands::messages::cancel_chat(&app, &state.active_streams, &state.tool_approvals, &chat).await;
    }
    changed(&app).await;
    Ok(())
}

/// Pause (false) or resume (true).
#[tauri::command(root = "crate")]
pub async fn set_trigger_enabled(app: AppHandle, state: State<'_, AppState>, id: String, enabled: bool) -> AppResult<Trigger> {
    let out = triggers::set_enabled(&state.db, &id, enabled).await?;
    changed(&app).await;
    Ok(out)
}

/// Fire now, as if the event happened; `event` fills the prompt's fields. `ask` (Run once in the flow editor): it asks
/// before anything that sends, writes or runs a command, whatever its zones may do unasked.
#[tauri::command(root = "crate")]
pub async fn fire_trigger(app: AppHandle, state: State<'_, AppState>, id: String, event: Option<Value>, ask: Option<bool>) -> AppResult<Value> {
    let event = event.filter(|e| e.is_object()).unwrap_or_else(|| json!({}));
    let t = triggers::get(&state.db, &id).await?.ok_or_else(|| AppError::NotFound(format!("trigger {id}")))?;
    if let Some(m) = t.missing {
        return Err(AppError::Invalid(format!("Not yet: {m}")));
    }
    let source = if ask.unwrap_or(false) { triggers::ONCE } else { triggers::BY_HAND };
    let run_id = triggers::fire(&app, &id, source.into(), event, true).await?;
    Ok(json!({ "runId": run_id }))
}

/// The run history: one trigger's (`triggerId`), or all; `status: "waiting"`
/// for the approvals waiting on the user; `all`: the schedules' runs too.
#[tauri::command(root = "crate")]
pub async fn list_trigger_runs(
    state: State<'_, AppState>,
    trigger_id: Option<String>,
    status: Option<String>,
    limit: Option<i64>,
    all: Option<bool>,
) -> AppResult<Vec<TriggerRun>> {
    triggers::runs(&state.db, trigger_id.as_deref(), status.as_deref(), limit.unwrap_or(50), all.unwrap_or(false)).await
}

#[tauri::command(root = "crate")]
pub async fn answer_trigger_approval(app: AppHandle, id: String, approve: bool, note: Option<String>, again: Option<bool>, step: Option<usize>) -> AppResult<TriggerRun> {
    crate::chat_lock::results::ensure_run_open(&app.state::<AppState>().db, &id).await?;
    triggers::answer(&app, &id, approve, note, again.unwrap_or(false), step).await
}

/// Retry a failed run from the step that failed (Retry in the flow editor).
#[tauri::command(root = "crate")]
pub async fn retry_trigger_run(app: AppHandle, id: String) -> AppResult<TriggerRun> {
    crate::chat_lock::results::ensure_run_open(&app.state::<AppState>().db, &id).await?;
    triggers::retry(&app, &id).await
}

/// Stop a run: what it is doing now, also when that is waiting for a step's next try.
#[tauri::command(root = "crate")]
pub async fn stop_trigger_run(app: AppHandle, id: String) -> AppResult<TriggerRun> {
    let mut run = triggers::stop(&app, &id).await?;
    crate::chat_lock::results::hide_runs(&app.state::<AppState>().db, std::slice::from_mut(&mut run)).await?;
    Ok(run)
}

#[tauri::command(root = "crate")]
pub async fn google_status(state: State<'_, AppState>) -> AppResult<Value> {
    crate::google::status(&state.db).await
}

/// Start a Google sign-in → {authUrl}. `open: false` doesn't open the browser.
#[tauri::command(root = "crate")]
pub async fn google_connect(state: State<'_, AppState>, services: Option<Vec<String>>, open: Option<bool>) -> AppResult<Value> {
    crate::google::connect(state.db.clone(), state.http.clone(), services.unwrap_or_default(), open.unwrap_or(true)).await
}

#[tauri::command(root = "crate")]
pub async fn google_disconnect(state: State<'_, AppState>) -> AppResult<()> {
    crate::google::disconnect(&state.db, &state.http).await
}
