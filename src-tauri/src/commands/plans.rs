//! Plan mode and plan artifacts, from the frontend's side (0.12.0).
//!
//! The mode is a per-chat toggle either the user or the model can move; the
//! plan is a row the user edits before agreeing to it. Approval is the only
//! path out of a draft that ends with work happening — rejecting keeps the chat
//! in plan mode with the model's next turn spent revising, which is what makes
//! "no, but" cheaper than cancelling the whole thing.

use crate::error::AppResult;
use crate::plans::{self, Plan, PlanStep};
use crate::state::AppState;
use serde_json::Value;
use tauri::State;

#[tauri::command(root = "crate")]
pub async fn set_chat_plan_mode(
    state: State<'_, AppState>,
    chat_id: String,
    on: bool,
) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    plans::set_plan_mode(&state.db, &chat_id, on).await?;
    crate::events::record(
        &state.db,
        &chat_id,
        None,
        None,
        "plan_mode",
        if on { "You turned plan mode on" } else { "You turned plan mode off" },
        None,
    )
    .await;
    Ok(())
}

/// This chat's own answer to "may the model enter plan mode by itself"
/// (0.22.1): "auto", "ask", "manual", or null to inherit the project's and
/// then the app's `planEntry`.
#[tauri::command(root = "crate")]
pub async fn set_chat_plan_entry(
    state: State<'_, AppState>,
    chat_id: String,
    entry: Option<String>,
) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let entry = entry.filter(|e| !e.is_empty());
    if let Some(e) = entry.as_deref() {
        if plans::PlanEntry::from_key(e).is_none() {
            return Err(crate::error::AppError::Invalid(
                "entry must be \"auto\", \"ask\", \"manual\" or null".into(),
            ));
        }
    }
    if !plans::set_plan_entry(&state.db, &chat_id, entry.as_deref()).await? {
        return Err(crate::error::AppError::NotFound(format!("chat {chat_id}")));
    }
    Ok(())
}

#[tauri::command(root = "crate")]
pub async fn list_plans(state: State<'_, AppState>, chat_id: String) -> AppResult<Vec<Plan>> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    plans::list_for_chat(&state.db, &chat_id).await
}

/// One plan by id (the API had only the per-chat lists).
#[tauri::command(root = "crate")]
pub async fn get_plan(state: State<'_, AppState>, plan_id: String) -> AppResult<Plan> {
    let plan = plans::get(&state.db, &plan_id).await?;
    crate::chat_lock::ensure_open(&state.db, &plan.chat_id).await?;
    Ok(plan)
}

/// The plan waiting on the user in this chat, if any. The chat can be reopened
/// days later and still find its unanswered plan, which a widget rendered only
/// from the live stream could not.
#[tauri::command(root = "crate")]
pub async fn pending_plan(state: State<'_, AppState>, chat_id: String) -> AppResult<Option<Plan>> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    Ok(plans::pending_draft(&state.db, &chat_id).await)
}

/// Approve a plan — optionally the user's edited version of it.
///
/// `steps` arrives as the raw JSON the editor produced and is sanitised here
/// rather than trusted: it is the same shape the model sends, and the same
/// normalisation (unknown risk, empty step, thirty-first entry) should apply
/// whichever end it came from.
#[tauri::command(root = "crate")]
pub async fn approve_plan(
    state: State<'_, AppState>,
    plan_id: String,
    steps: Option<Vec<Value>>,
    edited: bool,
) -> AppResult<Plan> {
    let parsed: Option<Vec<PlanStep>> = steps.as_ref().map(|s| plans::sanitize_steps(s));
    crate::chat_lock::ensure_open(&state.db, &plans::get(&state.db, &plan_id).await?.chat_id).await?;
    let plan = plans::approve(&state.db, &plan_id, parsed.as_deref(), edited).await?;
    crate::events::record(
        &state.db,
        &plan.chat_id,
        None,
        plan.zone_id.as_deref(),
        "plan_approved",
        if edited {
            format!("You approved an edited version of “{}”{}", plan.title, plans::skipped_note(&plan))
        } else {
            format!("You approved “{}”{}", plan.title, plans::skipped_note(&plan))
        },
        Some(plan.to_json()),
    )
    .await;
    Ok(plan)
}

/// Turn a plan down. The chat stays in plan mode: the user's objection is the
/// next message, and the model revises rather than starting again from nothing.
#[tauri::command(root = "crate")]
pub async fn reject_plan(state: State<'_, AppState>, plan_id: String) -> AppResult<()> {
    let plan = plans::get(&state.db, &plan_id).await?;
    crate::chat_lock::ensure_open(&state.db, &plan.chat_id).await?;
    if plan.status == "rejected" {
        return Ok(());
    }
    plans::reject(&state.db, &plan_id).await?;
    crate::events::record(
        &state.db,
        &plan.chat_id,
        None,
        plan.zone_id.as_deref(),
        "plan_rejected",
        format!("You turned down “{}” — still planning", plan.title),
        None,
    )
    .await;
    Ok(())
}

/// "Discard plan" (BU 4): decline the waiting plan and leave plan mode.
#[tauri::command(root = "crate")]
pub async fn discard_plan(state: State<'_, AppState>, plan_id: String) -> AppResult<Plan> {
    let plan = plans::get(&state.db, &plan_id).await?;
    crate::chat_lock::ensure_open(&state.db, &plan.chat_id).await?;
    let plan = plans::discard(&state.db, &plan_id).await?;
    crate::events::record(
        &state.db,
        &plan.chat_id,
        None,
        plan.zone_id.as_deref(),
        "plan_rejected",
        format!("You discarded “{}”", plan.title),
        None,
    )
    .await;
    Ok(plan)
}

/// "Continue" on a plan a turn left unfinished: it is the next turn's task list
/// again. Nothing runs until a message follows, as with approving.
#[tauri::command(root = "crate")]
pub async fn continue_plan(state: State<'_, AppState>, plan_id: String) -> AppResult<Plan> {
    let plan = plans::get(&state.db, &plan_id).await?;
    crate::chat_lock::ensure_open(&state.db, &plan.chat_id).await?;
    plans::resume_plan(&state.db, &plan_id).await
}

/// Rewrite a plan's steps without changing its status — the user striking or
/// adding a step mid-run (0.12.1).
#[tauri::command(root = "crate")]
pub async fn update_plan_steps(
    state: State<'_, AppState>,
    plan_id: String,
    steps: Vec<Value>,
) -> AppResult<Plan> {
    let parsed = plans::sanitize_steps(&steps);
    let current = plans::get(&state.db, &plan_id).await?;
    crate::chat_lock::ensure_open(&state.db, &current.chat_id).await?;
    let before = current.parsed_steps().len();
    plans::rewrite_steps(&state.db, &plan_id, &parsed).await?;
    // An edit to a plan still waiting is the user's version of it (0.22.1:
    // the plan strip saves as it goes), so approving it later — by button or
    // in words — says the model is held to edited steps.
    sqlx::query("UPDATE plans SET edited_by_user = 1 WHERE id = ?1 AND status = 'draft'")
        .bind(&plan_id)
        .execute(&state.db)
        .await?;
    let plan = plans::get(&state.db, &plan_id).await?;
    crate::events::record(
        &state.db,
        &plan.chat_id,
        None,
        plan.zone_id.as_deref(),
        "plan_edit",
        if parsed.len() > before {
            "You added a step to the plan"
        } else if parsed.len() < before {
            "You removed a step from the plan"
        } else {
            "You edited the plan"
        },
        Some(plan.to_json()),
    )
    .await;
    Ok(plan)
}

/// Skip a step of a plan, or bring it back ({skip}): shown as skipped and not run (BU 1).
#[tauri::command(root = "crate")]
pub async fn skip_plan_step(
    state: State<'_, AppState>,
    plan_id: String,
    step_id: String,
    skip: bool,
) -> AppResult<Plan> {
    crate::chat_lock::ensure_open(&state.db, &plans::get(&state.db, &plan_id).await?.chat_id).await?;
    let plan = plans::set_step_skipped(&state.db, &plan_id, &step_id, skip).await?;
    let name = plan.parsed_steps().into_iter().find(|s| s.id == step_id).map(|s| s.step).unwrap_or_default();
    crate::events::record(
        &state.db,
        &plan.chat_id,
        None,
        plan.zone_id.as_deref(),
        "plan_edit",
        if skip { format!("You skipped “{name}”") } else { format!("You brought back “{name}”") },
        Some(plan.to_json()),
    )
    .await;
    Ok(plan)
}

/// "Finish the step you are on, then stop" (0.12.1) — the control that sits
/// between letting a run finish and cancelling it, which until now was the only
/// option and threw away everything in flight.
#[tauri::command(root = "crate")]
pub async fn request_plan_stop(state: State<'_, AppState>, plan_id: String) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &plans::get(&state.db, &plan_id).await?.chat_id).await?;
    plans::request_stop(&state.db, &plan_id).await?;
    if let Ok(plan) = plans::get(&state.db, &plan_id).await {
        crate::events::record(
            &state.db,
            &plan.chat_id,
            None,
            plan.zone_id.as_deref(),
            "plan_stop",
            "You asked the run to stop after the current step",
            None,
        )
        .await;
    }
    Ok(())
}

/// A chat's plans and those of every subchat under it — a Multizone leader's
/// plan and its sub-agents' in one list, which the UI renders as a tree.
#[tauri::command(root = "crate")]
pub async fn plan_tree(state: State<'_, AppState>, chat_id: String) -> AppResult<Vec<Plan>> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    plans::tree_for_chat(&state.db, &chat_id).await
}

/// The chat's event log — the ordered record a replay steps through (0.12.2).
#[tauri::command(root = "crate")]
pub async fn list_session_events(
    state: State<'_, AppState>,
    chat_id: String,
    limit: Option<i64>,
    kind: Option<String>,
) -> AppResult<Vec<crate::events::SessionEvent>> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    crate::events::list(&state.db, &chat_id, limit, kind.as_deref()).await
}
