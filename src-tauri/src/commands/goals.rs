//! Goals, as the window and the API see them. The engine is [`crate::goals`].

use crate::error::{AppError, AppResult};
use crate::goals::{self, GoalCard, GoalInput, GoalItem};
use crate::state::AppState;
use serde_json::Value;
use tauri::{AppHandle, Manager, State};

/// What shows a goal's work or goes on with it needs the chat it leads open, as that chat does. Pausing it doesn't.
async fn ensure_open(app: &AppHandle, goal: &str) -> AppResult<()> {
    crate::chat_lock::results::ensure_goal_open(&app.state::<AppState>().db, goal).await
}

/// Every goal, newest first, with item and open-card counts and the spend.
#[tauri::command(root = "crate")]
pub async fn list_goals(state: State<'_, AppState>) -> AppResult<Vec<Value>> {
    let mut out = Vec::new();
    for g in goals::list(&state.db).await? {
        out.push(goals::summary(&state.db, &g).await?);
    }
    Ok(out)
}

/// One goal with its plan (items), its workers (each item's branch, worktree and chat), its cards and its spend.
#[tauri::command(root = "crate")]
pub async fn get_goal(state: State<'_, AppState>, id: String) -> AppResult<Value> {
    goals::view(&state.db, &goals::get(&state.db, &id).await?).await
}

/// Estimate a plan before it starts, from finished items like each one (read-only).
#[tauri::command(root = "crate")]
pub async fn estimate_goal(state: State<'_, AppState>, plan: Value) -> AppResult<Value> {
    crate::goal_estimate::for_plan(&state.db, &plan).await
}

/// The week's numbers for every goal (`week` like 2026-W51; none = this week). Read-only.
#[tauri::command(root = "crate")]
pub async fn goals_summary(state: State<'_, AppState>, week: Option<String>) -> AppResult<Value> {
    crate::goal_week::summary(&state.db, None, week.as_deref()).await
}

/// The same for one goal.
#[tauri::command(root = "crate")]
pub async fn goal_summary(state: State<'_, AppState>, id: String, week: Option<String>) -> AppResult<Value> {
    goals::get(&state.db, &id).await?;
    crate::goal_week::summary(&state.db, Some(&id), week.as_deref()).await
}

#[tauri::command(root = "crate")]
pub async fn list_goal_templates(state: State<'_, AppState>) -> AppResult<Vec<Value>> {
    let mut out = Vec::new();
    for t in crate::goal_templates::list(&state.db).await? {
        out.push(crate::goal_templates::view(&state.db, &t).await);
    }
    Ok(out)
}

#[tauri::command(root = "crate")]
pub async fn create_goal_template(state: State<'_, AppState>, template: Value) -> AppResult<Value> {
    let t = crate::goal_templates::create(&state.db, &template).await?;
    Ok(crate::goal_templates::view(&state.db, &t).await)
}

#[tauri::command(root = "crate")]
pub async fn update_goal_template(state: State<'_, AppState>, id: String, template: Value) -> AppResult<Value> {
    let t = crate::goal_templates::update(&state.db, &id, &template).await?;
    Ok(crate::goal_templates::view(&state.db, &t).await)
}

#[tauri::command(root = "crate")]
pub async fn delete_goal_template(state: State<'_, AppState>, id: String) -> AppResult<()> {
    crate::goal_templates::delete(&state.db, &id).await
}

/// Keep a goal as a template: its form and the plan's item titles.
#[tauri::command(root = "crate")]
pub async fn save_goal_template(state: State<'_, AppState>, id: String, name: String, keep_folder: Option<bool>) -> AppResult<Value> {
    let t = crate::goal_templates::save_goal(&state.db, &id, &name, keep_folder.unwrap_or(false)).await?;
    Ok(crate::goal_templates::view(&state.db, &t).await)
}

#[tauri::command(root = "crate")]
pub async fn create_goal(app: AppHandle, state: State<'_, AppState>, goal: GoalInput) -> AppResult<Value> {
    let g = goals::create(&app, goal).await?;
    goals::view(&state.db, &g).await
}

#[tauri::command(root = "crate")]
pub async fn pause_goal(app: AppHandle, id: String) -> AppResult<goals::Goal> {
    goals::pause(&app, &id).await
}

#[tauri::command(root = "crate")]
pub async fn resume_goal(app: AppHandle, id: String, cap_usd: Option<f64>) -> AppResult<goals::Goal> {
    ensure_open(&app, &id).await?;
    goals::resume(&app, &id, cap_usd).await
}

#[tauri::command(root = "crate")]
pub async fn cancel_goal(app: AppHandle, id: String) -> AppResult<goals::Goal> {
    ensure_open(&app, &id).await?;
    goals::cancel(&app, &id).await
}

#[tauri::command(root = "crate")]
pub async fn delete_goal(app: AppHandle, id: String, delete_board: Option<bool>) -> AppResult<()> {
    ensure_open(&app, &id).await?;
    goals::delete(&app, &id, delete_board.unwrap_or(false)).await
}

/// Check in now, outside the clock. Returns once it has started.
#[tauri::command(root = "crate")]
pub async fn check_in_goal(app: AppHandle, state: State<'_, AppState>, id: String) -> AppResult<()> {
    ensure_open(&app, &id).await?;
    let status = goals::get(&state.db, &id).await?.status;
    if !matches!(status.as_str(), "planning" | "running") {
        return Err(AppError::Invalid(format!("the goal is {status}, so there is nothing to check in on: only one that is planning or running reads its board")));
    }
    tauri::async_runtime::spawn(async move {
        if let Err(e) = goals::check_in(&app, &id, true).await {
            tracing::warn!("goal {id} check-in: {e}");
        }
    });
    Ok(())
}

/// Replace the items not yet started (the user's edit of the plan).
#[tauri::command(root = "crate")]
pub async fn set_goal_items(app: AppHandle, id: String, items: Vec<Value>) -> AppResult<Vec<GoalItem>> {
    ensure_open(&app, &id).await?;
    goals::set_items(&app, &id, &items).await
}

/// Rate (1-10), tick or comment on a card; it reaches the lead at the next check-in.
#[tauri::command(root = "crate")]
pub async fn answer_goal_card(app: AppHandle, id: String, rating: Option<i64>, ticked: Option<bool>, comment: Option<String>, waiting: Option<bool>) -> AppResult<GoalCard> {
    if let Some(goal) = sqlx::query_scalar::<_, String>("SELECT goal_id FROM goal_cards WHERE id = ?1").bind(&id).fetch_optional(&app.state::<AppState>().db).await? {
        ensure_open(&app, &goal).await?;
    }
    goals::answer_card(&app, &id, rating, ticked, comment, waiting.unwrap_or(false)).await
}

/// A failed item back to pending, to start again when a worker is free (Retry on its card).
#[tauri::command(root = "crate")]
pub async fn retry_goal_item(app: AppHandle, id: String, item_id: String, cap_usd: Option<f64>) -> AppResult<GoalItem> {
    ensure_open(&app, &id).await?;
    goals::retry_item(&app, &id, &item_id, cap_usd).await
}

/// What a goal's workers changed in its copy of the user's folder (files, lines, the patch).
#[tauri::command(root = "crate")]
pub async fn goal_changes(app: AppHandle, id: String) -> AppResult<Value> {
    ensure_open(&app, &id).await?;
    goals::changes(&app, &id).await
}

/// Apply those changes to the user's folder: the user's own yes. `tree`: the one `goal_changes` gave, refused when the copy changed since.
#[tauri::command(root = "crate")]
pub async fn apply_goal_changes(app: AppHandle, id: String, tree: Option<String>) -> AppResult<Value> {
    ensure_open(&app, &id).await?;
    goals::apply_changes(&app, &id, tree.as_deref()).await
}

/// What Merge would do for a finished code goal: `{into, from, files, merged}`.
#[tauri::command(root = "crate")]
pub async fn goal_merge_preview(app: AppHandle, id: String) -> AppResult<Value> {
    ensure_open(&app, &id).await?;
    goals::merge_preview(&app, &id).await
}

/// Merge a finished code goal's branch into the branch it started from, in the user's folder: the user's own yes.
#[tauri::command(root = "crate")]
pub async fn merge_goal(app: AppHandle, id: String) -> AppResult<Value> {
    ensure_open(&app, &id).await?;
    goals::merge_goal(&app, &id).await
}
