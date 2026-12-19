//! Triggers and the Google connection, as the window and the API see them.
//! See `triggers` and `google`.

use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::triggers::{self, Trigger, TriggerInput, TriggerRun};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, State};

async fn changed(app: &AppHandle) {
    triggers::folder::sync(app).await;
    let _ = app.emit("triggers-changed", json!({}));
}

#[tauri::command]
pub async fn list_triggers(state: State<'_, AppState>) -> AppResult<Vec<Trigger>> {
    triggers::list(&state.db).await
}

#[tauri::command]
pub async fn upsert_trigger(app: AppHandle, state: State<'_, AppState>, trigger: TriggerInput) -> AppResult<Trigger> {
    let out = triggers::upsert(&state.db, trigger).await?;
    changed(&app).await;
    Ok(out)
}

#[tauri::command]
pub async fn delete_trigger(app: AppHandle, state: State<'_, AppState>, id: String) -> AppResult<()> {
    if !triggers::delete(&state.db, &id).await? {
        return Err(AppError::NotFound(format!("trigger {id}")));
    }
    changed(&app).await;
    Ok(())
}

/// Pause (false) or resume (true).
#[tauri::command]
pub async fn set_trigger_enabled(app: AppHandle, state: State<'_, AppState>, id: String, enabled: bool) -> AppResult<Trigger> {
    let out = triggers::set_enabled(&state.db, &id, enabled).await?;
    changed(&app).await;
    Ok(out)
}

/// Fire now, as if the event happened; `event` fills the prompt's fields.
#[tauri::command]
pub async fn fire_trigger(app: AppHandle, id: String, event: Option<Value>) -> AppResult<Value> {
    let event = event.filter(|e| e.is_object()).unwrap_or_else(|| json!({}));
    let run_id = triggers::fire(&app, &id, triggers::BY_HAND.into(), event, true).await?;
    Ok(json!({ "runId": run_id }))
}

/// The run history: one trigger's (`triggerId`), or all; `status: "waiting"`
/// for the approvals waiting on the user.
#[tauri::command]
pub async fn list_trigger_runs(
    state: State<'_, AppState>,
    trigger_id: Option<String>,
    status: Option<String>,
    limit: Option<i64>,
) -> AppResult<Vec<TriggerRun>> {
    triggers::runs(&state.db, trigger_id.as_deref(), status.as_deref(), limit.unwrap_or(50)).await
}

#[tauri::command]
pub async fn answer_trigger_approval(app: AppHandle, id: String, approve: bool, note: Option<String>, again: Option<bool>) -> AppResult<TriggerRun> {
    triggers::answer(&app, &id, approve, note, again.unwrap_or(false)).await
}

/// Retry a failed run from the step that failed (an automation frame's Retry).
#[tauri::command]
pub async fn retry_trigger_run(app: AppHandle, id: String) -> AppResult<TriggerRun> {
    triggers::retry(&app, &id).await
}

#[tauri::command]
pub async fn google_status(state: State<'_, AppState>) -> AppResult<Value> {
    crate::google::status(&state.db).await
}

/// Start a Google sign-in → {authUrl}. `open: false` doesn't open the browser.
#[tauri::command]
pub async fn google_connect(state: State<'_, AppState>, services: Option<Vec<String>>, open: Option<bool>) -> AppResult<Value> {
    crate::google::connect(state.db.clone(), state.http.clone(), services.unwrap_or_default(), open.unwrap_or(true)).await
}

#[tauri::command]
pub async fn google_disconnect(state: State<'_, AppState>) -> AppResult<()> {
    crate::google::disconnect(&state.db, &state.http).await
}
