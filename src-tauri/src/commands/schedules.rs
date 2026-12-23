//! Scheduled runs, as the window and the API see them (0.18). See `schedule`.

use crate::error::{AppError, AppResult};
use crate::schedule::{self, ScheduleInput, ScheduledRun};
use crate::state::AppState;
use tauri::{AppHandle, Emitter, State};

fn changed(app: &AppHandle) {
    let _ = app.emit("schedules-changed", serde_json::json!({}));
    let _ = app.emit("triggers-changed", serde_json::json!({}));
}

#[tauri::command(root = "crate")]
pub async fn list_scheduled_runs(state: State<'_, AppState>) -> AppResult<Vec<ScheduledRun>> {
    Ok(schedule::list(&state.db).await?.into_iter().map(schedule::ScheduledRun::presented).collect())
}

#[tauri::command(root = "crate")]
pub async fn upsert_scheduled_run(
    app: AppHandle,
    state: State<'_, AppState>,
    run: ScheduleInput,
) -> AppResult<ScheduledRun> {
    let out = schedule::upsert(&state.db, run).await?;
    changed(&app);
    Ok(out.presented())
}

#[tauri::command(root = "crate")]
pub async fn delete_scheduled_run(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> AppResult<()> {
    // A 404 for a run that isn't there, like every other missing row (e85e752).
    if !schedule::delete(&state.db, &id).await? {
        return Err(AppError::NotFound(format!("scheduled run {id}")));
    }
    changed(&app);
    Ok(())
}

/// Fire a run now without touching its schedule. Returns once it has started;
/// the turn itself runs detached, like any scheduled firing.
#[tauri::command(root = "crate")]
pub async fn run_scheduled_now(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> AppResult<()> {
    schedule::get(&state.db, &id).await?.ok_or_else(|| AppError::NotFound(format!("scheduled run {id}")))?;
    crate::triggers::fire(&app, &id, crate::triggers::BY_HAND.into(), serde_json::json!({}), true).await?;
    Ok(())
}
