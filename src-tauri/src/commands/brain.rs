//! Everything (the second brain, docs/SECOND_BRAIN.md): the Tauri surface over
//! [`crate::brain`]. Each command has a route under /api/brain.

use crate::brain::{self, Fact, Hit, PassSummary};
use crate::error::AppResult;
use crate::state::AppState;
use serde_json::Value;
use tauri::State;

/// Search every chat, board, memory and file. `kinds` is comma-separated
/// (chat,board,memory,file); `from`/`to` are ms since 1970; `sort` is
/// relevance or date. No `q`: the newest passages first.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn brain_search(
    state: State<'_, AppState>,
    q: Option<String>,
    kinds: Option<String>,
    from: Option<i64>,
    to: Option<i64>,
    project_id: Option<String>,
    sort: Option<String>,
    limit: Option<usize>,
) -> AppResult<Vec<Hit>> {
    let kinds = kinds.unwrap_or_default().split(',').map(str::trim).filter(|k| !k.is_empty()).map(String::from).collect();
    let q = brain::Query { q: q.unwrap_or_default(), kinds, from, to, project_id, sort, limit };
    brain::search(&state.db, &state.http, &q).await
}

#[tauri::command]
pub async fn brain_ask(state: State<'_, AppState>, question: String) -> AppResult<Value> {
    brain::ask(&state.db, &state.http, &question).await
}

#[tauri::command]
pub async fn brain_status(state: State<'_, AppState>) -> AppResult<Value> {
    brain::status(&state.db).await
}

/// Read the change log now. `full` empties the index first and reads it all.
#[tauri::command]
pub async fn brain_refresh(state: State<'_, AppState>, full: Option<bool>) -> AppResult<PassSummary> {
    if full == Some(true) {
        brain::reset(&state.db).await?;
    }
    brain::pass(&state.db, &state.http).await
}

#[tauri::command]
pub async fn brain_facts(state: State<'_, AppState>, kind: Option<String>, q: Option<String>) -> AppResult<Vec<Fact>> {
    brain::facts(&state.db, kind.as_deref().filter(|k| !k.is_empty()), q.as_deref()).await
}

#[tauri::command]
pub async fn brain_delete_fact(state: State<'_, AppState>, id: String) -> AppResult<()> {
    brain::delete_fact(&state.db, &id).await
}

/// Leave a chat or a project out of Everything (`excluded: true`), or let it back in.
#[tauri::command]
pub async fn brain_set_optout(state: State<'_, AppState>, kind: String, id: String, excluded: bool) -> AppResult<()> {
    brain::set_optout(&state.db, &kind, &id, excluded).await
}

/// The mailboxes that can be put in Everything, with their opt-in settings.
#[tauri::command]
pub async fn brain_mail_sources(state: State<'_, AppState>) -> AppResult<Value> {
    crate::brain_mail::sources(&state.db).await
}

/// Opt a mailbox in or out of Everything, or change its folder / from date / decisions switch.
#[tauri::command]
pub async fn brain_mail_set_source(state: State<'_, AppState>, id: String, enabled: bool, folder: Option<String>, from_date: Option<i64>, facts: Option<bool>) -> AppResult<()> {
    crate::brain_mail::set_source(&state.db, &crate::brain_mail::SourceInput { id, enabled, folder, from_date, facts: facts.unwrap_or(false) }).await
}

/// One indexed email, for the read view.
#[tauri::command]
pub async fn brain_mail_get(state: State<'_, AppState>, id: String) -> AppResult<Value> {
    crate::brain_mail::get(&state.db, &id).await
}
