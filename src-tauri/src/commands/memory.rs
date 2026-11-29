use crate::commands::now_ts;
use crate::db::models::Memory;
use crate::error::AppResult;
use crate::state::AppState;
use crate::tools::memory::MEMORY_COLS;
use serde::{Deserialize, Serialize};
use tauri::State;

/// Every memory entry across all scopes — backs the settings viewer. Pinned
/// first, then what the user stated, then newest. With `query`, only entries
/// sharing a word with it, best match first. Scope/owner names are resolved
/// client-side from existing collections.
#[tauri::command]
pub async fn list_memories(state: State<'_, AppState>, query: Option<String>) -> AppResult<Vec<Memory>> {
    let rows = sqlx::query_as::<_, Memory>(&format!(
        "SELECT {MEMORY_COLS} FROM memories
         ORDER BY pinned DESC, (source = 'user') DESC, updated_at DESC"
    ))
    .fetch_all(&state.db)
    .await?;
    Ok(match query.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
        Some(q) => crate::tools::memory::search(rows, q),
        None => rows,
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryInput {
    pub id: Option<String>,
    /// "global" | "project" | "chat"
    pub scope: String,
    pub scope_id: Option<String>,
    pub content: String,
    /// Left as it is when omitted.
    pub pinned: Option<bool>,
    /// "user" (the default: an edit is the user's word) or "model", which the
    /// chat's Undo uses to put a memory back exactly as it was.
    pub source: Option<String>,
}

async fn fetch(state: &AppState, id: &str) -> AppResult<Memory> {
    Ok(sqlx::query_as::<_, Memory>(&format!("SELECT {MEMORY_COLS} FROM memories WHERE id = ?1"))
        .bind(id)
        .fetch_one(&state.db)
        .await?)
}

/// Create or edit a memory entry from the viewer or the API. Anything written
/// here is the user's own word, so it is `source = 'user'`. Tools use the
/// dedicated `save_memory` handler instead (dedupe and the per-scope cap).
#[tauri::command]
pub async fn upsert_memory(state: State<'_, AppState>, memory: MemoryInput) -> AppResult<Memory> {
    let source = memory.source.as_deref().unwrap_or("user");
    if !matches!(source, "user" | "model") {
        return Err(crate::error::AppError::Invalid(format!("source must be user or model, not {source}")));
    }
    let id = crate::commands::id_or_new(memory.id);
    let now = now_ts();
    let scope_id = match memory.scope.as_str() {
        "global" => None,
        _ => memory.scope_id,
    };
    sqlx::query(
        "INSERT INTO memories (id, scope, scope_id, content, created_at, updated_at, pinned, source)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5, COALESCE(?6, 0), ?7)
         ON CONFLICT(id) DO UPDATE SET
           scope = excluded.scope,
           scope_id = excluded.scope_id,
           content = excluded.content,
           updated_at = excluded.updated_at,
           pinned = COALESCE(?6, pinned),
           source = ?7",
    )
    .bind(&id)
    .bind(&memory.scope)
    .bind(&scope_id)
    .bind(&memory.content)
    .bind(now)
    .bind(memory.pinned)
    .bind(source)
    .execute(&state.db)
    .await?;
    fetch(&state, &id).await
}

/// Pin a memory (shown every turn, in the system prompt) or unpin it (recalled
/// only when a message is about it).
#[tauri::command]
pub async fn pin_memory(state: State<'_, AppState>, id: String, pinned: bool) -> AppResult<Memory> {
    sqlx::query("UPDATE memories SET pinned = ?2, updated_at = ?3 WHERE id = ?1")
        .bind(&id)
        .bind(pinned)
        .bind(now_ts())
        .execute(&state.db)
        .await?;
    fetch(&state, &id).await
}

#[tauri::command]
pub async fn delete_memory(state: State<'_, AppState>, id: String) -> AppResult<()> {
    sqlx::query("DELETE FROM memories WHERE id = ?1")
        .bind(&id)
        .execute(&state.db)
        .await?;
    Ok(())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecalledMemory {
    #[serde(flatten)]
    pub memory: Memory,
    pub tokens: i64,
}

/// What a turn in this chat would carry from memory.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryRecall {
    /// The text ranked against: `query`, or the chat's latest user message.
    pub query: String,
    pub budget: i64,
    pub pinned_tokens: i64,
    pub recalled_tokens: i64,
    pub pinned: Vec<RecalledMemory>,
    pub recalled: Vec<RecalledMemory>,
    pub left_out: usize,
}

/// Run recall for a chat — the same selection the next turn makes, so the
/// caller can see what would be included and what it costs.
#[tauri::command]
pub async fn recall_memories(
    state: State<'_, AppState>,
    chat_id: String,
    query: Option<String>,
) -> AppResult<MemoryRecall> {
    let query = match query.filter(|q| !q.trim().is_empty()) {
        Some(q) => q,
        None => crate::commands::messages::latest_user_text(&state.db, &chat_id).await,
    };
    let r = crate::tools::memory::recall(&state.db, &chat_id, &query).await?;
    let wrap = |v: Vec<(Memory, i64)>| {
        v.into_iter().map(|(memory, tokens)| RecalledMemory { memory, tokens }).collect()
    };
    Ok(MemoryRecall {
        query,
        budget: r.budget,
        pinned_tokens: r.pinned_tokens,
        recalled_tokens: r.recalled_tokens,
        left_out: r.left_out,
        pinned: wrap(r.pinned),
        recalled: wrap(r.recalled),
    })
}
