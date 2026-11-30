use crate::commands::now_ts;
use crate::db::models::Memory;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::tools::memory::{stored_scope, visible_sql, MEMORY_COLS};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tauri::State;

/// Every memory entry across all scopes — backs the settings viewer — less
/// what a locked chat the caller hasn't opened keeps hidden. Pinned first,
/// then what the user stated, then newest. With `query`, only entries sharing
/// a word with it, best match first. Scope/owner names are resolved
/// client-side from existing collections.
#[tauri::command]
pub async fn list_memories(state: State<'_, AppState>, query: Option<String>) -> AppResult<Vec<Memory>> {
    list(&state.db, query.as_deref()).await
}

async fn list(db: &SqlitePool, query: Option<&str>) -> AppResult<Vec<Memory>> {
    let rows = sqlx::query_as::<_, Memory>(&format!(
        "SELECT {MEMORY_COLS} FROM memories WHERE {}
         ORDER BY pinned DESC, (source = 'user') DESC, updated_at DESC",
        visible_sql(1)
    ))
    .bind(crate::chat_lock::hidden_chats_json(db).await?)
    .fetch_all(db)
    .await?;
    Ok(match query.map(str::trim).filter(|q| !q.is_empty()) {
        Some(q) => crate::tools::memory::search(rows, q),
        None => rows,
    })
}

/// Refuse to touch a memory a locked chat keeps hidden — as if it weren't
/// there, so the refusal says nothing about it.
async fn ensure_visible(db: &SqlitePool, id: &str) -> AppResult<()> {
    let hidden: bool = sqlx::query_scalar(&format!(
        "SELECT EXISTS(SELECT 1 FROM memories WHERE id = ?1 AND NOT ({}))",
        visible_sql(2)
    ))
    .bind(id)
    .bind(crate::chat_lock::hidden_chats_json(db).await?)
    .fetch_one(db)
    .await?;
    if hidden {
        return Err(AppError::NotFound(format!("memory {id}")));
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryInput {
    pub id: Option<String>,
    /// "global" (or "app") | "project" | "chat"
    pub scope: String,
    pub scope_id: Option<String>,
    pub content: String,
    /// Left as it is when omitted.
    pub pinned: Option<bool>,
    /// "user" (the default: an edit is the user's word) or "model", which the
    /// chat's Undo uses to put a memory back exactly as it was.
    pub source: Option<String>,
    /// The chat it was remembered in; kept as it is when omitted. The chat's
    /// Undo passes it back so a restored memory stays behind that chat's lock.
    pub origin_chat_id: Option<String>,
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
    let Some(scope) = stored_scope(&memory.scope) else {
        return Err(AppError::Invalid(format!("scope must be app, project or chat, not {}", memory.scope)));
    };
    let id = crate::commands::id_or_new(memory.id);
    ensure_visible(&state.db, &id).await?;
    let now = now_ts();
    let scope_id = match scope {
        "global" => None,
        _ => memory.scope_id,
    };
    sqlx::query(
        "INSERT INTO memories (id, scope, scope_id, content, created_at, updated_at, pinned, source, origin_chat_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5, COALESCE(?6, 0), ?7, ?8)
         ON CONFLICT(id) DO UPDATE SET
           scope = excluded.scope,
           scope_id = excluded.scope_id,
           content = excluded.content,
           updated_at = excluded.updated_at,
           pinned = COALESCE(?6, pinned),
           source = ?7,
           origin_chat_id = COALESCE(?8, origin_chat_id)",
    )
    .bind(&id)
    .bind(scope)
    .bind(&scope_id)
    .bind(&memory.content)
    .bind(now)
    .bind(memory.pinned)
    .bind(source)
    .bind(&memory.origin_chat_id)
    .execute(&state.db)
    .await?;
    fetch(&state, &id).await
}

/// Move a memory to another scope — the user's call, after the model picked
/// one: "app" (every chat), "project" with `scope_id` a project, or "chat"
/// with `scope_id` a chat. Where it was remembered stays recorded, so a fact
/// from a locked chat stays behind that chat's lock wherever it goes.
#[tauri::command]
pub async fn move_memory(
    state: State<'_, AppState>,
    id: String,
    scope: String,
    scope_id: Option<String>,
) -> AppResult<Memory> {
    move_to(&state.db, &id, &scope, scope_id.as_deref()).await?;
    fetch(&state, &id).await
}

async fn move_to(db: &SqlitePool, id: &str, scope: &str, scope_id: Option<&str>) -> AppResult<()> {
    ensure_visible(db, id).await?;
    let scope = stored_scope(scope)
        .ok_or_else(|| AppError::Invalid(format!("scope must be app, project or chat, not {scope}")))?;
    let scope_id = match (scope, scope_id.map(str::trim).filter(|s| !s.is_empty())) {
        ("global", _) => None,
        ("project", Some(p)) => {
            let found: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM projects WHERE id = ?1)")
                .bind(p)
                .fetch_one(db)
                .await?;
            if !found {
                return Err(AppError::NotFound(format!("project {p}")));
            }
            Some(p)
        }
        (s, None) => return Err(AppError::Invalid(format!("moving a memory to {s} needs scopeId"))),
        // stored_scope leaves only "chat" here.
        (_, Some(c)) => {
            let found: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM chats WHERE id = ?1)")
                .bind(c)
                .fetch_one(db)
                .await?;
            if !found {
                return Err(AppError::NotFound(format!("chat {c}")));
            }
            // Into a chat the caller can't open, it would vanish from their view.
            crate::chat_lock::ensure_open(db, c).await?;
            Some(c)
        }
    };
    // Out of a chat, that chat becomes its origin if it had none (one the user
    // typed in): it keeps that chat's lock, and can be moved back to it.
    let done = sqlx::query(
        "UPDATE memories SET scope = ?2, scope_id = ?3, updated_at = ?4,
           origin_chat_id = COALESCE(origin_chat_id, CASE WHEN scope = 'chat' THEN scope_id END)
         WHERE id = ?1",
    )
        .bind(id)
        .bind(scope)
        .bind(scope_id)
        .bind(now_ts())
        .execute(db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("memory {id}")));
    }
    Ok(())
}

/// Pin a memory (shown every turn, in the system prompt) or unpin it (recalled
/// only when a message is about it).
#[tauri::command]
pub async fn pin_memory(state: State<'_, AppState>, id: String, pinned: bool) -> AppResult<Memory> {
    ensure_visible(&state.db, &id).await?;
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
    ensure_visible(&state.db, &id).await?;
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
    // Its latest message is the query: not for a chat the caller can't open.
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    async fn pool() -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for sql in [
            "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p1', 'One', 1, 1), ('p2', 'Two', 1, 1)",
            "INSERT INTO chats (id, title, project_id, created_at, updated_at) VALUES ('a', 'A', 'p1', 1, 1), ('c', 'C', 'p2', 1, 1)",
            "INSERT INTO chats (id, title, project_id, lock_kind, created_at, updated_at) VALUES ('mv-locked', 'L', 'p1', 'chat', 1, 1)",
        ] {
            sqlx::query(sql).execute(&db).await.unwrap();
        }
        db
    }

    async fn saved(db: &SqlitePool, chat: &str, content: &str, scope: &str) -> String {
        let r: serde_json::Value = serde_json::from_str(
            &crate::tools::memory::save(&json!({"content": content, "scope": scope}), db, chat).await.unwrap(),
        )
        .unwrap();
        r["id"].as_str().unwrap().to_string()
    }

    async fn row(db: &SqlitePool, id: &str) -> Memory {
        sqlx::query_as::<_, Memory>(&format!("SELECT {MEMORY_COLS} FROM memories WHERE id = ?1"))
            .bind(id)
            .fetch_one(db)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn the_user_moves_a_memory_between_scopes() {
        let db = pool().await;
        let id = saved(&db, "a", "Deploys go through staging", "chat").await;
        move_to(&db, &id, "project", Some("p2")).await.unwrap();
        let m = row(&db, &id).await;
        assert_eq!((m.scope.as_str(), m.scope_id.as_deref()), ("project", Some("p2")));
        let in_c = crate::tools::memory::applicable(&db, "c").await.unwrap();
        assert!(in_c.iter().any(|m| m.id == id), "now project two's");
        assert!(crate::tools::memory::applicable(&db, "a").await.unwrap().is_empty(), "and no longer chat a's");

        move_to(&db, &id, "app", Some("ignored")).await.unwrap();
        let m = row(&db, &id).await;
        assert_eq!((m.scope.as_str(), m.scope_id), ("global", None));
        move_to(&db, &id, "chat", Some("c")).await.unwrap();
        assert_eq!(row(&db, &id).await.scope_id.as_deref(), Some("c"));
        assert_eq!(row(&db, &id).await.origin_chat_id.as_deref(), Some("a"), "where it was learnt stays recorded");

        assert!(move_to(&db, &id, "project", None).await.is_err(), "a project needs its id");
        assert!(move_to(&db, &id, "project", Some("nope")).await.is_err());
        assert!(move_to(&db, &id, "chat", Some("nope")).await.is_err());
        assert!(move_to(&db, &id, "everywhere", None).await.is_err());
        assert!(move_to(&db, &id, "chat", Some("mv-locked")).await.is_err(), "not into a chat you can't open");
    }

    #[tokio::test]
    async fn the_manager_lists_everything_but_what_a_locked_chat_hides() {
        let db = pool().await;
        let mine = saved(&db, "a", "Chat a is about the login page", "chat").await;
        let theirs = saved(&db, "c", "Project two runs Postgres", "project").await;
        let hidden = saved(&db, "mv-locked", "The codename is Bluebird", "app").await;
        let ids: Vec<String> = list(&db, None).await.unwrap().into_iter().map(|m| m.id).collect();
        assert!(ids.contains(&mine) && ids.contains(&theirs), "every scope, every chat");
        assert!(!ids.contains(&hidden), "not what a locked chat remembered");
        assert!(list(&db, Some("Bluebird")).await.unwrap().is_empty(), "search neither");
        assert!(ensure_visible(&db, &hidden).await.is_err(), "nor can it be pinned, moved or deleted");
        assert!(move_to(&db, &hidden, "chat", Some("a")).await.is_err());
        assert!(ensure_visible(&db, &mine).await.is_ok());
    }

    #[tokio::test]
    async fn a_typed_in_chat_memory_moved_out_remembers_its_chat() {
        let db = pool().await;
        sqlx::query("INSERT INTO memories (id, scope, scope_id, content, created_at, updated_at) VALUES ('typed', 'chat', 'a', 'x', 1, 1)")
            .execute(&db)
            .await
            .unwrap();
        move_to(&db, "typed", "app", None).await.unwrap();
        assert_eq!(row(&db, "typed").await.origin_chat_id.as_deref(), Some("a"));
        move_to(&db, "typed", "chat", Some("c")).await.unwrap();
        move_to(&db, "typed", "app", None).await.unwrap();
        assert_eq!(row(&db, "typed").await.origin_chat_id.as_deref(), Some("a"), "the first origin stays");
    }
}
