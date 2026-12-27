use crate::commands::now_ts;
use crate::db::models::Memory;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::tools::memory::{is_topic, parent_ok, stored_scope, subtree, visible_sql, MEMORY_COLS};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use tauri::State;

/// Every memory entry across all scopes — backs the settings viewer — less
/// what a locked chat the caller hasn't opened keeps hidden. Pinned first,
/// then what the user stated, then newest. With `query`, only entries sharing
/// a word with it, best match first. Scope/owner names are resolved
/// client-side from existing collections.
#[tauri::command(root = "crate")]
pub async fn list_memories(state: State<'_, AppState>, query: Option<String>) -> AppResult<Vec<Memory>> {
    list(&state.db, query.as_deref()).await
}

pub(crate) async fn list(db: &SqlitePool, query: Option<&str>) -> AppResult<Vec<Memory>> {
    let rows = sqlx::query_as::<_, Memory>(&format!(
        "SELECT {MEMORY_COLS} FROM memories WHERE {}
         ORDER BY pinned DESC, (source = 'user') DESC, updated_at DESC",
        visible_sql(1)
    ))
    .bind(crate::chat_lock::hidden_chats_json(db).await?)
    .fetch_all(db)
    .await?;
    let mut rows = crate::tools::memory::lifted(db, rows).await?;
    for m in rows.iter_mut().filter(|m| !is_topic(m) && m.label.is_none()) {
        m.auto_label = Some(crate::tools::memory::auto_label(&m.content));
    }
    Ok(match query.map(str::trim).filter(|q| !q.is_empty()) {
        Some(q) => crate::tools::memory::search(rows, q),
        None => rows,
    })
}

/// How many of them `list_memories` would give, of one scope or all: for a page that shows only the number.
#[tauri::command(root = "crate")]
pub async fn count_memories(state: State<'_, AppState>, scope: Option<String>) -> AppResult<i64> {
    count(&state.db, scope.as_deref()).await
}

async fn count(db: &SqlitePool, scope: Option<&str>) -> AppResult<i64> {
    Ok(sqlx::query_scalar(&format!("SELECT COUNT(*) FROM memories WHERE {} AND (?2 IS NULL OR scope = ?2)", visible_sql(1)))
        .bind(crate::chat_lock::hidden_chats_json(db).await?)
        .bind(scope)
        .fetch_one(db)
        .await?)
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
    /// The topic it sits under, in the same scope; "" for the top level. Kept
    /// when omitted (and cleared when the scope changes).
    pub parent_id: Option<String>,
    /// Makes it a topic, or renames one; `content` is then its summary.
    pub title: Option<String>,
    /// A fact's 1-3 word title; "" clears it (listings then derive one from
    /// the content), kept when omitted.
    pub label: Option<String>,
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
#[tauri::command(root = "crate")]
pub async fn upsert_memory(state: State<'_, AppState>, memory: MemoryInput) -> AppResult<Memory> {
    upsert(&state.db, memory).await
}

pub(crate) async fn upsert(db: &SqlitePool, memory: MemoryInput) -> AppResult<Memory> {
    let ready = checked(db, memory).await?;
    save_on(&mut *db.acquire().await?, ready).await
}

/// A memory that may be saved, with its id, scope and place settled.
pub(crate) struct Checked(MemoryInput, String, &'static str, Option<String>);

pub(crate) async fn checked(db: &SqlitePool, mut memory: MemoryInput) -> AppResult<Checked> {
    let source = memory.source.as_deref().unwrap_or("user");
    if !matches!(source, "user" | "model") {
        return Err(crate::error::AppError::Invalid(format!("source must be user or model, not {source}")));
    }
    let Some(scope) = stored_scope(&memory.scope) else {
        return Err(AppError::Invalid(format!("scope must be app, project or chat, not {}", memory.scope)));
    };
    let id = crate::commands::id_or_new(memory.id.take());
    ensure_visible(db, &id).await?;
    let title = memory.title.as_deref().map(str::trim).filter(|t| !t.is_empty());
    let existing = sqlx::query_as::<_, Memory>(&format!("SELECT {MEMORY_COLS} FROM memories WHERE id = ?1"))
        .bind(&id)
        .fetch_optional(db)
        .await?;
    let asked = match scope {
        "global" => None,
        _ => memory.scope_id.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
    };
    // Where it already is stays allowed (its project may be gone); a new place is checked.
    let scope_id = match &existing {
        Some(m) if m.scope == scope && m.scope_id == asked => asked,
        _ => place(db, scope, asked.as_deref()).await?,
    };
    if let Some(m) = &existing {
        if title.is_some() && !is_topic(m) {
            return Err(AppError::Invalid("only a topic has a title".into()));
        }
        let moves = m.scope != scope || m.scope_id != scope_id;
        let has_kids: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM memories WHERE parent_id = ?1)")
            .bind(&id)
            .fetch_one(db)
            .await?;
        if moves && has_kids {
            return Err(AppError::Invalid("move a topic to another scope with POST /api/memories/:id/move".into()));
        }
    }
    // A topic's text is an optional summary; a fact with none is a blank line in every prompt.
    if title.is_none() && !existing.as_ref().is_some_and(is_topic) && memory.content.trim().is_empty() {
        return Err(AppError::Invalid("a memory needs some text; delete it instead".into()));
    }
    let parent = memory.parent_id.as_deref().map(str::trim);
    if let Some(p) = parent.filter(|p| !p.is_empty()) {
        let topic = title.is_some() || existing.as_ref().is_some_and(is_topic);
        parent_ok(db, (scope, scope_id.as_deref()), &id, topic, p).await?.map_err(AppError::Invalid)?;
    }
    Ok(Checked(memory, id, scope, scope_id))
}

pub(crate) async fn save_on(c: &mut sqlx::SqliteConnection, Checked(memory, id, scope, scope_id): Checked) -> AppResult<Memory> {
    let title = memory.title.as_deref().map(str::trim).filter(|t| !t.is_empty());
    let parent = memory.parent_id.as_deref().map(str::trim);
    sqlx::query(
        "INSERT INTO memories (id, scope, scope_id, content, created_at, updated_at, pinned, source, origin_chat_id, parent_id, title, label)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5, COALESCE(?6, 0), ?7, ?8, ?10, ?11, ?13)
         ON CONFLICT(id) DO UPDATE SET
           parent_id = CASE WHEN ?9 THEN ?10
                            WHEN scope IS excluded.scope AND scope_id IS excluded.scope_id THEN parent_id END,
           scope = excluded.scope,
           scope_id = excluded.scope_id,
           content = excluded.content,
           updated_at = excluded.updated_at,
           pinned = COALESCE(?6, pinned),
           source = ?7,
           origin_chat_id = COALESCE(?8, origin_chat_id),
           title = COALESCE(?11, title),
           label = CASE WHEN ?12 THEN ?13 ELSE label END",
    )
    .bind(&id)
    .bind(scope)
    .bind(&scope_id)
    .bind(&memory.content)
    .bind(now_ts())
    .bind(memory.pinned)
    .bind(memory.source.as_deref().unwrap_or("user"))
    .bind(&memory.origin_chat_id)
    .bind(parent.is_some())
    .bind(parent.filter(|p| !p.is_empty()))
    .bind(title)
    .bind(memory.label.is_some())
    .bind(memory.label.as_deref().and_then(crate::tools::memory::clean_label))
    .execute(&mut *c)
    .await?;
    Ok(sqlx::query_as::<_, Memory>(&format!("SELECT {MEMORY_COLS} FROM memories WHERE id = ?1"))
        .bind(&id)
        .fetch_one(c)
        .await?)
}

/// Move a memory to another scope — the user's call, after the model picked
/// one: "app" (every chat), "project" with `scope_id` a project, or "chat"
/// with `scope_id` a chat — and under the topic `parent_id` there, or to its
/// top level. A topic takes everything under it along. Where each was
/// remembered stays recorded, so a fact from a locked chat stays behind that
/// chat's lock wherever it goes.
#[tauri::command(root = "crate")]
pub async fn move_memory(
    state: State<'_, AppState>,
    id: String,
    scope: String,
    scope_id: Option<String>,
    parent_id: Option<String>,
) -> AppResult<Memory> {
    move_to(&state.db, &id, &scope, scope_id.as_deref(), parent_id.as_deref()).await?;
    fetch(&state, &id).await
}

/// File many memories under one topic (`parent_id`, which decides their
/// scope), or with none, at the top level of the scope each is in. API only:
/// it organises a backlog of flat memories in one call.
pub async fn file_memories(db: &SqlitePool, ids: &[String], parent_id: Option<&str>) -> AppResult<Vec<Memory>> {
    let parent_id = parent_id.map(str::trim).filter(|p| !p.is_empty());
    let target = match parent_id {
        Some(p) => {
            ensure_visible(db, p).await?;
            Some(
                sqlx::query_as::<_, Memory>(&format!("SELECT {MEMORY_COLS} FROM memories WHERE id = ?1"))
                    .bind(p)
                    .fetch_optional(db)
                    .await?
                    .ok_or_else(|| AppError::NotFound(format!("memory {p}")))?,
            )
        }
        None => None,
    };
    let mut found = Vec::new();
    for id in ids {
        let m = sqlx::query_as::<_, Memory>(&format!("SELECT {MEMORY_COLS} FROM memories WHERE id = ?1"))
            .bind(id)
            .fetch_optional(db)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("memory {id}")))?;
        let at = target.as_ref().unwrap_or(&m);
        may_move(db, id, &at.scope, at.scope_id.as_deref(), parent_id).await?;
        found.push(m);
    }
    // Every one is checked before the first moves, so a refusal leaves them all where they were.
    for m in &found {
        let at = target.as_ref().unwrap_or(m);
        move_to(db, &m.id, &at.scope, at.scope_id.as_deref(), parent_id).await?;
    }
    let rows = list(db, None).await?;
    Ok(rows.into_iter().filter(|m| found.iter().any(|f| f.id == m.id)).collect())
}

/// The scope id a memory in `scope` (stored form) gets: none for the app, and
/// for a project or chat one that exists and, for a chat, that the caller can
/// open. A memory filed under a project or chat that isn't there reaches no
/// turn and shows nowhere but the manager's list.
async fn place(db: &SqlitePool, scope: &str, scope_id: Option<&str>) -> AppResult<Option<String>> {
    Ok(match (scope, scope_id.map(str::trim).filter(|s| !s.is_empty())) {
        ("global", _) => None,
        ("project", Some(p)) => {
            let found: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM projects WHERE id = ?1)")
                .bind(p)
                .fetch_one(db)
                .await?;
            if !found {
                return Err(AppError::NotFound(format!("project {p}")));
            }
            Some(p.to_string())
        }
        (s, None) => return Err(AppError::Invalid(format!("a memory in {s} needs scopeId"))),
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
            Some(c.to_string())
        }
    })
}

/// Whether this move is allowed, changing nothing: every memory, and the scope (stored form) and its id to move to.
async fn may_move(
    db: &SqlitePool,
    id: &str,
    scope: &str,
    scope_id: Option<&str>,
    parent_id: Option<&str>,
) -> AppResult<(Vec<Memory>, &'static str, Option<String>)> {
    ensure_visible(db, id).await?;
    let scope = stored_scope(scope)
        .ok_or_else(|| AppError::Invalid(format!("scope must be app, project or chat, not {scope}")))?;
    let scope_id = place(db, scope, scope_id).await?;
    let raw = sqlx::query_as::<_, Memory>(&format!("SELECT {MEMORY_COLS} FROM memories"))
        .fetch_all(db)
        .await?;
    let Some(node) = raw.iter().find(|m| m.id == id) else {
        return Err(AppError::NotFound(format!("memory {id}")));
    };
    if let Some(p) = parent_id.map(str::trim).filter(|p| !p.is_empty()) {
        parent_ok(db, (scope, scope_id.as_deref()), id, is_topic(node), p).await?.map_err(AppError::Invalid)?;
    }
    Ok((raw, scope, scope_id))
}

async fn move_to(
    db: &SqlitePool,
    id: &str,
    scope: &str,
    scope_id: Option<&str>,
    parent_id: Option<&str>,
) -> AppResult<()> {
    let (raw, scope, scope_id) = may_move(db, id, scope, scope_id, parent_id).await?;
    let scope_id = scope_id.as_deref();
    let parent_id = parent_id.map(str::trim).filter(|p| !p.is_empty());
    // A topic's whole subtree lives in one scope, so it all goes.
    let ids = if raw.iter().any(|m| m.id == id && is_topic(m)) { subtree(&raw, id) } else { vec![id.to_string()] };
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    // Out of a chat, that chat becomes its origin if it had none (one the user
    // typed in): it keeps that chat's lock, and can be moved back to it.
    sqlx::query(
        "UPDATE memories SET scope = ?2, scope_id = ?3, updated_at = ?4, parent_id = ?5,
           origin_chat_id = COALESCE(origin_chat_id, CASE WHEN scope = 'chat' THEN scope_id END)
         WHERE id = ?1",
    )
    .bind(id)
    .bind(scope)
    .bind(scope_id)
    .bind(now_ts())
    .bind(parent_id)
    .execute(&mut *tx)
    .await?;
    for under in &ids[1..] {
        sqlx::query(
            "UPDATE memories SET scope = ?2, scope_id = ?3,
               origin_chat_id = COALESCE(origin_chat_id, CASE WHEN scope = 'chat' THEN scope_id END)
             WHERE id = ?1",
        )
        .bind(under)
        .bind(scope)
        .bind(scope_id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Pin a memory (shown every turn, in the system prompt) or unpin it (recalled
/// only when a message is about it).
#[tauri::command(root = "crate")]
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

/// Delete a memory. A topic's contents move up to where it sat.
#[tauri::command(root = "crate")]
pub async fn delete_memory(state: State<'_, AppState>, id: String) -> AppResult<()> {
    ensure_visible(&state.db, &id).await?;
    let found: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM memories WHERE id = ?1)").bind(&id).fetch_one(&state.db).await?;
    if !found {
        return Err(AppError::NotFound(format!("memory {id}")));
    }
    crate::tools::memory::delete_node(&state.db, &id).await?;
    Ok(())
}

/// Every visible memory as a tree, one entry per scope: `{scope, scopeId,
/// topics: [{…topic, children: [topics], facts: [facts]}], facts}`. Backs
/// `GET /api/memories?tree=1`.
pub async fn memory_tree(db: &SqlitePool) -> AppResult<Value> {
    Ok(tree_json(&list(db, None).await?))
}

fn tree_json(rows: &[Memory]) -> Value {
    fn node(rows: &[Memory], t: &Memory, left: usize) -> Value {
        let mut v = json!(t);
        let under = |topic: bool| -> Vec<Value> {
            rows.iter()
                .filter(|m| m.parent_id.as_deref() == Some(t.id.as_str()) && is_topic(m) == topic)
                .map(|m| if topic && left > 0 { node(rows, m, left - 1) } else { json!(m) })
                .collect()
        };
        v["children"] = json!(under(true));
        v["facts"] = json!(under(false));
        v
    }
    let mut places: Vec<(&str, Option<&str>)> = Vec::new();
    for m in rows {
        let p = (m.scope.as_str(), m.scope_id.as_deref());
        if !places.contains(&p) {
            places.push(p);
        }
    }
    let rank = |s: &str| match s { "global" => 0, "project" => 1, _ => 2 };
    places.sort_by_key(|p| rank(p.0));
    let groups: Vec<Value> = places
        .into_iter()
        .map(|(scope, scope_id)| {
            let here: Vec<Memory> =
                rows.iter().filter(|m| m.scope == scope && m.scope_id.as_deref() == scope_id).cloned().collect();
            let top = |topic: bool| here.iter().filter(move |m| m.parent_id.is_none() && is_topic(m) == topic);
            json!({
                "scope": scope,
                "scopeId": scope_id,
                "topics": top(true).map(|t| node(&here, t, crate::tools::memory::MAX_DEPTH)).collect::<Vec<_>>(),
                "facts": top(false).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!(groups)
}

/// The topic map this chat's system prompt carries (`None` when there is no
/// topic to show, or `memoryMap` is off), and what it costs.
pub async fn memory_map(db: &SqlitePool, chat_id: &str) -> AppResult<Value> {
    crate::chat_lock::ensure_open(db, chat_id).await?;
    let all = crate::tools::memory::applicable(db, chat_id).await?;
    let text = crate::tools::memory::topic_map(db, chat_id, &all).await?;
    let tokens = text.as_ref().map_or(0, |t| crate::commands::usage::estimate_tokens(t.chars().count() as i64));
    Ok(json!({ "text": text, "tokens": tokens }))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecalledMemory {
    #[serde(flatten)]
    pub memory: Memory,
    pub tokens: i64,
    /// The topics it sits under ("Release › Signing"); empty at the top level.
    pub breadcrumb: String,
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
#[tauri::command(root = "crate")]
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
    let wrap = |v: Vec<(Memory, i64)>, crumbs: &[String]| {
        v.into_iter()
            .enumerate()
            .map(|(i, (memory, tokens))| RecalledMemory {
                memory,
                tokens,
                breadcrumb: crumbs.get(i).cloned().unwrap_or_default(),
            })
            .collect()
    };
    Ok(MemoryRecall {
        query,
        budget: r.budget,
        pinned_tokens: r.pinned_tokens,
        recalled_tokens: r.recalled_tokens,
        left_out: r.left_out,
        pinned: wrap(r.pinned, &[]),
        recalled: wrap(r.recalled, &r.crumbs),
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
    async fn filing_many_with_one_that_cannot_go_moves_none() {
        let db = pool().await;
        let ids = [saved(&db, "c1", "Prefers tabs", "app").await, saved(&db, "c1", "Lives in Auckland", "app").await];
        let topic: serde_json::Value = serde_json::from_str(&crate::tools::memory::save(&json!({ "title": "Habits", "scope": "app" }), &db, "c1").await.unwrap()).unwrap();
        let topic = topic["id"].as_str();
        assert!(file_memories(&db, &[ids[0].clone(), "gone".into(), ids[1].clone()], topic).await.is_err());
        assert_eq!(row(&db, &ids[0]).await.parent_id, None);
        assert_eq!(file_memories(&db, &ids, topic).await.unwrap().len(), 2);
        assert_eq!(row(&db, &ids[1]).await.parent_id.as_deref(), topic);
    }

    #[tokio::test]
    async fn the_user_moves_a_memory_between_scopes() {
        let db = pool().await;
        let id = saved(&db, "a", "Deploys go through staging", "chat").await;
        move_to(&db, &id, "project", Some("p2"), None).await.unwrap();
        let m = row(&db, &id).await;
        assert_eq!((m.scope.as_str(), m.scope_id.as_deref()), ("project", Some("p2")));
        let in_c = crate::tools::memory::applicable(&db, "c").await.unwrap();
        assert!(in_c.iter().any(|m| m.id == id), "now project two's");
        assert!(crate::tools::memory::applicable(&db, "a").await.unwrap().is_empty(), "and no longer chat a's");

        move_to(&db, &id, "app", Some("ignored"), None).await.unwrap();
        let m = row(&db, &id).await;
        assert_eq!((m.scope.as_str(), m.scope_id), ("global", None));
        move_to(&db, &id, "chat", Some("c"), None).await.unwrap();
        assert_eq!(row(&db, &id).await.scope_id.as_deref(), Some("c"));
        assert_eq!(row(&db, &id).await.origin_chat_id.as_deref(), Some("a"), "where it was learnt stays recorded");

        assert!(move_to(&db, &id, "project", None, None).await.is_err(), "a project needs its id");
        assert!(move_to(&db, &id, "project", Some("nope"), None).await.is_err());
        assert!(move_to(&db, &id, "chat", Some("nope"), None).await.is_err());
        assert!(move_to(&db, &id, "everywhere", None, None).await.is_err());
        assert!(move_to(&db, &id, "chat", Some("mv-locked"), None).await.is_err(), "not into a chat you can't open");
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
        assert_eq!((count(&db, None).await.unwrap(), count(&db, Some("global")).await.unwrap(), count(&db, Some("chat")).await.unwrap()), (ids.len() as i64, 0, 1), "nor counted");
        assert!(ensure_visible(&db, &hidden).await.is_err(), "nor can it be pinned, moved or deleted");
        assert!(move_to(&db, &hidden, "chat", Some("a"), None).await.is_err());
        assert!(ensure_visible(&db, &mine).await.is_ok());
    }

    #[tokio::test]
    async fn a_typed_in_chat_memory_moved_out_remembers_its_chat() {
        let db = pool().await;
        sqlx::query("INSERT INTO memories (id, scope, scope_id, content, created_at, updated_at) VALUES ('typed', 'chat', 'a', 'x', 1, 1)")
            .execute(&db)
            .await
            .unwrap();
        move_to(&db, "typed", "app", None, None).await.unwrap();
        assert_eq!(row(&db, "typed").await.origin_chat_id.as_deref(), Some("a"));
        move_to(&db, "typed", "chat", Some("c"), None).await.unwrap();
        move_to(&db, "typed", "app", None, None).await.unwrap();
        assert_eq!(row(&db, "typed").await.origin_chat_id.as_deref(), Some("a"), "the first origin stays");
    }

    async fn topic(db: &SqlitePool, chat: &str, title: &str, path: &str, scope: &str) -> String {
        let r: serde_json::Value = serde_json::from_str(
            &crate::tools::memory::save(&json!({"title": title, "content": "", "scope": scope, "topic": path}), db, chat)
                .await
                .unwrap(),
        )
        .unwrap();
        r["id"].as_str().unwrap().to_string()
    }

    #[tokio::test]
    async fn a_topic_moves_with_everything_under_it_and_files_in_bulk() {
        let db = pool().await;
        let release = topic(&db, "a", "Release", "", "project").await;
        let signing = topic(&db, "a", "Signing", "Release", "project").await;
        let fact = saved(&db, "a", "Notarise with the team key", "project").await;
        sqlx::query("UPDATE memories SET parent_id = ?1 WHERE id = ?2").bind(&signing).bind(&fact).execute(&db).await.unwrap();

        move_to(&db, &release, "app", None, None).await.unwrap();
        for id in [&release, &signing, &fact] {
            assert_eq!(row(&db, id).await.scope, "global", "the whole subtree moved");
        }
        assert_eq!(row(&db, &fact).await.parent_id.as_deref(), Some(signing.as_str()), "and kept its shape");
        // Not under itself, and not under a topic of another scope.
        assert!(move_to(&db, &release, "app", None, Some(&signing)).await.is_err());
        let other = topic(&db, "c", "Postgres", "", "project").await;
        assert!(move_to(&db, &fact, "app", None, Some(&other)).await.is_err());

        let loose: Vec<String> = [
            saved(&db, "c", "Backups run nightly", "project").await,
            saved(&db, "c", "Vacuum weekly", "project").await,
        ]
        .into();
        let filed = file_memories(&db, &loose, Some(&other)).await.unwrap();
        assert!(filed.iter().all(|m| m.parent_id.as_deref() == Some(other.as_str())), "{filed:?}");
        let back = file_memories(&db, &loose[..1], None).await.unwrap();
        assert_eq!(back[0].parent_id, None);
        assert_eq!(back[0].scope_id.as_deref(), Some("p2"), "the top level of its own scope");

        // The tree the API serves.
        let tree = tree_json(&list(&db, None).await.unwrap());
        let app = tree.as_array().unwrap().iter().find(|g| g["scope"] == "global").unwrap();
        assert_eq!(app["topics"][0]["title"], "Release");
        assert_eq!(app["topics"][0]["children"][0]["facts"][0]["content"], "Notarise with the team key");
    }

    #[tokio::test]
    async fn deleting_a_topic_from_the_manager_keeps_its_facts() {
        let db = pool().await;
        let t = topic(&db, "a", "Release", "", "app").await;
        let fact = saved(&db, "a", "Tag before building", "app").await;
        sqlx::query("UPDATE memories SET parent_id = ?1 WHERE id = ?2").bind(&t).bind(&fact).execute(&db).await.unwrap();
        crate::tools::memory::delete_node(&db, &t).await.unwrap();
        assert_eq!(row(&db, &fact).await.parent_id, None);
    }

    #[tokio::test]
    async fn a_new_memory_must_name_a_project_or_chat_that_exists() {
        let db = pool().await;
        let input = |id: Option<String>, scope: &str, scope_id: Option<&str>| MemoryInput {
            id,
            scope: scope.into(),
            scope_id: scope_id.map(String::from),
            content: "Builds with bun".into(),
            pinned: None,
            source: None,
            origin_chat_id: None,
            parent_id: None,
            title: None,
            label: None,
        };
        assert!(matches!(upsert(&db, input(None, "project", Some("nope"))).await, Err(AppError::NotFound(_))));
        assert!(matches!(upsert(&db, input(None, "project", None)).await, Err(AppError::Invalid(_))));
        assert!(matches!(upsert(&db, input(None, "chat", Some("nope"))).await, Err(AppError::NotFound(_))));
        sqlx::query("INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p9', 'P', 0, 0)").execute(&db).await.unwrap();
        let m = upsert(&db, input(None, "project", Some("p9"))).await.unwrap();
        // Its project gone, it can still be edited where it is.
        sqlx::query("DELETE FROM projects WHERE id = 'p9'").execute(&db).await.unwrap();
        assert!(upsert(&db, input(Some(m.id.clone()), "project", Some("p9"))).await.is_ok());
    }

    #[tokio::test]
    async fn a_fact_moved_out_of_a_topic_or_deleted_makes_it_stale() {
        let db = pool().await;
        let stale = |db: SqlitePool, id: String| async move {
            let all = list(&db, None).await.unwrap();
            let t = all.iter().find(|m| m.id == id).unwrap();
            let under: Vec<&Memory> = all.iter().filter(|m| m.parent_id.as_deref() == Some(id.as_str())).collect();
            crate::tools::memory::is_stale(t, &under)
        };
        let input = |id: Option<String>, content: &str, title: Option<&str>, parent: Option<&str>| MemoryInput {
            id,
            scope: "app".into(),
            scope_id: None,
            content: content.into(),
            pinned: None,
            source: None,
            origin_chat_id: None,
            parent_id: parent.map(String::from),
            title: title.map(String::from),
            label: None,
        };
        let topic = upsert(&db, input(None, "", Some("Release"), None)).await.unwrap();
        let a = upsert(&db, input(None, "Signed on the Mac mini", None, Some(&topic.id))).await.unwrap();
        let b = upsert(&db, input(None, "Notarised after", None, Some(&topic.id))).await.unwrap();
        // The summary written after both facts: not stale.
        let rewrite = |db: SqlitePool, id: String| async move {
            sqlx::query("UPDATE memories SET content = 'Signed, then notarised', updated_at = ?2 WHERE id = ?1")
                .bind(&id)
                .bind(chrono::Utc::now().timestamp_millis() + 1000)
                .execute(&db)
                .await
                .unwrap();
        };
        rewrite(db.clone(), topic.id.clone()).await;
        assert!(!stale(db.clone(), topic.id.clone()).await);
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
        move_to(&db, &a.id, "app", None, None).await.unwrap();
        assert!(stale(db.clone(), topic.id.clone()).await, "a fact moved out");
        rewrite(db.clone(), topic.id.clone()).await;
        assert!(!stale(db.clone(), topic.id.clone()).await, "the summary rewritten");
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
        sqlx::query("DELETE FROM memories WHERE id = ?1").bind(&b.id).execute(&db).await.unwrap();
        assert!(stale(db.clone(), topic.id.clone()).await, "a fact deleted");
    }

    #[tokio::test]
    async fn a_fact_takes_a_short_title_and_the_list_derives_one_otherwise() {
        let db = pool().await;
        let input = |id: Option<String>, label: Option<&str>| MemoryInput {
            id,
            scope: "app".into(),
            scope_id: None,
            content: "Release builds are signed in CI".into(),
            pinned: None,
            source: None,
            origin_chat_id: None,
            parent_id: None,
            title: None,
            label: label.map(String::from),
        };
        let m = upsert(&db, input(None, Some("Signing in CI"))).await.unwrap();
        assert_eq!(m.label.as_deref(), Some("Signing in CI"));
        // Omitted keeps it; "" clears it, and the list then derives one.
        assert_eq!(upsert(&db, input(Some(m.id.clone()), None)).await.unwrap().label.as_deref(), Some("Signing in CI"));
        assert_eq!(upsert(&db, input(Some(m.id.clone()), Some(""))).await.unwrap().label, None);
        let listed = list(&db, None).await.unwrap();
        assert_eq!(listed[0].auto_label.as_deref(), Some("Release builds signed"));
    }

    #[tokio::test]
    async fn a_fact_cannot_be_saved_blank_but_a_topic_can() {
        let db = pool().await;
        let input = |id: Option<String>, content: &str, title: Option<&str>| MemoryInput {
            id,
            scope: "app".into(),
            scope_id: None,
            content: content.into(),
            pinned: None,
            source: None,
            origin_chat_id: None,
            parent_id: None,
            title: title.map(String::from),
            label: None,
        };
        assert!(upsert(&db, input(None, "  ", None)).await.is_err(), "a new blank fact");
        let fact = upsert(&db, input(None, "The cat is called Miso", None)).await.unwrap();
        assert!(upsert(&db, input(Some(fact.id.clone()), "", None)).await.is_err(), "nor an edit that empties one");
        assert_eq!(row(&db, &fact.id).await.content, "The cat is called Miso");
        let topic = upsert(&db, input(None, "", Some("Pets"))).await.unwrap();
        upsert(&db, input(Some(topic.id.clone()), "", None)).await.expect("a topic's summary may stay empty");
    }
}
