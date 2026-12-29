use crate::commands::{new_id, now_ts};
use crate::db::models::{Chat, ChatTagEntry, ChatZone, Message};
use crate::error::{AppError, AppResult};
use crate::llm::client::LlmClient;
use crate::llm::thinking::strip_thinking_blocks;
use crate::llm::types::{ChatMessage, ChatRequest, MessageContent};
use crate::state::AppState;
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, State};

/// Every column of the `chats` table, in `Chat` field order. Shared with
/// `commands::messages` — `query_as::<Chat>` fails to decode if the list and the
/// struct drift, so there must only ever be one of these.
pub const CHAT_COLS: &str =
    "id, title, zone_id, project_id, project_context_enabled, knowledge_enabled, perspective_mode, zone_layout, smart_routing, parent_chat_id, branched_from_message_id, initiated_by_zone_id, context_summary, context_summary_through, plan_mode, plan_entry, spend_limit, rolling_context_tokens, lock_kind, created_at, updated_at, archived_at, (SELECT pinned_at FROM pins WHERE kind = 'chat' AND pins.id = chats.id) AS pinned_at";

/// Every chat for a list (the window's and `GET /api/chats`), each saying whether a plan of its waits for the user.
/// One the user has since talked past doesn't: an old draft nobody answered would mark its chat for ever.
/// `>=`: a plan's time is after every message there was when it was saved (`message_time`), and the next one can share it.
pub fn list_sql() -> String {
    format!(
        "SELECT {CHAT_COLS}, chats.id IN (SELECT p.chat_id FROM plans p WHERE p.status = 'draft' AND NOT EXISTS (
             SELECT 1 FROM messages m WHERE m.chat_id = p.chat_id AND m.role = 'user' AND m.created_at >= p.created_at)) AS plan_waiting,
           CASE WHEN initiated_by_zone_id IS NOT NULL THEN
             CASE (SELECT e.kind FROM session_events e WHERE e.chat_id = chats.id AND e.zone_id IS NULL AND e.kind IN ('turn_start', 'turn_end', 'turn_error', 'cancelled', 'resumed')
                   ORDER BY e.created_at DESC, e.rowid DESC LIMIT 1)
             WHEN 'turn_error' THEN 'failed' WHEN 'cancelled' THEN 'stopped' END
           END AS agent_ended
           FROM chats WHERE deleting_at IS NULL ORDER BY updated_at DESC"
    )
}

/// The global default for whether new chats start with knowledge enabled, read
/// from the `knowledgeDefaultEnabled` field of the `app_settings` JSON blob.
async fn knowledge_default_setting(db: impl sqlx::SqliteExecutor<'_>) -> bool {
    let raw: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
            .fetch_optional(db)
            .await
            .ok()
            .flatten();
    raw.and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get("knowledgeDefaultEnabled").and_then(|b| b.as_bool()))
        .unwrap_or(false)
}

#[tauri::command(root = "crate")]
pub async fn list_chats(state: State<'_, AppState>) -> AppResult<Vec<Chat>> {
    let rows = sqlx::query_as::<_, Chat>(&list_sql())
    .fetch_all(&state.db)
    .await?;
    let mut rows = rows;
    crate::undelete::cut_loose(&state.db, &mut rows).await?;
    crate::chat_lock::redact(&state.db, &mut rows, true).await?;
    Ok(rows)
}

#[tauri::command(root = "crate")]
pub async fn create_chat(
    state: State<'_, AppState>,
    zone_id: Option<String>,
    project_id: Option<String>,
) -> AppResult<Chat> {
    insert_chat(&state.db, zone_id, project_id).await
}

/// `POST /api/chats`: the window's chat, with the title an agent gave it.
pub async fn insert_titled_chat(db: &sqlx::SqlitePool, zone_id: Option<String>, project_id: Option<String>, title: Option<&str>) -> AppResult<Chat> {
    let chat = insert_chat(db, zone_id, project_id).await?;
    match title.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => {
            set_title(db, &chat.id, t, false).await?;
            Ok(Chat { title: t.to_string(), ..chat })
        }
        None => Ok(chat),
    }
}

/// `create_chat` without the Tauri state, for callers that hold only the pool
/// (the quick assistant, 0.22.2).
pub async fn insert_chat(db: &sqlx::SqlitePool, zone_id: Option<String>, project_id: Option<String>) -> AppResult<Chat> {
    insert_chat_in(&mut *db.acquire().await?, zone_id, project_id).await
}

/// [`insert_chat`] as part of the caller's transaction.
pub async fn insert_chat_in(db: &mut sqlx::SqliteConnection, zone_id: Option<String>, project_id: Option<String>) -> AppResult<Chat> {
    let id = new_id();
    let now = now_ts();

    // Global default for whether new chats start with knowledge enabled.
    let global_knowledge_default = knowledge_default_setting(&mut *db).await;

    // Inherit default zone, default_context_enabled, and the knowledge default
    // from the project when set (the project's override beats the global setting).
    let (effective_zone_id, project_context_enabled, knowledge_enabled) = match &project_id {
        Some(pid) => {
            let row: Option<(Option<String>, bool, Option<bool>)> = sqlx::query_as(
                "SELECT default_zone_id, default_context_enabled, kb_default_enabled FROM projects WHERE id = ?1",
            )
            .bind(pid)
            .fetch_optional(&mut *db)
            .await?;
            let (proj_zone, proj_ctx, proj_kb) = row.unwrap_or((None, false, None));
            let effective_zone = zone_id.clone().or(proj_zone);
            (effective_zone, proj_ctx, proj_kb.unwrap_or(global_knowledge_default))
        }
        None => (zone_id.clone(), false, global_knowledge_default),
    };

    sqlx::query(
        "INSERT INTO chats (id, title, zone_id, project_id, project_context_enabled, knowledge_enabled, created_at, updated_at)
         VALUES (?1, ?7, ?2, ?3, ?4, ?5, ?6, ?6)",
    )
    .bind(&id)
    .bind(&effective_zone_id)
    .bind(&project_id)
    .bind(project_context_enabled)
    .bind(knowledge_enabled)
    .bind(now)
    .bind(UNTITLED)
    .execute(&mut *db)
    .await?;

    let chat = sqlx::query_as::<_, Chat>(&format!(
        "SELECT {CHAT_COLS} FROM chats WHERE id = ?1"
    ))
    .bind(&id)
    .fetch_one(&mut *db)
    .await?;
    Ok(chat)
}

#[tauri::command(root = "crate")]
pub async fn rename_chat(
    state: State<'_, AppState>,
    id: String,
    title: String,
    // Automatic names pass this, so a title someone already chose (in the
    // sidebar, or an agent through the API) is not replaced by the first message.
    if_untitled: Option<bool>,
) -> AppResult<()> {
    // The sidebar trims and ignores a blank name; the API does the same, out loud.
    let title = &crate::util::names::shown(&title);
    if title.is_empty() {
        return Err(AppError::Invalid("a chat's title can't be blank".into()));
    }
    if set_title(&state.db, &id, title, if_untitled.unwrap_or(false)).await? {
        crate::commands::mirror::mirror_chat_best_effort(&state.db, &id).await; // its file has the title, inside and in its name
    } else {
        crate::commands::messages::require_chat(&state.db, &id).await?;
    }
    Ok(())
}

/// The title a chat is created with, until it is named.
pub const UNTITLED: &str = "New Chat";

/// Store a chat's title; with `only_if_untitled`, only over [`UNTITLED`].
/// Whether it was written.
pub(crate) async fn set_title(db: impl sqlx::SqliteExecutor<'_>, id: &str, title: &str, only_if_untitled: bool) -> AppResult<bool> {
    let title = crate::util::names::shown(title);
    if title.is_empty() {
        return Ok(false);
    }
    let done = sqlx::query(&format!("UPDATE chats SET title = ?1, edited_at = ?2 WHERE id = ?3 AND (?4 = 0 OR title = '{UNTITLED}')"))
        .bind(title)
        .bind(now_ts())
        .bind(id)
        .bind(only_if_untitled)
        .execute(db)
        .await?;
    Ok(done.rows_affected() > 0)
}

#[tauri::command(root = "crate")]
pub async fn set_chat_zone(
    state: State<'_, AppState>,
    id: String,
    zone_id: Option<String>,
) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &id).await?;
    set_zone(&state.db, &id, zone_id.as_deref()).await
}

/// Make a zone the chat's primary. Picking an explicit zone (or Quick chat =
/// NULL) turns off smart routing, and a perspective promoted to primary stops
/// being a perspective, or it would answer every message twice.
pub async fn set_zone(db: &sqlx::SqlitePool, chat_id: &str, zone_id: Option<&str>) -> AppResult<()> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    sqlx::query("UPDATE chats SET zone_id = ?1, smart_routing = 0, edited_at = ?2 WHERE id = ?3")
        .bind(zone_id)
        .bind(now_ts())
        .bind(chat_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM chat_zones WHERE chat_id = ?1 AND zone_id = ?2")
        .bind(chat_id)
        .bind(zone_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Add a zone that answers alongside the primary. Not the primary itself,
/// which already answers.
pub async fn add_perspective(db: &sqlx::SqlitePool, chat_id: &str, zone_id: &str) -> AppResult<()> {
    crate::commands::messages::require_chat(db, chat_id).await?;
    let primary: Option<String> =
        sqlx::query_scalar("SELECT zone_id FROM chats WHERE id = ?1").bind(chat_id).fetch_one(db).await?;
    if primary.as_deref() == Some(zone_id) {
        return Err(AppError::Invalid("that zone is the chat's primary zone, which already answers".into()));
    }
    sqlx::query("INSERT OR IGNORE INTO chat_zones (chat_id, zone_id) VALUES (?1, ?2)")
        .bind(chat_id)
        .bind(zone_id)
        .execute(db)
        .await?;
    Ok(())
}

/// Toggle Smart chat for a chat. When enabled, the chat's zone is cleared and a
/// router picks the best zone to answer each turn.
#[tauri::command(root = "crate")]
pub async fn set_chat_smart(
    state: State<'_, AppState>,
    id: String,
    smart: bool,
) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &id).await?;
    if smart {
        sqlx::query("UPDATE chats SET smart_routing = 1, zone_id = NULL, edited_at = ?1 WHERE id = ?2")
            .bind(now_ts())
            .bind(&id)
            .execute(&state.db)
            .await?;
    } else {
        sqlx::query("UPDATE chats SET smart_routing = 0, edited_at = ?1 WHERE id = ?2")
            .bind(now_ts())
            .bind(&id)
            .execute(&state.db)
            .await?;
    }
    Ok(())
}

#[tauri::command(root = "crate")]
pub async fn set_chat_project(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
    project_id: Option<String>,
) -> AppResult<()> {
    move_to_project(&state.db, &chat_id, project_id.as_deref()).await?;
    crate::grid::poke(&app); // its project's frames follow it
    Ok(())
}

/// Chat `?1` and what goes where it goes: the chats its agents made, at every depth. A person's own branches stay.
pub const WITH_ITS_AGENTS: &str = "WITH RECURSIVE moved(id) AS (SELECT ?1 UNION SELECT c.id FROM chats c JOIN moved ON c.parent_chat_id = moved.id WHERE c.initiated_by_zone_id IS NOT NULL)";

async fn move_to_project(db: &SqlitePool, chat_id: &str, project_id: Option<&str>) -> AppResult<()> {
    let moved = sqlx::query(&format!("{WITH_ITS_AGENTS} UPDATE chats SET project_id = ?2, edited_at = ?3 WHERE id IN (SELECT id FROM moved)"))
        .bind(chat_id)
        .bind(project_id)
        .bind(now_ts())
        .execute(db)
        .await?;
    if moved.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("chat {chat_id}")));
    }
    Ok(())
}

#[tauri::command(root = "crate")]
pub async fn set_chat_project_context(
    state: State<'_, AppState>,
    chat_id: String,
    enabled: bool,
) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    sqlx::query(
        "UPDATE chats SET project_context_enabled = ?1, edited_at = ?2 WHERE id = ?3",
    )
    .bind(enabled)
    .bind(now_ts())
    .bind(&chat_id)
    .execute(&state.db)
    .await?;
    Ok(())
}

#[tauri::command(root = "crate")]
pub async fn get_chat_tags(
    state: State<'_, AppState>,
    chat_id: String,
) -> AppResult<Vec<ChatTagEntry>> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let rows = sqlx::query_as::<_, ChatTagEntry>(
        "SELECT t.id AS tag_id, t.name, t.color, t.context_snippet, ct.context_enabled
         FROM chat_tags ct
         JOIN tags t ON t.id = ct.tag_id
         WHERE ct.chat_id = ?1
         ORDER BY t.name",
    )
    .bind(&chat_id)
    .fetch_all(&state.db)
    .await?;
    Ok(rows)
}

/// Every chat↔tag link in one query, for sidebar chips and tag-filtering.
#[tauri::command(root = "crate")]
pub async fn get_all_chat_tags(state: State<'_, AppState>) -> AppResult<Vec<crate::db::models::ChatTagLink>> {
    let rows = sqlx::query_as::<_, crate::db::models::ChatTagLink>(
        "SELECT ct.chat_id, ct.tag_id, t.name, t.color
         FROM chat_tags ct
         JOIN tags t ON t.id = ct.tag_id
         ORDER BY t.name",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(rows)
}

#[tauri::command(root = "crate")]
pub async fn add_chat_tag(
    state: State<'_, AppState>,
    chat_id: String,
    tag_id: String,
) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    sqlx::query(
        "INSERT OR IGNORE INTO chat_tags (chat_id, tag_id, context_enabled) VALUES (?1, ?2, 0)",
    )
    .bind(&chat_id)
    .bind(&tag_id)
    .execute(&state.db)
    .await?;
    Ok(())
}

#[tauri::command(root = "crate")]
pub async fn remove_chat_tag(
    state: State<'_, AppState>,
    chat_id: String,
    tag_id: String,
) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let gone = sqlx::query("DELETE FROM chat_tags WHERE chat_id = ?1 AND tag_id = ?2")
        .bind(&chat_id)
        .bind(&tag_id)
        .execute(&state.db)
        .await?;
    if gone.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("tag {tag_id} on chat {chat_id}")));
    }
    Ok(())
}

#[tauri::command(root = "crate")]
pub async fn set_chat_tag_context(
    state: State<'_, AppState>,
    chat_id: String,
    tag_id: String,
    enabled: bool,
) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    sqlx::query(
        "UPDATE chat_tags SET context_enabled = ?1 WHERE chat_id = ?2 AND tag_id = ?3",
    )
    .bind(enabled)
    .bind(&chat_id)
    .bind(&tag_id)
    .execute(&state.db)
    .await?;
    Ok(())
}

// ─── Perspective zones ────────────────────────────────────────────────────────

#[tauri::command(root = "crate")]
pub async fn get_chat_zones(
    state: State<'_, AppState>,
    chat_id: String,
) -> AppResult<Vec<ChatZone>> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let rows = sqlx::query_as::<_, ChatZone>(
        "SELECT chat_id, zone_id FROM chat_zones WHERE chat_id = ?1 ORDER BY rowid",
    )
    .bind(&chat_id)
    .fetch_all(&state.db)
    .await?;
    Ok(rows)
}

#[tauri::command(root = "crate")]
pub async fn add_perspective_zone(
    state: State<'_, AppState>,
    chat_id: String,
    zone_id: String,
) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    add_perspective(&state.db, &chat_id, &zone_id).await
}

/// Set the per-chat perspective execution mode override. Pass `None` to clear
/// the override and inherit the global default from app settings.
#[tauri::command(root = "crate")]
pub async fn set_chat_perspective_mode(
    state: State<'_, AppState>,
    chat_id: String,
    mode: Option<String>,
) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    crate::commands::messages::require_chat(&state.db, &chat_id).await?;
    // Only persist recognised values; treat anything else as "inherit".
    let mode = mode.filter(|m| m == "sequential" || m == "parallel");
    sqlx::query("UPDATE chats SET perspective_mode = ?1, edited_at = ?2 WHERE id = ?3")
        .bind(&mode)
        .bind(now_ts())
        .bind(&chat_id)
        .execute(&state.db)
        .await?;
    Ok(())
}

#[tauri::command(root = "crate")]
pub async fn remove_perspective_zone(
    state: State<'_, AppState>,
    chat_id: String,
    zone_id: String,
) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    crate::commands::messages::require_chat(&state.db, &chat_id).await?;
    sqlx::query("DELETE FROM chat_zones WHERE chat_id = ?1 AND zone_id = ?2")
        .bind(&chat_id)
        .bind(&zone_id)
        .execute(&state.db)
        .await?;
    Ok(())
}

/// A model to ask: the provider it is on and its name there.
#[derive(Debug, Clone, serde::Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModelRef {
    pub provider_id: String,
    pub model: String,
}

#[tauri::command(root = "crate")]
pub async fn set_chat_models(state: State<'_, AppState>, chat_id: String, models: Vec<ModelRef>) -> AppResult<Vec<crate::db::models::Zone>> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    set_models(&state.db, &chat_id, models).await
}

/// Side by side: these models answer every message in this chat, the first as
/// its primary and the rest beside it, laid out in columns. Each gets a zone of
/// its own with Quick chat's role, which belongs to this chat and is in no list
/// of zones until it is kept (`zones::keep`). Whoever answered before stops.
pub async fn set_models(db: &sqlx::SqlitePool, chat_id: &str, models: Vec<ModelRef>) -> AppResult<Vec<crate::db::models::Zone>> {
    use crate::db::models::{Provider, Zone, ZONE_COLS};
    crate::commands::messages::require_chat(db, chat_id).await?;
    let mut asked: Vec<ModelRef> = Vec::new();
    for m in models {
        let m = ModelRef { model: m.model.trim().to_string(), ..m };
        if m.model.is_empty() {
            return Err(AppError::Invalid("each of models needs a providerId and a model".into()));
        }
        if !asked.contains(&m) {
            asked.push(m);
        }
    }
    if asked.is_empty() {
        return Err(AppError::Invalid("models is empty: give at least one {providerId, model}".into()));
    }
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let mut own: Vec<Zone> = sqlx::query_as(&format!("SELECT {ZONE_COLS} FROM zones WHERE chat_id = ?1")).bind(chat_id).fetch_all(&mut *tx).await?;
    let mut out: Vec<Zone> = Vec::new();
    let now = now_ts();
    for m in asked {
        if let Some(i) = own.iter().position(|z| z.model == m.model && z.provider_id.as_deref() == Some(&m.provider_id)) {
            out.push(own.swap_remove(i));
            continue;
        }
        let provider: Provider = sqlx::query_as("SELECT id, name, base_url, api_key, default_model, created_at, max_parallel FROM providers WHERE id = ?1")
            .bind(&m.provider_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("provider {}", m.provider_id)))?;
        // "org/model" reads as the model; the same model on two providers says which.
        let short = m.model.rsplit('/').next().filter(|s| !s.is_empty()).unwrap_or(&m.model).to_string();
        let name = if out.iter().any(|z| z.name == short) { format!("{short} ({})", provider.name) } else { short };
        const COLORS: [&str; 6] = ["#3b82f6", "#f97316", "#22c55e", "#8b5cf6", "#ec4899", "#14b8a6"];
        let color = COLORS.into_iter().find(|c| !out.iter().chain(&own).any(|z| z.accent_color.as_deref() == Some(c))).unwrap_or(COLORS[out.len() % COLORS.len()]);
        let z = Zone {
            id: crate::commands::new_id(),
            name,
            icon: Some("Bot".into()),
            accent_color: Some(color.into()),
            chat_id: Some(chat_id.to_string()),
            created_at: now,
            updated_at: now,
            ..crate::commands::messages::quick_zone(&provider, m.model)
        };
        sqlx::query(
            "INSERT INTO zones (id, name, provider_id, model, temperature_override, tools_enabled, tool_config, thinking_enabled,
                                thinking_effort, icon, accent_color, chat_id, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13)",
        )
        .bind(&z.id)
        .bind(&z.name)
        .bind(&z.provider_id)
        .bind(&z.model)
        .bind(z.temperature)
        .bind(&z.tools_enabled)
        .bind(&z.tool_config)
        .bind(z.thinking_enabled)
        .bind(&z.thinking_effort)
        .bind(&z.icon)
        .bind(&z.accent_color)
        .bind(chat_id)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        out.push(z);
    }
    sqlx::query("UPDATE chats SET zone_id = ?1, smart_routing = 0, zone_layout = 'columns', edited_at = ?2 WHERE id = ?3")
        .bind(&out[0].id)
        .bind(now)
        .bind(chat_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM chat_zones WHERE chat_id = ?1").bind(chat_id).execute(&mut *tx).await?;
    for z in &out[1..] {
        sqlx::query("INSERT INTO chat_zones (chat_id, zone_id) VALUES (?1, ?2)").bind(chat_id).bind(&z.id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(out)
}

// ─── Multizone sub-agents (0.6.0) ───────────────────────────────────────────
// The sub-agent roster for a multizone session. The chat's primary `zone_id` is
// the leader; these are the zones it may delegate to via the subchat tools.
// Distinct from perspective `chat_zones`, which answer every turn.

#[tauri::command(root = "crate")]
pub async fn get_chat_subagents(
    state: State<'_, AppState>,
    chat_id: String,
) -> AppResult<Vec<ChatZone>> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let rows = sqlx::query_as::<_, ChatZone>(
        "SELECT chat_id, zone_id FROM chat_subagents WHERE chat_id = ?1",
    )
    .bind(&chat_id)
    .fetch_all(&state.db)
    .await?;
    Ok(rows)
}

/// Replace a chat's entire sub-agent roster with `zone_ids`. Used by the
/// multizone session-start flow (and the in-chat roster editor) to set which
/// zones the leader may delegate to.
#[tauri::command(root = "crate")]
pub async fn set_chat_subagents(
    state: State<'_, AppState>,
    chat_id: String,
    zone_ids: Vec<String>,
) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let mut tx = state.db.begin_with(crate::db::WRITE).await?;
    sqlx::query("DELETE FROM chat_subagents WHERE chat_id = ?1")
        .bind(&chat_id)
        .execute(&mut *tx)
        .await?;
    for zid in &zone_ids {
        sqlx::query("INSERT OR IGNORE INTO chat_subagents (chat_id, zone_id) VALUES (?1, ?2)")
            .bind(&chat_id)
            .bind(zid)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    sqlx::query("UPDATE chats SET edited_at = ?1 WHERE id = ?2")
        .bind(now_ts())
        .bind(&chat_id)
        .execute(&state.db)
        .await?;
    Ok(())
}

// ─── Stack tracer (0.6.1) ───────────────────────────────────────────────────

/// The full sub-agent call tree rooted at `chat_id`: every descendant subchat
/// (recursively), each with its conversational message count. Only true subchats
/// (`initiated_by_zone_id` set) are walked — branches, which share the
/// `parent_chat_id` link but have no owning zone, are excluded. The frontend
/// assembles the tree via `parent_chat_id` and scopes each assistant turn's
/// trace to the subchats it spawned (matched from the turn's tool results).
#[tauri::command(root = "crate")]
pub async fn get_subchat_tree(
    state: State<'_, AppState>,
    chat_id: String,
) -> AppResult<Vec<crate::db::models::SubchatNode>> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let rows = sqlx::query_as::<_, crate::db::models::SubchatNode>(
        "WITH RECURSIVE descendants(id) AS (
            SELECT id FROM chats
              WHERE parent_chat_id = ?1 AND initiated_by_zone_id IS NOT NULL
            UNION ALL
            SELECT c.id FROM chats c
              JOIN descendants d ON c.parent_chat_id = d.id
              WHERE c.initiated_by_zone_id IS NOT NULL
         )
         SELECT c.id, c.title, c.zone_id, c.initiated_by_zone_id, c.parent_chat_id,
                (SELECT COUNT(*) FROM messages m
                   WHERE m.chat_id = c.id AND m.zone_id IS NULL
                     AND m.role IN ('user', 'assistant')) AS message_count,
                (SELECT COUNT(*) FROM session_events e
                   WHERE e.chat_id = c.id AND e.kind = 'runaway') AS runaway_count,
                c.created_at
         FROM chats c
         JOIN descendants d ON c.id = d.id
         ORDER BY c.created_at ASC",
    )
    .bind(&chat_id)
    .fetch_all(&state.db)
    .await?;
    Ok(rows)
}

/// Forks a chat at `message_id` into a brand-new chat containing a copy of the
/// history up to that point. The source chat is untouched. The new chat is
/// linked back to the source via `parent_chat_id` / `branched_from_message_id`
/// so the sidebar can nest it under its parent. Returns the new chat.
///
/// `solo` picks up one participant's thread out of a multi-responder chat:
/// the branch answers with a single zone from here on (`zone_id`, or the
/// source's own primary zone when that's None) and inherits no perspective
/// roster. Branching from a user message leaves `solo` false, which keeps the
/// full roster — that's a "re-ask this", not a "follow this one answer".
///
/// Two cuts are involved, and they are not the same:
///
/// - Where the *history* ends. Branching from an assistant message copies its
///   whole round, siblings included, not just the rows that happen to predate
///   the clicked one. Participants finish at their own wall-clock times, so a
///   plain `created_at <= pivot` silently dropped whichever zones were still
///   thinking when the clicked one landed — you'd branch off the fast model and
///   lose the primary's answer from the last round.
/// - Where the *conversation* continues from. That's the pivot, unchanged.
///
/// Branching from a user message still cuts at the message itself, so the
/// answers to it are left behind and the branch re-asks.

/// How much of a conversation a fork carries (0.15.2).
///
/// Forking had one behaviour: the visible thread up to the click. That is the
/// right default and the wrong only option — a chat whose work is spread across
/// sub-agents and earlier branches loses all of it, which is the case where a
/// fork is worth the most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForkScope {
    /// The messages of this chat alone, up to the pivot. The original
    /// behaviour, and still the default.
    VisiblePath,
    /// The above, plus every chat hanging off the copied range — branches and
    /// sub-agent runs — re-linked to the fork.
    WithBranches,
    /// The whole transcript including the turns after the pivot, plus every
    /// child chat.
    All,
}

impl ForkScope {
    /// Unknown and absent both mean the default. A fork is not worth failing
    /// over a typo in an optional argument from the HTTP API.
    pub fn parse(s: Option<&str>) -> Self {
        match s {
            Some("branches") | Some("withBranches") => Self::WithBranches,
            Some("all") => Self::All,
            _ => Self::VisiblePath,
        }
    }

    /// Does this scope carry the source's child chats?
    pub(crate) fn carries_children(self) -> bool {
        matches!(self, Self::WithBranches | Self::All)
    }
}

#[tauri::command(root = "crate")]
pub async fn branch_chat(
    state: State<'_, AppState>,
    chat_id: String,
    message_id: String,
    solo: Option<bool>,
    zone_id: Option<String>,
    scope: Option<String>,
    standalone: Option<bool>,
) -> AppResult<Chat> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    branch(&state.db, chat_id, message_id, solo.unwrap_or(false), zone_id, ForkScope::parse(scope.as_deref()), standalone.unwrap_or(false)).await
}

/// All of the copy or none of it. The rows only: a copied attachment names the source's file, which stays while any row does
/// (`attachments::remove_unused`).
async fn branch(db: &SqlitePool, chat_id: String, message_id: String, solo: bool, zone_id: Option<String>, scope: ForkScope, standalone: bool) -> AppResult<Chat> {
    // A standalone fork is a root chat: same copied history, but it does not
    // hang under the conversation it came from. The distinction is real once a
    // chat has been forked a few times — a branch you are still comparing
    // against its parent belongs nested under it, and a branch that has become
    // its own piece of work does not.
    let mut tx = db.begin_with(crate::db::WRITE).await?;

    // Resolve the pivot's timestamp and role — the role decides how far the copy
    // reaches past it.
    let pivot: Option<(i64, String)> =
        sqlx::query_as("SELECT created_at, role FROM messages WHERE id = ?1 AND chat_id = ?2")
            .bind(&message_id)
            .bind(&chat_id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some((pivot_ts, pivot_role)) = pivot else {
        return Err(AppError::NotFound(format!("message {message_id}")));
    };

    // For an assistant pivot, extend the copy to the end of its round — up to
    // (but not including) the next user message — so every participant's answer
    // to the same question comes along.
    let copy_through_ts: i64 = if scope == ForkScope::All {
        // "Everything" means the whole transcript, not the part before the
        // click. The pivot still anchors the branch link, so the fork remembers
        // where it was taken from even though it carries the later turns too.
        i64::MAX
    } else if pivot_role == "user" {
        pivot_ts
    } else {
        let round_start: Option<i64> = sqlx::query_scalar(
            "SELECT MAX(created_at) FROM messages
             WHERE chat_id = ?1 AND role = 'user' AND created_at <= ?2",
        )
        .bind(&chat_id)
        .bind(pivot_ts)
        .fetch_optional(&mut *tx)
        .await?
        .flatten();
        match round_start {
            Some(start) => {
                let next_user: Option<i64> = sqlx::query_scalar(
                    "SELECT MIN(created_at) FROM messages
                     WHERE chat_id = ?1 AND role = 'user' AND created_at > ?2",
                )
                .bind(&chat_id)
                .bind(start)
                .fetch_optional(&mut *tx)
                .await?
                .flatten();
                // Timestamps are milliseconds; stopping one short of the next
                // user message keeps the bound inclusive like the pivot case.
                // No later user message means this is the last round, so the
                // rest of the chat is exactly that round.
                next_user.map(|t| t - 1).unwrap_or(i64::MAX)
            }
            // An assistant message with no user message before it shouldn't
            // happen, but if it does there's no round to complete — cut at the
            // pivot rather than sweeping in every later round too.
            None => pivot_ts,
        }
    };

    let source = sqlx::query_as::<_, Chat>(&format!(
        "SELECT {CHAT_COLS} FROM chats WHERE id = ?1"
    ))
    .bind(&chat_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("chat {chat_id}")))?;

    // A deleted zone can't go on in the branch: the source's own does.
    let gone: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM messages WHERE chat_id = ?1 AND zone_id = ?2) AND NOT EXISTS (SELECT 1 FROM zones WHERE id = ?2)")
        .bind(&chat_id)
        .bind(&zone_id)
        .fetch_one(&mut *tx)
        .await?;
    let zone_id = zone_id.filter(|_| !gone);

    let new_id = new_id();
    let now = now_ts();
    let new_title = format!("{} (branch)", source.title);

    // Soloing pins the branch to one zone: the clicked perspective, or the
    // source's own primary zone when the primary card was the one clicked
    // (which may be None — a Quick chat stays a Quick chat). Pinning a zone also
    // switches smart routing off, since the zone is no longer up for debate.
    let branch_zone_id = if solo {
        zone_id.clone().or_else(|| source.zone_id.clone())
    } else {
        source.zone_id.clone()
    };
    let branch_smart_routing = source.smart_routing && !(solo && zone_id.is_some());

    // Create the branch, inheriting the source's chat-level settings and linking
    // it back to the parent at the pivot message.
    sqlx::query(
        "INSERT INTO chats
           (id, title, zone_id, project_id, project_context_enabled, knowledge_enabled, perspective_mode,
            smart_routing, parent_chat_id, branched_from_message_id, created_at, updated_at, zone_layout)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11, ?12)",
    )
    .bind(&new_id)
    .bind(&new_title)
    .bind(&branch_zone_id)
    .bind(&source.project_id)
    .bind(source.project_context_enabled)
    .bind(source.knowledge_enabled)
    .bind(&source.perspective_mode)
    .bind(branch_smart_routing)
    .bind(if standalone { None } else { Some(&chat_id) })
    .bind(if standalone { None } else { Some(&message_id) })
    .bind(now)
    .bind(&source.zone_layout)
    .execute(&mut *tx)
    .await?;

    if standalone {
        crate::chat_lock::copy_lock(&mut tx, &chat_id, &new_id).await?;
    }

    // Messages and their attachments, up to the cut this scope decided on.
    let id_map = copy_messages_and_attachments(&mut tx, &chat_id, &new_id, copy_through_ts).await?;

    // Inherit tag links (and their per-chat context toggles).
    sqlx::query(
        "INSERT INTO chat_tags (chat_id, tag_id, context_enabled)
         SELECT ?1, tag_id, context_enabled FROM chat_tags WHERE chat_id = ?2",
    )
    .bind(&new_id)
    .bind(&chat_id)
    .execute(&mut *tx)
    .await?;

    // The zones as the source ran them (zone snapshots, 0.23.3).
    crate::zone_snapshot::copy(&mut *tx, &chat_id, &new_id).await?;

    // Inherit perspective zones — unless this branch is following one
    // participant, in which case an empty roster is the whole point: the copied
    // history still shows every zone's answers, but only the chosen one speaks
    // from here.
    if !solo {
        sqlx::query(
            "INSERT INTO chat_zones (chat_id, zone_id)
             SELECT ?1, zone_id FROM chat_zones WHERE chat_id = ?2 ORDER BY rowid",
        )
        .bind(&new_id)
        .bind(&chat_id)
        .execute(&mut *tx)
        .await?;
    }

    // The children — branches taken off this chat earlier, and the sub-agent
    // runs its turns spawned. Copied breadth-first so a branch of a branch
    // arrives after the chat it hangs from, which is what lets the re-link find
    // its new parent.
    if scope.carries_children() {
        copy_child_chats(&mut tx, &chat_id, &new_id, &id_map, copy_through_ts).await?;
    }

    let chat = sqlx::query_as::<_, Chat>(&format!(
        "SELECT {CHAT_COLS} FROM chats WHERE id = ?1"
    ))
    .bind(&new_id)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(chat)
}

/// Copies one chat's messages and their attachments into another, up to
/// `through_ts` (use `i64::MAX` for all of them).
///
/// Returns the old→new message id map, which is what lets a branch anchored at
/// one of those messages be re-pointed at its copy.
pub(crate) async fn copy_messages_and_attachments(
    db: &mut sqlx::SqliteConnection,
    src: &str,
    dst: &str,
    through_ts: i64,
) -> AppResult<std::collections::HashMap<String, String>> {
    // A chat that asks first (Run once) is copied with that: the copy's last turn can be made again as it stands.
    sqlx::query("INSERT OR IGNORE INTO asks_first (chat_id, lasts) SELECT ?2, lasts FROM asks_first WHERE chat_id = ?1").bind(src).bind(dst).execute(&mut *db).await?;
    // And with what decides how it works: a one-off helper's own tools, plan mode, its context limit, the zones it may ask.
    // Not `work_dir`: a compete run's or a goal's copy of the project, which goes when that is over, and the branch's work with it.
    sqlx::query(
        "UPDATE chats SET (agent_spec, plan_mode, plan_entry, rolling_context_tokens) =
                          (SELECT agent_spec, plan_mode, plan_entry, rolling_context_tokens FROM chats WHERE id = ?1)
          WHERE id = ?2",
    )
    .bind(src)
    .bind(dst)
    .execute(&mut *db)
    .await?;
    sqlx::query("INSERT OR IGNORE INTO chat_subagents (chat_id, zone_id) SELECT ?2, zone_id FROM chat_subagents WHERE chat_id = ?1").bind(src).bind(dst).execute(&mut *db).await?;
    // Copy messages up to and including the pivot. Each gets a fresh primary key;
    // tool_call_id is the model-supplied id (not a row PK) so copying it verbatim
    // keeps tool calls matched within the branch. Map old→new ids for attachments.
    let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM messages WHERE chat_id = ?1 AND created_at <= ?2").bind(src).bind(through_ts).fetch_all(&mut *db).await?;
    let id_map: std::collections::HashMap<String, String> = ids.into_iter().map(|id| (id, new_id())).collect();
    // In one statement: a long chat's words don't pass through here while everything else waits to write.
    sqlx::query(
        "INSERT INTO messages
           (id, chat_id, role, content, tool_calls, tool_call_id, reasoning, zone_id, active_zone_id, edited, created_at, consult_id, agents_asked, author, author_id, author_icon, recalled_memories)
         SELECT n.value, ?1, role, content, tool_calls, tool_call_id, reasoning, zone_id, active_zone_id, edited, created_at, consult_id, agents_asked, author, author_id, author_icon, recalled_memories
         FROM json_each(?2) n CROSS JOIN messages m ON m.id = n.key ORDER BY m.created_at, m.rowid",
    )
    .bind(dst)
    .bind(serde_json::to_string(&id_map)?)
    .execute(&mut *db)
    .await?;

    sqlx::query("INSERT INTO call_replay (id, data) SELECT n.value, r.data FROM json_each(?1) n JOIN call_replay r ON r.id = n.key")
        .bind(serde_json::to_string(&id_map)?)
        .execute(&mut *db)
        .await?;

    // Copy attachments for the copied messages, remapping to the new message ids.
    let attachments = sqlx::query_as::<_, crate::db::models::Attachment>(
        "SELECT id, message_id, chat_id, file_name, file_type, storage_path, content, page_count, created_at
         FROM attachments WHERE chat_id = ?1 AND created_at <= ?2",
    )
    .bind(src)
    .bind(through_ts)
    .fetch_all(&mut *db)
    .await?;
    for a in &attachments {
        // Drop attachments whose owning message wasn't copied (defensive).
        let new_msg_id = match &a.message_id {
            Some(mid) => match id_map.get(mid) {
                Some(nid) => Some(nid.clone()),
                None => continue,
            },
            None => None,
        };
        sqlx::query(
            "INSERT INTO attachments
               (id, message_id, chat_id, file_name, file_type, storage_path, content, page_count, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )
        .bind(crate::commands::new_id())
        .bind(&new_msg_id)
        .bind(dst)
        .bind(&a.file_name)
        .bind(&a.file_type)
        .bind(&a.storage_path)
        .bind(&a.content)
        .bind(a.page_count)
        .bind(a.created_at)
        .execute(&mut *db)
        .await?;
    }

    crate::remote::share::copy_steers(&mut *db, src, dst, &id_map).await?;
    Ok(id_map)
}

/// Copies every descendant chat of `src_parent` under `dst_parent`, breadth
/// first.
///
/// `anchor_map` maps the parent's copied message ids old→new, so a branch that
/// pointed at message X in the source points at X's copy in the fork. A branch
/// whose anchor was *not* copied (it was taken from a turn after the pivot, and
/// this fork stopped at the pivot) is skipped along with everything under it —
/// carrying it would leave a branch hanging off a message the fork does not have.
///
/// Sub-agent chats carry no anchor message at all; they belong to the chat
/// rather than to one of its turns, so they come along whenever their parent
/// does, subject to the same `through_ts` cut on the parent's own messages.
async fn copy_child_chats(
    db: &mut sqlx::SqliteConnection,
    src_parent: &str,
    dst_parent: &str,
    anchor_map: &std::collections::HashMap<String, String>,
    through_ts: i64,
) -> AppResult<()> {
    // `id != dst_parent`: a continuation fork is already a child of the chat
    // it copies, and copying it into itself recursed until the stack ran out.
    let children = sqlx::query_as::<_, Chat>(&format!(
        "SELECT {CHAT_COLS} FROM chats WHERE parent_chat_id = ?1 AND id != ?2 ORDER BY created_at ASC"
    ))
    .bind(src_parent)
    .bind(dst_parent)
    .fetch_all(&mut *db)
    .await?;

    for child in children {
        // Where this child attaches in the copy. `None` for a sub-agent chat,
        // which has no anchor; `Some(new)` for a branch whose anchor came along.
        let new_anchor = match &child.branched_from_message_id {
            Some(old) => match anchor_map.get(old) {
                Some(new) => Some(new.clone()),
                // Anchored past this fork's cut — drop it and its subtree.
                None => continue,
            },
            // A sub-agent run has no anchor, so its start time places it: one
            // spawned by a turn past the cut belongs to that turn, which the
            // fork does not have.
            None if crate::events::place(&mut *db, src_parent, child.created_at).await? > through_ts => continue,
            None => None,
        };

        let child_new_id = new_id();
        let now = now_ts();
        sqlx::query(
            "INSERT INTO chats
               (id, title, zone_id, project_id, project_context_enabled, knowledge_enabled, perspective_mode,
                smart_routing, parent_chat_id, branched_from_message_id, initiated_by_zone_id, created_at, updated_at, zone_layout)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12, ?13)",
        )
        .bind(&child_new_id)
        .bind(&child.title)
        .bind(&child.zone_id)
        .bind(&child.project_id)
        .bind(child.project_context_enabled)
        .bind(child.knowledge_enabled)
        .bind(&child.perspective_mode)
        .bind(child.smart_routing)
        .bind(dst_parent)
        .bind(&new_anchor)
        .bind(&child.initiated_by_zone_id)
        .bind(now)
        .bind(&child.zone_layout)
        .execute(&mut *db)
        .await?;

        // A child with a lock of its own (not the parent's) is copied as it stands under the same lock and key, its
        // encrypted title with it: without them the copy would be unreadable for good, or readable by anyone.
        if child.lock_kind.is_some() {
            crate::chat_lock::copy_lock(&mut *db, &child.id, &child_new_id).await?;
            sqlx::query("UPDATE chats SET (sealed_title, sealed_summary) = (SELECT sealed_title, sealed_summary FROM chats WHERE id = ?1) WHERE id = ?2")
                .bind(&child.id)
                .bind(&child_new_id)
                .execute(&mut *db)
                .await?;
        }

        // A child is copied whole: its own history is all "before" its point,
        // so there is nothing in it the parent's cut should trim.
        let child_map = copy_messages_and_attachments(&mut *db, &child.id, &child_new_id, i64::MAX).await?;
        crate::zone_snapshot::copy(&mut *db, &child.id, &child_new_id).await?;

        sqlx::query(
            "INSERT INTO chat_zones (chat_id, zone_id)
             SELECT ?1, zone_id FROM chat_zones WHERE chat_id = ?2 ORDER BY rowid",
        )
        .bind(&child_new_id)
        .bind(&child.id)
        .execute(&mut *db)
        .await?;

        // The child came whole, so everything hanging off it comes too.
        Box::pin(copy_child_chats(&mut *db, &child.id, &child_new_id, &child_map, i64::MAX)).await?;
    }
    Ok(())
}

/// When a message of this chat was sent; not found when it isn't there.
pub(crate) async fn sent_at(db: &mut sqlx::SqliteConnection, chat_id: &str, message_id: &str) -> AppResult<i64> {
    sqlx::query_scalar("SELECT created_at FROM messages WHERE id = ?1 AND chat_id = ?2")
        .bind(message_id)
        .bind(chat_id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("message {message_id}")))
}

/// Delete a message and all after it in its chat: when it was sent, and the ids that went.
pub(crate) async fn remove_from(db: &mut sqlx::SqliteConnection, chat_id: &str, message_id: &str) -> AppResult<(i64, Vec<String>)> {
    let ts = sent_at(&mut *db, chat_id, message_id).await?;
    let ids = sqlx::query_scalar("DELETE FROM messages WHERE chat_id = ?1 AND created_at >= ?2 RETURNING id")
        .bind(chat_id)
        .bind(ts)
        .fetch_all(&mut *db)
        .await?;
    // A summary that stands in for any of them still tells the model what they said.
    sqlx::query("UPDATE chats SET context_summary = NULL, context_summary_through = NULL WHERE id = ?1 AND context_summary_through >= ?2")
        .bind(chat_id)
        .bind(ts)
        .execute(db)
        .await?;
    Ok((ts, ids))
}

/// The log keeps the removed turns' events; this marks where they end, so
/// the replay can show them as removed rather than as more of the turn before.
pub(crate) async fn note_removed(db: &sqlx::SqlitePool, chat_id: &str, from: i64, count: usize) {
    let what = format!("{count} message{} removed from here", if count == 1 { "" } else { "s" });
    crate::events::record(db, chat_id, None, None, "messages_removed", what, Some(serde_json::json!({ "from": from, "count": count }))).await;
}

/// Deletes the given message and everything chronologically after it in the same chat.
#[tauri::command(root = "crate")]
pub async fn delete_messages_from(
    state: State<'_, AppState>,
    chat_id: String,
    message_id: String,
) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    delete_from(&state.db, &chat_id, &message_id).await
}

pub(crate) async fn delete_from(db: &sqlx::SqlitePool, chat_id: &str, message_id: &str) -> AppResult<()> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let (from, ids) = remove_from(&mut tx, chat_id, message_id).await?;
    tx.commit().await?;
    crate::remote::share::chat_rewritten(chat_id);
    note_removed(db, chat_id, from, ids.len()).await;
    sqlx::query("UPDATE chats SET updated_at = ?1 WHERE id = ?2").bind(now_ts()).bind(chat_id).execute(db).await?;
    Ok(())
}

/// Deletes one participant's messages in the latest round (everything that
/// participant produced since the last user message). `zone_id = None` targets
/// the primary turn; `Some(z)` targets that perspective zone. Siblings and
/// earlier rounds stay intact.
#[tauri::command(root = "crate")]
pub async fn delete_participant_messages(
    state: State<'_, AppState>,
    chat_id: String,
    zone_id: Option<String>,
) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    crate::commands::messages::require_chat(&state.db, &chat_id).await?;
    remove_answer(&state.db, &chat_id, zone_id.as_deref()).await?;
    crate::remote::share::chat_rewritten(&chat_id);
    Ok(())
}

/// [`delete_participant_messages`], and what per-participant regenerate starts with: the ids it deleted.
pub async fn remove_answer(db: &sqlx::SqlitePool, chat_id: &str, zone_id: Option<&str>) -> AppResult<Vec<String>> {
    // A message steered into a running turn starts no round: a side-by-side answer may have been saved before it.
    let last_user_ts: Option<i64> = sqlx::query_scalar(&format!(
        "SELECT created_at FROM messages m WHERE chat_id = ?1 AND role = 'user'
           AND (?2 IS NULL OR NOT EXISTS (
             SELECT 1 FROM session_events s JOIN session_events e ON e.chat_id = s.chat_id AND e.turn_id = s.turn_id
              WHERE s.chat_id = ?1 AND s.zone_id IS NULL AND s.kind = 'turn_start' AND {} < m.created_at
                AND e.kind IN ('turn_end', 'cancelled', 'turn_error', 'spend_limit') AND {} > m.created_at))
         ORDER BY created_at DESC LIMIT 1",
        crate::events::last_message("s"),
        crate::events::next_message("e")
    ))
    .bind(chat_id)
    .bind(zone_id)
    .fetch_optional(db)
    .await?;
    let Some(ts) = last_user_ts else { return Ok(vec![]); };

    // The participant's own reply, and the answers other zones gave to its
    // `ask_zone` calls (the questions go with it). Answers it gave to others
    // stay: they belong to the zone that asked.
    let (own, asker) = match zone_id {
        Some(_) => ("zone_id = ?3 AND consult_id IS NULL", "?3"),
        None => ("zone_id IS NULL AND ?3 IS NULL", "(SELECT zone_id FROM chats WHERE id = ?1)"),
    };
    Ok(sqlx::query_scalar(&format!(
        "DELETE FROM messages WHERE chat_id = ?1 AND created_at >= ?2 AND role != 'user'
           AND ({own} OR consult_id LIKE {asker} || '.%') RETURNING id"
    ))
    .bind(chat_id)
    .bind(ts)
    .bind(zone_id)
    .fetch_all(db)
    .await?)
}

#[tauri::command(root = "crate")]
pub async fn delete_chat(app: AppHandle, state: State<'_, AppState>, id: String, password: Option<String>, study_sets: Option<String>, undo_seconds: Option<u32>) -> AppResult<()> {
    crate::chat_lock::ensure_may_delete(&state.db, &id, password.as_deref()).await?;
    crate::chat_lock::results::ensure_leads_no_goal(&state.db, &id).await?; // now: with Undo the delete itself comes later, and has nobody to tell
    let sets = !crate::study::sets_to_delete(&state.db, &id, study_sets.as_deref(), None).await?.is_empty();
    match crate::undelete::asked(undo_seconds) {
        Some(seconds) => crate::undelete::hide(&app, &state, "chats", &id, sets, seconds).await,
        None => delete_now(&app, &state, &id, sets).await,
    }
}

/// Delete a chat whose deletion was asked for and allowed; `sets`: with the study sets a locked one made.
pub(crate) async fn delete_now(app: &AppHandle, state: &AppState, id: &str, sets: bool) -> AppResult<()> {
    let sets = if sets { crate::study::sets_to_delete(&state.db, id, Some("delete"), None).await? } else { vec![] };
    crate::chat_lock::hand_down(&state.db, id).await?;
    crate::archive::hand_down(&state.db, id).await?;
    // A running turn would otherwise keep waiting on an approval no window can show any more.
    stop_before_delete(app, state, id).await;
    for set in sets {
        crate::study::delete_set(&state.db, &set).await?; // first: they would show without the chat
    }
    let gone = delete_row(&state.db, id).await?;
    after_delete(&state.db, id).await;
    crate::db::empty_log(&state.db).await;
    if !gone {
        return Err(AppError::NotFound(format!("chat {id}")));
    }
    Ok(())
}

/// A chat's rows that no foreign key takes with it: the event log (0.12.2, deliberately without one), its queued edits and
/// messages, its team's notes, and its own memories (part of it, as sync already has it).
const LEFT_BEHIND: [(&str, &str); 5] = [("session_events", "chat_id"), ("staged_edits", "chat_id"), ("pending_messages", "chat_id"), ("work_notes", "session_id"), ("memories", "scope = 'chat' AND scope_id")];

/// Delete a chat's row, its messages, and their words in the search indexes. False: there was no such chat.
pub(crate) async fn delete_row(db: &sqlx::SqlitePool, id: &str) -> AppResult<bool> {
    Ok(!delete_rows(db, "id", id).await?.is_empty())
}

/// [`delete_row`] for every chat whose `column` (`id` or `project_id`) is `value`; the ids of those deleted.
pub(crate) async fn delete_rows(db: &sqlx::SqlitePool, column: &str, value: &str) -> AppResult<Vec<String>> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let files = crate::commands::attachments::files_of(&mut tx, column, value).await?;
    sqlx::query(&format!("DELETE FROM kb_documents WHERE project_id = ?1 AND kind = 'chat' AND source_id IN (SELECT id FROM chats WHERE {column} = ?2)"))
        .bind(crate::brain::BRAIN_ID)
        .bind(value)
        .execute(&mut *tx)
        .await?;
    // One of the project's deleted by itself a moment ago (`undelete`) ends by its own time, as it was asked.
    let gone: Vec<String> = sqlx::query_scalar(&format!("DELETE FROM chats WHERE {column} = ?1 AND ('{column}' = 'id' OR deleting_at IS NULL) RETURNING id")).bind(value).fetch_all(&mut *tx).await?;
    for id in &gone {
        for (table, column) in LEFT_BEHIND {
            sqlx::query(&format!("DELETE FROM {table} WHERE {column} = ?1")).bind(id).execute(&mut *tx).await?;
        }
    }
    tx.commit().await?;
    crate::commands::attachments::remove_unused(db, files, &gone).await;
    Ok(gone)
}

/// Stop everything still at work in a chat that is about to be deleted.
pub(crate) async fn stop_before_delete(app: &AppHandle, state: &AppState, id: &str) {
    crate::commands::messages::cancel_chat(app, &state.active_streams, &state.tool_approvals, id).await;
    crate::browser::close(id).await;
    for sub in crate::compete::run::delete_chats_of(&state.db, id).await {
        crate::commands::messages::cancel_chat(app, &state.active_streams, &state.tool_approvals, &sub).await;
        after_delete(&state.db, &sub).await;
    }
}

/// What deleting a chat's row leaves behind, cleared. Every path that deletes
/// chats calls this for each one (a project deleted with its chats too).
pub async fn after_delete(db: &sqlx::SqlitePool, id: &str) {
    let id = id.to_string();
    crate::remote::share::chat_deleted(); // a guest reading it is out now
    // Remove the chat's mirrored markdown file too (0.7.2).
    crate::commands::mirror::unmirror_chat_best_effort(db, &id).await;
    // Gone with the row already where [`delete_rows`] deleted it, but for what a turn still stopping has logged since;
    // sync and others delete rows their own way.
    for (table, column) in LEFT_BEHIND {
        sqlx::query(&format!("DELETE FROM {table} WHERE {column} = ?1")).bind(&id).execute(db).await.ok();
    }
    crate::plans::delete_for_chat(db, &id).await;
    crate::tools::outputs::remove(&id);
    if let Err(e) = crate::checkpoints::forget_deleted_chats(db).await {
        tracing::warn!("could not remove a deleted chat's checkpoints: {e}");
    }
    // Tear down any persistent WSL shell owned by this chat, so deleting a chat
    // does not leave an orphaned `bash` running until the idle reaper notices.
    crate::tools::wsl::close_session(&id).await;
    // Terminals are never reaped on idle, so a deleted chat's are only ever
    // stopped here or at app exit.
    crate::tools::terminal::close_session(&id).await;
}

#[tauri::command(root = "crate")]
pub async fn get_messages(
    state: State<'_, AppState>,
    chat_id: String,
    // Only the newest this many (a board's card shows the end of a chat); none: every message.
    last: Option<i64>,
) -> AppResult<Vec<Message>> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    Ok(read_messages(&state.db, &chat_id, last).await?)
}

/// A chat's messages, oldest first: all of them, or the newest `last`.
pub async fn read_messages(db: &sqlx::SqlitePool, chat_id: &str, last: Option<i64>) -> Result<Vec<Message>, sqlx::Error> {
    let mut rows = sqlx::query_as::<_, Message>(
        "SELECT id, chat_id, role, content, tool_calls, tool_call_id, reasoning, zone_id, active_zone_id, edited, created_at, consult_id, agents_asked, author, author_id, author_icon, recalled_memories
         FROM messages WHERE chat_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT ?2",
    )
    .bind(chat_id)
    .bind(last.map_or(-1, |n| n.max(1))) // -1: no limit
    .fetch_all(db)
    .await?;
    rows.reverse();
    crate::chat_lock::say_unreadable(&mut rows);
    crate::commands::messages::own_row_ids(&mut rows);
    Ok(rows)
}

#[tauri::command(root = "crate")]
pub async fn generate_title(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
    // Forced regenerations title the conversation as it now stands; the
    // automatic first-turn pass only has the opening message to go on.
    whole_conversation: Option<bool>,
) -> AppResult<String> {
    let whole_conversation = whole_conversation.unwrap_or(false);
    // Titling sends the conversation to a model.
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let chat = sqlx::query_as::<_, Chat>(&format!(
        "SELECT {CHAT_COLS} FROM chats WHERE id = ?1"
    ))
    .bind(&chat_id)
    .fetch_optional(&state.db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("chat {chat_id}")))?;
    // The automatic pass names untitled chats only: one already named, by the
    // user or by an agent through the API, keeps its name and costs no call.
    if !whole_conversation && chat.title != UNTITLED {
        return Ok(chat.title);
    }

    // Works for both zone-bound chats and simple/quick chats (synthetic zone).
    let (zone, provider) =
        crate::commands::messages::effective_zone_and_provider(&state.db, &chat_id).await?;

    let convo = build_title_context(&state.db, &zone, &chat_id, whole_conversation).await?;
    if convo.is_empty() {
        return Err(AppError::Invalid("no user message yet".into()));
    }

    // A message that is only an image gets a different instruction. Asked to
    // name "the topic" of a wordless turn, models reach for the medium and
    // reply "Image Attachment" or "Uploaded Screenshot" — technically a noun
    // phrase, useless as a row in a list where every such chat gets the same
    // one. Naming what is *in* the picture is the whole value.
    let wordless_image = !whole_conversation && is_image_only(&convo);
    // A wordless image the title model cannot see (no vision, or a provider
    // that sends text only): all it has is the stand-in, so all it can name is
    // the medium — "Attached Image With No Text". The image fallback says the
    // same in one word, without the call.
    if !whole_conversation && only_stand_ins(&convo) {
        let title = fallback_title(&state.db, &chat_id).await;
        if set_title(&state.db, &chat_id, &title, true).await? {
            let _ = app.emit("chat-title-updated", serde_json::json!({ "chatId": chat_id, "title": title }));
            crate::commands::mirror::mirror_chat_best_effort(&state.db, &chat_id).await;
        }
        return Ok(title);
    }
    let subject = if whole_conversation {
        "the conversation above. Weigh what the conversation actually turned out to be about, not only how it opened"
    } else if wordless_image {
        "the image above. Name what the image shows — its subject, not the fact that it is an image, \
         and never the words \"image\", \"photo\", \"screenshot\" or \"attachment\" unless the subject really is one"
    } else {
        "the message above"
    };
    // Name the topic as a noun phrase: "History of Mechanical Pencils", not
    // "Researching the History of Mechanical Pencils" — the chat list is a list
    // of subjects, and a leading verb spends a word restating that it's a chat.
    let instruction = format!(
        "Reply with a title for {subject}. Rules: 3 to 6 words; a noun phrase naming the \
         topic, not a sentence and not starting with a verb; no quotes, no trailing period, \
         no label like \"Title:\". Do not think, explain, or list options — your entire reply \
         must be the title itself and nothing else."
    );

    // The conversation goes in as real messages — same shape the model sees on
    // an ordinary turn, images and all — with the instruction appended last.
    // Deliberately omitted: the system prompt, memories, skills and tools. A
    // title needs the content, not the zone's whole operating context.
    let mut messages = convo;
    messages.push(ChatMessage {
        role: "user".into(),
        content: Some(MessageContent::Text(instruction)),
        tool_calls: None,
        tool_call_id: None,
        name: None,
        reasoning_content: None,
    });

    let req = ChatRequest {
        model: crate::llm::cli::side_model(&provider.base_url, &zone.model),
        messages,
        temperature: Some(0.4),
        max_tokens: Some(TITLE_MAX_TOKENS),
        top_p: None,
        tools: None,
        tool_choice: None,
        reasoning_effort: None,
        chat_template_kwargs: None,
        thinking_extra: Default::default(),
        thinking_ask: None,
        stream_options: None,
        stream: false,
    };

    // Titling is a small request, but it is a request, and it is charged for.
    let measure = {
        let cpt = crate::llm::tokens::chars_per_token(&state.db, &req.model).await;
        crate::llm::tokens::measure_request(&req, cpt)
    };
    let model = req.model.clone();

    let client = LlmClient::new(&state.http, &provider.base_url, provider.api_key.as_deref())
        .for_chat(&chat_id)
        .waits_for_load();
    // The automatic pass still names the chat when the provider will not answer
    // (a zone serving through its fallback, say): the empty reply falls through
    // to the opening message below. A regenerate the user asked for reports it.
    let asked = match crate::remote::share::refuse_cli(&state.db, &chat_id, &provider.base_url).await {
        Ok(()) => request_title(&client, req).await,
        Err(e) => Err(e),
    };
    let resp = match asked {
        Ok(resp) => Some(resp),
        Err(e) if !whole_conversation => {
            tracing::debug!("title request failed ({e}); naming the chat from its first message");
            None
        }
        Err(e) => return Err(e),
    };
    if let Some(resp) = &resp {
        crate::llm::tokens::record_request(&state.db, &chat_id, &provider.id, &model, &measure, resp.usage.as_ref())
            .await;
    }
    let raw = resp
        .as_ref()
        .and_then(|resp| resp.choices.first())
        .and_then(|c| match &c.message.content {
            Some(MessageContent::Text(s)) => Some(s.clone()),
            Some(MessageContent::Parts(parts)) => {
                let joined: String = parts
                    .iter()
                    .filter_map(|p| match p {
                        crate::llm::types::ContentPart::Text { text } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                if joined.is_empty() { None } else { Some(joined) }
            }
            None => None,
        })
        .unwrap_or_default();

    // A model that thought out loud anyway leaves nothing usable behind — a
    // truncated ramble, or a stray line of its own reasoning. Rather than
    // hanging that on the chat, fall back to the opening message's own words.
    let title = match clean_title_candidate(&raw) {
        Some(t) => t,
        None => {
            tracing::debug!("title response wasn't a usable title; falling back to the first message");
            fallback_title(&state.db, &chat_id).await
        }
    };

    // Checked again here: a rename while the model was answering wins.
    if !set_title(&state.db, &chat_id, &title, !whole_conversation).await? {
        let current: String = sqlx::query_scalar("SELECT title FROM chats WHERE id = ?1").bind(&chat_id).fetch_one(&state.db).await?;
        return Ok(current);
    }

    let _ = app.emit(
        "chat-title-updated",
        serde_json::json!({ "chatId": chat_id, "title": title }),
    );

    // The title lives in the mirror's frontmatter + filename (0.7.2).
    crate::commands::mirror::mirror_chat_best_effort(&state.db, &chat_id).await;

    Ok(title)
}

/// Per-message text budget for title context — enough to characterise a turn,
/// short of resending an entire long answer just to name the chat.
const TITLE_TEXT_BUDGET: usize = 2000;
/// Images are by far the expensive part of the request, and they only ever earn
/// their place when there is no text to name the chat from — so at most one, and
/// only from a message that said nothing.
const TITLE_MAX_IMAGES: usize = 1;
/// Output ceiling for the title call — roughly 200 words. A title is a handful
/// of words; anything approaching this is a model thinking out loud, which is
/// cut off rather than paid for. Truncation is safe: what comes back then fails
/// [`clean_title_candidate`] and the chat is named from its opening message.
const TITLE_MAX_TOKENS: i64 = 256;
/// Longest a generated title may be. Past this it isn't a title, it's prose.
const TITLE_MAX_CHARS: usize = 80;
/// Most words a generated title may have. The prompt asks for 3–6; this is the
/// outer bound past which the reply is something other than a title.
const TITLE_MAX_WORDS: usize = 10;

/// Ask for the title with thinking switched off, falling back to a plain
/// request if the provider won't take the switches.
///
/// There is no portable way to turn a thinking model's reasoning off: local
/// servers (vLLM, SGLang, llama.cpp, LM Studio) read `chat_template_kwargs`,
/// newer hosted models read `reasoning_effort: "none"`, and older hosted
/// reasoning models reject both — OpenAI 400s on an unrecognised field, and on
/// `"none"` for the o-series. So both go out on the first attempt and a failure
/// retries clean. Titling is a cheap background call; one wasted round trip
/// against a provider that refuses is a better trade than leaving reasoning on
/// for everyone else, which is what produced titles made of thinking output.
async fn request_title(
    client: &LlmClient<'_>,
    plain: ChatRequest,
) -> AppResult<crate::llm::types::ChatResponse> {
    request_quietly(client, plain).await
}

/// A small one-off request with thinking switched off, falling back to plain
/// if the provider refuses the switches — see `request_title`. Shared with
/// project setup, which asks for a name and an icon on the same terms.
pub(crate) async fn request_quietly(
    client: &LlmClient<'_>,
    plain: ChatRequest,
) -> AppResult<crate::llm::types::ChatResponse> {
    let quiet = ChatRequest {
        reasoning_effort: Some("none".to_string()),
        chat_template_kwargs: Some(serde_json::json!({ "enable_thinking": false })),
        ..plain.clone()
    };
    match client.chat_completion(&quiet).await {
        Ok(resp) => Ok(resp),
        Err(e) if crate::llm::client::is_loading(&e.to_string()) => Err(e),
        Err(e) => {
            tracing::debug!("title request refused with thinking disabled ({e}); retrying plain");
            client.chat_completion(&plain).await
        }
    }
}

/// Pull a usable title out of a model's reply, or `None` if there isn't one.
///
/// The reply is supposed to be the title and nothing else, and often isn't:
/// reasoning models narrate first, some wrap the answer in quotes or a
/// `Title:` label, and a reply cut off mid-thought carries no answer at all.
/// Taking the last non-empty line and hoping is what put "Here's a thinking
/// process:" in the chat list — so the candidate is cleaned, then checked
/// against what a title can actually look like, and rejected outright if it
/// doesn't fit.
fn clean_title_candidate(raw: &str) -> Option<String> {
    // Tagged reasoning goes first, including an unterminated block (a truncated
    // response), which takes everything after the opening tag with it.
    let stripped = crate::llm::thinking::strip_thinking_of_reply(raw);
    let line = stripped.lines().map(str::trim).filter(|l| !l.is_empty()).next_back()?;

    // Markdown decoration, a leading list marker, and the label a model reaches
    // for when it can't just answer.
    let mut t = line.trim_start_matches(['-', '*', '•', '#', '>']).trim();
    for label in ["Title:", "title:", "TITLE:", "Final:", "Chat title:", "Output:"] {
        if let Some(rest) = t.strip_prefix(label) {
            t = rest.trim();
        }
    }
    let t = t
        .trim_matches(|c: char| c == '"' || c == '\'' || c == '`' || c == '*' || c == '#')
        .trim()
        .trim_end_matches('.')
        .trim();

    if t.is_empty() || t.chars().count() > TITLE_MAX_CHARS {
        return None;
    }
    // A trailing colon means a heading over something that got cut off; a code
    // fence or tag means the model is still mid-output.
    if t.ends_with(':') || t.contains("```") || t.contains('<') {
        return None;
    }
    let words = t.split_whitespace().count();
    if words == 0 || words > TITLE_MAX_WORDS {
        return None;
    }
    // Must read as a name, not punctuation or a numbered step.
    if !t.chars().any(|c| c.is_alphanumeric()) {
        return None;
    }
    Some(t.to_string())
}

/// Name the chat from its own opening message — the same thing the app does
/// when automatic titling is switched off. Used when the model's reply isn't a
/// title, which beats hanging "New Chat" (or a line of reasoning) on a chat
/// whose first message says exactly what it's about.
async fn fallback_title(db: &sqlx::SqlitePool, chat_id: &str) -> String {
    let first: Option<(String,)> = sqlx::query_as(
        "SELECT content FROM messages WHERE chat_id = ?1 AND role = 'user'
         ORDER BY created_at ASC LIMIT 1",
    )
    .bind(chat_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten();

    let content = first.map(|(c,)| c).unwrap_or_default();
    let text = extract_text_from_content_json(&content);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        // A wordless opening message is almost always an image, and naming it
        // beats leaving the row reading "New Chat" forever.
        return image_only_title(count_images_in_content_json(&content))
            .unwrap_or_else(|| "New Chat".to_string());
    }
    let short = truncate_chars(&text, TITLE_MAX_CHARS - 1);
    short.trim().to_string()
}

/// Builds the conversation the title model sees.
///
/// Images are the exception, not the rule (0.9.9): a message that carries any
/// text is titled from that text, and only a wordless turn — a bare screenshot
/// with nothing said about it — sends its image, at low detail, at most one per
/// request, and only to a model that accepts image input. Everything else names
/// the attachment in a line of text so the model knows the turn wasn't empty.
///
/// Tool traffic is dropped entirely: tool calls, tool results, and the
/// assistant messages that carry nothing but a tool call. What a chat is
/// *about* lives in the prose.
async fn build_title_context(
    db: &sqlx::SqlitePool,
    zone: &crate::db::models::Zone,
    chat_id: &str,
    whole_conversation: bool,
) -> AppResult<Vec<ChatMessage>> {
    let rows = if whole_conversation {
        sqlx::query_as::<_, Message>(
            "SELECT id, chat_id, role, content, tool_calls, tool_call_id, reasoning, zone_id, active_zone_id, edited, created_at, consult_id
             FROM messages
             WHERE chat_id = ?1 AND zone_id IS NULL AND role IN ('user', 'assistant')
             ORDER BY created_at ASC",
        )
        .bind(chat_id)
        .fetch_all(db)
        .await?
    } else {
        sqlx::query_as::<_, Message>(
            "SELECT id, chat_id, role, content, tool_calls, tool_call_id, reasoning, zone_id, active_zone_id, edited, created_at, consult_id
             FROM messages WHERE chat_id = ?1 AND role = 'user' ORDER BY created_at ASC LIMIT 1",
        )
        .bind(chat_id)
        .fetch_optional(db)
        .await?
        .into_iter()
        .collect()
    };

    // Same resolution order as an ordinary turn: the user's per-model override
    // beats the name heuristic, so a model they've marked vision-capable keeps
    // its images here too.
    let vision_capable = crate::commands::messages::model_vision_capable(db, &zone.model).await;

    let mut out: Vec<ChatMessage> = Vec::new();
    let mut images_used = 0usize;

    for m in rows {
        let stored: Vec<crate::llm::types::ContentPart> =
            serde_json::from_str(&m.content).unwrap_or_default();

        // Text first, images second: whether an image is worth sending depends
        // on whether this message said anything, which isn't known until every
        // part has been walked.
        let mut parts: Vec<crate::llm::types::ContentPart> = Vec::new();
        let mut images: Vec<crate::llm::types::ImageUrl> = Vec::new();
        let mut text_len = 0usize;
        for p in stored {
            match p {
                crate::llm::types::ContentPart::Text { text }
                | crate::llm::types::ContentPart::HiddenText { text } => {
                    let text = if m.role == "assistant" {
                        strip_thinking_blocks(&text)
                    } else {
                        text
                    };
                    let text = text.trim().to_string();
                    if text.is_empty() || text_len >= TITLE_TEXT_BUDGET {
                        continue;
                    }
                    let text = truncate_chars(&text, TITLE_TEXT_BUDGET - text_len);
                    text_len += text.chars().count();
                    parts.push(crate::llm::types::ContentPart::Text { text });
                }
                crate::llm::types::ContentPart::ImageUrl { image_url }
                | crate::llm::types::ContentPart::HiddenImage { image_url } => {
                    images.push(image_url);
                }
                // A title model is not asked to listen or watch; the words
                // around a recording say what it is.
                crate::llm::types::ContentPart::InputAudio { .. }
                | crate::llm::types::ContentPart::VideoUrl { .. } => {}
            }
        }

        // A message that carries text is titled from that text alone — sending
        // the screenshot alongside it costs far more than the words it adds.
        // Only a wordless turn ("<photo>") needs the image, and then just the
        // first one, once per request.
        if text_len == 0 && !images.is_empty() {
            if vision_capable && images_used < TITLE_MAX_IMAGES {
                images_used += 1;
                let mut image_url = images.swap_remove(0);
                image_url.detail = Some("low".to_string());
                parts.push(crate::llm::types::ContentPart::ImageUrl { image_url });
            } else {
                // No vision (or the one image is already spent) — name the
                // attachment so the model knows the turn wasn't empty.
                parts.push(crate::llm::types::ContentPart::Text {
                    text: IMAGE_STAND_IN.to_string(),
                });
            }
        }

        if parts.is_empty() {
            continue;
        }
        let content = if parts.len() == 1 {
            match &parts[0] {
                crate::llm::types::ContentPart::Text { text } => {
                    Some(MessageContent::Text(text.clone()))
                }
                _ => Some(MessageContent::Parts(parts)),
            }
        } else {
            Some(MessageContent::Parts(parts))
        };
        out.push(ChatMessage {
            role: m.role,
            content,
            tool_calls: None,
            tool_call_id: None,
            name: None,
            reasoning_content: None,
        });
    }

    Ok(out)
}

/// Truncate on a character boundary (byte slicing panics on multi-byte input).
fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    crate::util::names::cut(s, max).to_string() + "…"
}

/// Best-effort plain text out of a stored message's JSON content parts.
/// How many images a stored message carries, counting the hidden ones.
///
/// A chat opened with nothing but a screenshot has no text to fall back on, and
/// every path that reached for that text produced either an empty title or
/// "New Chat" — a blank row in the sidebar next to a blank icon.
fn count_images_in_content_json(content_json: &str) -> usize {
    let Ok(parts) = serde_json::from_str::<Vec<serde_json::Value>>(content_json) else {
        return 0;
    };
    parts
        .iter()
        .filter(|p| {
            matches!(
                p.get("type").and_then(|v| v.as_str()),
                Some("image_url") | Some("hidden_image")
            )
        })
        .count()
}

/// Whether the title context is a picture and nothing else — no words for the
/// model to work from, so it has to be told to describe what it sees.
/// What a model that cannot see an image gets in its place.
const IMAGE_STAND_IN: &str = "[image attachment]";

/// Every message is nothing but image stand-ins: there is nothing to title.
fn only_stand_ins(convo: &[ChatMessage]) -> bool {
    !convo.is_empty()
        && convo.iter().all(|m| {
            let t = crate::llm::responses::text_of(&m.content);
            let rest = t.replace(IMAGE_STAND_IN, "");
            t.contains(IMAGE_STAND_IN) && rest.trim().is_empty()
        })
}

fn is_image_only(convo: &[ChatMessage]) -> bool {
    let mut saw_image = false;
    for m in convo {
        match &m.content {
            Some(MessageContent::Parts(parts)) => {
                for p in parts {
                    match p {
                        crate::llm::types::ContentPart::ImageUrl { .. }
                        | crate::llm::types::ContentPart::HiddenImage { .. } => saw_image = true,
                        crate::llm::types::ContentPart::Text { text }
                        | crate::llm::types::ContentPart::HiddenText { text } => {
                            if !text.trim().is_empty() {
                                return false;
                            }
                        }
                        crate::llm::types::ContentPart::InputAudio { .. }
                        | crate::llm::types::ContentPart::VideoUrl { .. } => return false,
                    }
                }
            }
            // Any real text at all — including the "[image attachment]" stand-in
            // used for a model that cannot see — means there is something to
            // read, and the ordinary instruction applies.
            Some(MessageContent::Text(t)) if !t.trim().is_empty() => return false,
            _ => {}
        }
    }
    saw_image
}

/// The title a wordless message gets when nothing better is available.
///
/// Deliberately plain. It is a placeholder for a model-written title, and a
/// guess dressed up as a description ("Screenshot of a Terminal") would be
/// worse than admitting the app only knows an image arrived.
fn image_only_title(count: usize) -> Option<String> {
    match count {
        0 => None,
        1 => Some("Image".to_string()),
        n => Some(format!("{n} Images")),
    }
}

/// A chat on the home screen's list (docs/designs/home-screen.md): one with
/// something in it, and the opening line of its latest message. `line` is None
/// for a locked chat, one kept out of Everything, or with Settings → Appearance
/// → "Last line of each chat" off.
#[derive(Debug, serde::Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HomeChat {
    pub id: String,
    pub line: Option<String>,
    pub at: i64,
}

#[tauri::command(root = "crate")]
pub async fn home_chats(state: State<'_, AppState>, limit: Option<i64>) -> AppResult<Vec<HomeChat>> {
    home_chats_in(&state.db, limit.unwrap_or(12).clamp(1, 50)).await
}

pub async fn home_chats_in(db: &SqlitePool, limit: i64) -> AppResult<Vec<HomeChat>> {
    // Sub-agents' chats are their leader's work, not a place to carry on from.
    let rows: Vec<(String, i64, Option<String>)> = sqlx::query_as(&format!(
        "{}SELECT c.id, c.updated_at, c.project_id FROM chats c
          WHERE c.initiated_by_zone_id IS NULL AND c.deleting_at IS NULL AND c.id NOT IN gone AND EXISTS (SELECT 1 FROM messages m WHERE m.chat_id = c.id)
          ORDER BY c.updated_at DESC LIMIT ?1",
        crate::archive::GONE
    ))
    .bind(limit)
    .fetch_all(db)
    .await?;
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'").fetch_optional(db).await?;
    let lines_on = raw
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get("homeLastLines").and_then(|b| b.as_bool()))
        .unwrap_or(true);
    let locked = crate::chat_lock::locked_chats(db).await?;
    let optout: Vec<(String, String)> = sqlx::query_as("SELECT kind, id FROM brain_optout").fetch_all(db).await?;
    let out_of = |kind: &str, id: &str| optout.iter().any(|(k, i)| k == kind && i == id);
    let mut out = Vec::with_capacity(rows.len());
    for (id, at, project) in rows {
        // Locked: never, not even while unlocked; it is readable over a shoulder.
        let hide = !lines_on || locked.contains_key(&id) || out_of("chat", &id) || project.as_deref().is_some_and(|p| out_of("project", p));
        let line = if hide { None } else { last_line(db, &id).await? };
        out.push(HomeChat { id, line, at });
    }
    Ok(out)
}

/// The opening line of the newest user or primary answer that has words.
async fn last_line(db: &SqlitePool, chat_id: &str) -> AppResult<Option<String>> {
    let recent: Vec<String> = sqlx::query_scalar(
        "SELECT content FROM messages WHERE chat_id = ?1 AND zone_id IS NULL AND role IN ('user', 'assistant')
          ORDER BY created_at DESC LIMIT 4",
    )
    .bind(chat_id)
    .fetch_all(db)
    .await?;
    Ok(recent.iter().find_map(|c| opening_line(&strip_thinking_blocks(&extract_text_from_content_json(c)))))
}

/// The first line of prose: headings, fences, rules and list marks dropped, at most 160 characters.
fn opening_line(text: &str) -> Option<String> {
    let mut in_fence = false;
    let mut heading = None; // a bare heading ("Summary") says little: only used when nothing else
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with("```") { in_fence = !in_fence; continue; }
        if in_fence || t.is_empty() || t.starts_with('|') || t.chars().all(|c| matches!(c, '-' | '*' | '_' | '=')) { continue; }
        let is_heading = t.starts_with('#');
        let t = t.trim_start_matches(['#', '>', '-', '*', '+', ' ']).replace("**", "").replace('`', "");
        let t = t.trim();
        if t.is_empty() { continue; }
        let mut s: String = t.chars().take(160).collect();
        if t.chars().count() > 160 { s.push('…'); }
        if is_heading { heading.get_or_insert(s); continue; }
        return Some(s);
    }
    heading
}

fn extract_text_from_content_json(content_json: &str) -> String {
    if let Ok(parts) = serde_json::from_str::<Vec<serde_json::Value>>(content_json) {
        let mut buf = String::new();
        for p in parts {
            if p.get("type").and_then(|v| v.as_str()) == Some("text") {
                if let Some(t) = p.get("text").and_then(|v| v.as_str()) {
                    if !buf.is_empty() { buf.push('\n'); }
                    buf.push_str(t);
                }
            }
        }
        return buf;
    }
    content_json.to_string()
}

#[cfg(test)]
mod title_tests {
    use super::*;

    #[tokio::test]
    async fn an_automatic_title_only_replaces_new_chat() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::init(dir.path()).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('a', ?1, 0, 0), ('b', 'Named by an agent', 0, 0)")
            .bind(UNTITLED).execute(&db).await.unwrap();
        let title = |id: &'static str| { let db = db.clone(); async move { sqlx::query_scalar::<_, String>("SELECT title FROM chats WHERE id = ?1").bind(id).fetch_one(&db).await.unwrap() } };

        assert!(set_title(&db, "a", "From the first message", true).await.unwrap());
        assert_eq!(title("a").await, "From the first message");
        assert!(!set_title(&db, "b", "From the first message", true).await.unwrap());
        assert_eq!(title("b").await, "Named by an agent");
        // A rename the user asks for always lands.
        assert!(set_title(&db, "b", "Renamed", false).await.unwrap());
        assert_eq!(title("b").await, "Renamed");
    }

    /// The API made its own chats and missed the knowledge default the window's
    /// chats take; it now makes the window's chat, titled when asked.
    #[tokio::test]
    async fn an_api_chat_takes_the_knowledge_default_and_its_title() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::init(dir.path()).await.unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"knowledgeDefaultEnabled\": true}')
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value").execute(&db).await.unwrap();
        let named = insert_titled_chat(&db, None, None, Some(" Fallback check ")).await.unwrap();
        let plain = insert_titled_chat(&db, None, None, None).await.unwrap();
        let stored = |id: String| { let db = db.clone(); async move {
            sqlx::query_as::<_, (String, bool)>("SELECT title, knowledge_enabled FROM chats WHERE id = ?1").bind(id).fetch_one(&db).await.unwrap() } };
        assert_eq!(stored(named.id.clone()).await, ("Fallback check".into(), true));
        assert_eq!(named.title, "Fallback check");
        assert_eq!(stored(plain.id).await, (UNTITLED.into(), true));
    }

    #[test]
    fn accepts_a_bare_title() {
        assert_eq!(
            clean_title_candidate("History of Mechanical Pencils").as_deref(),
            Some("History of Mechanical Pencils")
        );
    }

    #[test]
    fn strips_decoration_and_labels() {
        for raw in [
            "\"History of Mechanical Pencils\"",
            "**History of Mechanical Pencils**",
            "Title: History of Mechanical Pencils",
            "- History of Mechanical Pencils",
            "History of Mechanical Pencils.",
        ] {
            assert_eq!(
                clean_title_candidate(raw).as_deref(),
                Some("History of Mechanical Pencils"),
                "failed on {raw:?}"
            );
        }
    }

    #[test]
    fn takes_the_answer_after_tagged_reasoning() {
        let raw = "<think>Let me consider a few options for this.</think>\nHistory of Mechanical Pencils";
        assert_eq!(
            clean_title_candidate(raw).as_deref(),
            Some("History of Mechanical Pencils")
        );
    }

    #[test]
    fn rejects_reasoning_cut_off_mid_thought() {
        // An unterminated block leaves nothing behind, so there is no title.
        let raw = "<think>Here's a thinking process:\n1. Analyze User Input";
        assert_eq!(clean_title_candidate(raw), None);
    }

    #[test]
    fn rejects_untagged_thinking_left_as_the_last_line() {
        // The failure this guards: reasoning narrated as plain text, truncated
        // before the model ever wrote a title.
        for raw in [
            "Here's a thinking process:",
            "Brainstorming Titles:",
            "3. Determine Title Requirements:",
            "I'll go with the simplest option, which names the topic directly and reads well in a list",
        ] {
            assert_eq!(clean_title_candidate(raw), None, "should reject {raw:?}");
        }
    }

    #[test]
    fn rejects_empty_and_junk() {
        assert_eq!(clean_title_candidate(""), None);
        assert_eq!(clean_title_candidate("   \n  \n"), None);
        assert_eq!(clean_title_candidate("---"), None);
        assert_eq!(clean_title_candidate("```"), None);
    }

    // ─── Image-only chats ────────────────────────────────────────────────────

    /// The reported bug: a chat opened with only a screenshot kept "New Chat"
    /// or went blank, because every fallback reached for text that was not
    /// there.
    #[test]
    fn a_wordless_message_is_named_after_its_images() {
        let one = r#"[{"type":"image_url","image_url":{"url":"data:image/png;base64,AAA"}}]"#;
        assert_eq!(count_images_in_content_json(one), 1);
        assert_eq!(image_only_title(1).as_deref(), Some("Image"));

        let three = r#"[
            {"type":"image_url","image_url":{"url":"a"}},
            {"type":"hidden_image","image_url":{"url":"b"}},
            {"type":"image_url","image_url":{"url":"c"}}
        ]"#;
        assert_eq!(count_images_in_content_json(three), 3);
        assert_eq!(image_only_title(3).as_deref(), Some("3 Images"));
    }

    #[test]
    fn a_message_with_no_images_has_no_image_title() {
        assert_eq!(count_images_in_content_json(r#"[{"type":"text","text":"hi"}]"#), 0);
        assert_eq!(image_only_title(0), None);
        // Malformed content must not panic — it is read back from the database.
        assert_eq!(count_images_in_content_json("not json"), 0);
    }

    fn parts_message(parts: Vec<crate::llm::types::ContentPart>) -> ChatMessage {
        ChatMessage {
            role: "user".into(),
            content: Some(MessageContent::Parts(parts)),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            reasoning_content: None,
        }
    }

    fn image_part() -> crate::llm::types::ContentPart {
        crate::llm::types::ContentPart::ImageUrl {
            image_url: crate::llm::types::ImageUrl {
                url: "data:image/png;base64,AAA".into(),
                detail: None,
            },
        }
    }

    /// Which instruction the model gets turns on this, and asking for "the
    /// topic" of a wordless turn is what produces "Image Attachment".
    #[test]
    fn an_image_with_no_words_asks_the_model_to_describe_it() {
        assert!(is_image_only(&[parts_message(vec![image_part()])]));
    }

    #[test]
    fn an_image_the_model_cannot_see_is_not_sent_for_a_title() {
        let stand_in = |t: &str| ChatMessage {
            role: "user".into(),
            content: Some(MessageContent::Text(t.into())),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            reasoning_content: None,
        };
        assert!(only_stand_ins(&[stand_in(IMAGE_STAND_IN)]));
        assert!(only_stand_ins(&[stand_in(&format!("{IMAGE_STAND_IN}\n{IMAGE_STAND_IN}"))]));
        assert!(!only_stand_ins(&[stand_in(&format!("{IMAGE_STAND_IN} what is this?"))]));
        assert!(!only_stand_ins(&[parts_message(vec![image_part()])]), "a model that sees it gets it");
        assert!(!only_stand_ins(&[]));
    }

    #[test]
    fn any_real_text_uses_the_ordinary_instruction() {
        assert!(!is_image_only(&[parts_message(vec![
            image_part(),
            crate::llm::types::ContentPart::Text { text: "what is this?".into() },
        ])]));

        // The stand-in a non-vision model gets is text too: there is something
        // to read, so the ordinary instruction applies.
        assert!(!is_image_only(&[ChatMessage {
            role: "user".into(),
            content: Some(MessageContent::Text("[image attachment]".into())),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            reasoning_content: None,
        }]));
    }

    #[test]
    fn an_empty_context_is_not_an_image() {
        assert!(!is_image_only(&[]));
        assert!(!is_image_only(&[parts_message(vec![])]));
    }
}

#[cfg(test)]
mod fork_tests {
    use super::*;
    use serde_json::json;

    /// A rename or a zone change is not activity: the chat keeps its place in the sidebar.
    #[tokio::test]
    async fn renaming_a_chat_leaves_its_place() {
        let db = pool().await;
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 'New Chat', 1, 1)").execute(&db).await.unwrap();
        assert!(set_title(&db, "c", "Named", false).await.unwrap());
        set_zone(&db, "c", None).await.unwrap();
        let (title, moved, edited): (String, i64, Option<i64>) =
            sqlx::query_as("SELECT title, updated_at, edited_at FROM chats WHERE id = 'c'").fetch_one(&db).await.unwrap();
        assert_eq!((title.as_str(), moved), ("Named", 1));
        assert!(edited.is_some_and(|e| e > 1));
    }

    #[tokio::test]
    async fn a_chat_is_deleted_whole_or_not_at_all() {
        let db = pool().await;
        for sql in [
            "INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 1, 1)",
            "INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m', 'c', 'user', '[]', 1)",
            "INSERT INTO memories (id, scope, scope_id, content, created_at, updated_at) VALUES ('n', 'chat', 'c', 'x', 1, 1)",
            "CREATE TRIGGER full BEFORE DELETE ON memories BEGIN SELECT RAISE(ABORT, 'full'); END",
        ] {
            sqlx::query(sql).execute(&db).await.unwrap();
        }
        let left = || sqlx::query_scalar::<_, i64>("SELECT (SELECT COUNT(*) FROM chats) + (SELECT COUNT(*) FROM messages) + (SELECT COUNT(*) FROM memories)").fetch_one(&db);
        assert!(super::delete_row(&db, "c").await.is_err());
        assert_eq!(left().await.unwrap(), 3);
        sqlx::query("DROP TRIGGER full").execute(&db).await.unwrap();
        assert!(super::delete_row(&db, "c").await.unwrap());
        assert_eq!(left().await.unwrap(), 0);
    }

    async fn pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&pool).await.unwrap();
        pool
    }

    async fn chat(pool: &SqlitePool, id: &str, parent: Option<&str>, anchor: Option<&str>) {
        sqlx::query(
            "INSERT INTO chats (id, title, parent_chat_id, branched_from_message_id, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 0, 0)",
        )
        .bind(id).bind(format!("chat {id}")).bind(parent).bind(anchor)
        .execute(pool).await.unwrap();
    }

    async fn msg(pool: &SqlitePool, id: &str, chat_id: &str, ts: i64) {
        sqlx::query(
            "INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1,?2,'user',?3,?4)",
        )
        .bind(id).bind(chat_id).bind(json!([{"type":"text","text":id}]).to_string()).bind(ts)
        .execute(pool).await.unwrap();
    }

    #[tokio::test]
    async fn a_branch_from_a_deleted_zones_answer_goes_on_with_the_chats_own_zone() {
        let pool = pool().await;
        chat(&pool, "a", None, None).await;
        msg(&pool, "q", "a", 1).await;
        sqlx::raw_sql("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('own', 'Own', 'm', 0, 0), ('z', 'Z', 'm', 0, 0);
            UPDATE chats SET zone_id = 'own';
            INSERT INTO messages (id, chat_id, role, content, zone_id, created_at) VALUES ('main', 'a', 'assistant', '[]', NULL, 2), ('side', 'a', 'assistant', '[]', 'z', 3)").execute(&pool).await.unwrap();
        crate::commands::zones::delete_zone_in(&pool, "z").await.unwrap();
        let new = branch(&pool, "a".into(), "side".into(), true, Some("z".into()), ForkScope::VisiblePath, false).await.unwrap();
        assert_eq!(new.zone_id.as_deref(), Some("own"));
        let zones: Vec<Option<String>> = sqlx::query_scalar("SELECT zone_id FROM messages WHERE chat_id = ?1 ORDER BY created_at").bind(&new.id).fetch_all(&pool).await.unwrap();
        assert_eq!(zones, [None, None, Some("z".into())], "still beside the chat's own");
        assert!(branch(&pool, "a".into(), "side".into(), true, Some("never was".into()), ForkScope::VisiblePath, false).await.is_err());
    }

    /// Edit & resend took the message out before the new one was sent: refused, both were gone.
    #[tokio::test]
    async fn what_an_edit_replaces_goes_only_with_the_new_message() {
        let pool = pool().await;
        chat(&pool, "a", None, None).await;
        for (id, ts) in [("m1", 1), ("m2", 2), ("m3", 3)] { msg(&pool, id, "a", ts).await; }
        let left = || async { sqlx::query_scalar::<_, String>("SELECT id FROM messages ORDER BY id").fetch_all(&pool).await.unwrap() };
        let mut tx = pool.begin_with(crate::db::WRITE).await.unwrap();
        assert!(remove_from(&mut tx, "other", "m2").await.is_err(), "another chat's message");
        let (from, mut ids) = remove_from(&mut tx, "a", "m2").await.unwrap();
        ids.sort();
        assert_eq!((from, ids), (2, vec!["m2".to_string(), "m3".into()]));
        tx.rollback().await.unwrap();
        assert_eq!(left().await, ["m1", "m2", "m3"]);
        remove_from(&mut *pool.acquire().await.unwrap(), "a", "m2").await.unwrap();
        assert_eq!(left().await, ["m1"]);
    }

    #[tokio::test]
    async fn deleting_what_a_summary_stands_for_deletes_the_summary() {
        let pool = pool().await;
        chat(&pool, "a", None, None).await;
        for (id, ts) in [("m1", 1), ("m2", 2), ("m3", 3)] { msg(&pool, id, "a", ts).await; }
        sqlx::query("UPDATE chats SET context_summary = 'm1 and m2 said', context_summary_through = 2").execute(&pool).await.unwrap();
        let summary = || async { sqlx::query_scalar::<_, Option<String>>("SELECT context_summary FROM chats").fetch_one(&pool).await.unwrap() };
        remove_from(&mut *pool.acquire().await.unwrap(), "a", "m3").await.unwrap();
        assert!(summary().await.is_some(), "it says nothing of m3");
        remove_from(&mut *pool.acquire().await.unwrap(), "a", "m2").await.unwrap();
        assert_eq!(summary().await, None);
    }

    /// A message steered into the turn came after the other zone's answer: asked again, that answer stayed beside the new one.
    #[tokio::test]
    async fn an_answer_given_before_a_steered_message_is_replaced_too() {
        let pool = pool().await;
        chat(&pool, "a", None, None).await;
        for (id, ts) in [("q0", 1), ("q1", 10), ("steer", 30)] { msg(&pool, id, "a", ts).await; }
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Z', 'm', 0, 0)").execute(&pool).await.unwrap();
        for (id, ts) in [("old", 5), ("beside", 20)] {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, zone_id, created_at) VALUES (?1, 'a', 'assistant', '[]', 'z', ?2)")
                .bind(id).bind(ts).execute(&pool).await.unwrap();
        }
        for (kind, ts) in [("turn_start", 11), ("turn_end", 40)] {
            sqlx::query("INSERT INTO session_events (id, chat_id, turn_id, kind, label, created_at) VALUES (?1, 'a', 't1', ?1, '', ?2)")
                .bind(kind).bind(ts).execute(&pool).await.unwrap();
        }
        assert_eq!(remove_answer(&pool, "a", Some("z")).await.unwrap(), ["beside"], "this round's, not the one before");
    }

    /// The same where the messages' times run ahead of the log's, as the app writes both.
    #[tokio::test]
    async fn a_steered_message_starts_no_round_whatever_its_time() {
        for ahead in [0, 3_600_000] {
            let pool = pool().await;
            chat(&pool, "a", None, None).await;
            sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Z', 'm', 0, 0)").execute(&pool).await.unwrap();
            let wait = || tokio::time::sleep(std::time::Duration::from_millis(3));
            msg(&pool, "q1", "a", now_ts() + ahead).await;
            wait().await;
            crate::events::record(&pool, "a", Some("t1"), None, "turn_start", "", None).await;
            wait().await;
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, zone_id, created_at) VALUES ('beside', 'a', 'assistant', '[]', 'z', ?1)")
                .bind(crate::commands::message_time(&pool, "a", now_ts()).await.unwrap()).execute(&pool).await.unwrap();
            wait().await;
            msg(&pool, "steer", "a", crate::commands::message_time(&pool, "a", now_ts()).await.unwrap()).await;
            wait().await;
            crate::events::record(&pool, "a", Some("t1"), None, "turn_end", "", None).await;
            assert_eq!(remove_answer(&pool, "a", Some("z")).await.unwrap(), ["beside"], "{ahead}");
        }
    }

    /// A branch from before a sub-agent was started leaves it behind.
    #[tokio::test]
    async fn a_branch_leaves_a_later_sub_agent_whatever_the_messages_times() {
        for ahead in [0, 3_600_000] {
            let pool = pool().await;
            chat(&pool, "a", None, None).await;
            chat(&pool, "copy", None, None).await;
            let first = now_ts() + ahead;
            msg(&pool, "q1", "a", first).await;
            tokio::time::sleep(std::time::Duration::from_millis(3)).await;
            msg(&pool, "q2", "a", crate::commands::message_time(&pool, "a", now_ts()).await.unwrap()).await;
            tokio::time::sleep(std::time::Duration::from_millis(3)).await;
            crate::events::record(&pool, "a", Some("t1"), None, "turn_start", "", None).await;
            chat(&pool, "agent", Some("a"), None).await;
            sqlx::query("UPDATE chats SET created_at = ?1 WHERE id = 'agent'").bind(now_ts()).execute(&pool).await.unwrap();
            copy_child_chats(&mut pool.acquire().await.unwrap(), "a", "copy", &Default::default(), first).await.unwrap();
            let copied: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chats WHERE parent_chat_id = 'copy'").fetch_one(&pool).await.unwrap();
            assert_eq!(copied, 0, "{ahead}");
        }
    }

    #[tokio::test]
    async fn a_copied_chat_works_the_way_its_source_did() {
        let pool = pool().await;
        chat(&pool, "src", None, None).await;
        chat(&pool, "dst", None, None).await;
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Z', 'm', 0, 0)").execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO chat_subagents (chat_id, zone_id) VALUES ('src', 'z')").execute(&pool).await.unwrap();
        sqlx::query("UPDATE chats SET agent_spec = '{}', work_dir = '/copy', plan_mode = 1, plan_entry = 'manual', rolling_context_tokens = 9 WHERE id = 'src'").execute(&pool).await.unwrap();
        copy_messages_and_attachments(&mut pool.acquire().await.unwrap(), "src", "dst", i64::MAX).await.unwrap();
        let got: (Option<String>, Option<String>, bool, Option<String>, Option<i64>) =
            sqlx::query_as("SELECT agent_spec, work_dir, plan_mode, plan_entry, rolling_context_tokens FROM chats WHERE id = 'dst'").fetch_one(&pool).await.unwrap();
        assert_eq!(got, (Some("{}".into()), None, true, Some("manual".into()), Some(9)));
        let asked: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chat_subagents WHERE chat_id = 'dst'").fetch_one(&pool).await.unwrap();
        assert_eq!(asked, 1);
    }

    #[tokio::test]
    async fn the_newest_messages_come_oldest_first() {
        let db = pool().await;
        chat(&db, "a", None, None).await;
        chat(&db, "b", None, None).await;
        for (id, ts) in [("m1", 1), ("m2", 2), ("m3", 2), ("m4", 3)] { // two in the same moment keep their order
            msg(&db, id, "a", ts).await;
        }
        msg(&db, "other", "b", 9).await;
        for (last, want) in [(None, vec!["m1", "m2", "m3", "m4"]), (Some(2), vec!["m3", "m4"]), (Some(99), vec!["m1", "m2", "m3", "m4"]), (Some(-5), vec!["m4"])] {
            let got: Vec<String> = read_messages(&db, "a", last).await.unwrap().into_iter().map(|m| m.id).collect();
            assert_eq!(got, want, "last {last:?}");
        }
    }

    async fn count(pool: &SqlitePool, chat_id: &str) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE chat_id = ?1")
            .bind(chat_id).fetch_one(pool).await.unwrap()
    }

    #[test]
    fn an_unknown_scope_is_the_safe_one() {
        assert_eq!(ForkScope::parse(None), ForkScope::VisiblePath);
        assert_eq!(ForkScope::parse(Some("nonsense")), ForkScope::VisiblePath);
        assert_eq!(ForkScope::parse(Some("branches")), ForkScope::WithBranches);
        assert_eq!(ForkScope::parse(Some("all")), ForkScope::All);
        assert!(!ForkScope::VisiblePath.carries_children());
        assert!(ForkScope::WithBranches.carries_children());
        assert!(ForkScope::All.carries_children());
    }

    /// The cut is what separates "up to here" from "all of it", and it has to
    /// be inclusive of the pivot itself.
    #[tokio::test]
    async fn the_copy_stops_where_it_was_told_to() {
        let pool = pool().await;
        chat(&pool, "src", None, None).await;
        chat(&pool, "dst", None, None).await;
        for (i, ts) in [("m1", 10), ("m2", 20), ("m3", 30)] {
            msg(&pool, i, "src", ts).await;
        }

        let map = copy_messages_and_attachments(&mut *pool.acquire().await.unwrap(), "src", "dst", 20).await.unwrap();
        assert_eq!(count(&pool, "dst").await, 2);
        assert!(map.contains_key("m1") && map.contains_key("m2"));
        assert!(!map.contains_key("m3"), "the turn after the cut must not come along");
    }

    #[tokio::test]
    async fn a_branch_still_knows_what_the_host_added_to_a_guests_answer() {
        let db = pool().await;
        for id in ["src", "dst"] {
            chat(&db, id, None, None).await;
        }
        for (id, ts) in [("m1", 1), ("m2", 2), ("m3", 3)] {
            msg(&db, id, "src", ts).await;
        }
        sqlx::query("UPDATE messages SET author = 'Ana' WHERE id = 'm1'").execute(&db).await.unwrap();
        for added in ["m2", "m3"] {
            crate::events::record(&db, "src", None, None, "guest_steer", "", Some(json!({ "message": added }))).await;
        }
        copy_messages_and_attachments(&mut *db.acquire().await.unwrap(), "src", "dst", 2).await.unwrap();
        let notes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM session_events WHERE chat_id = 'dst' AND kind = 'guest_steer'").fetch_one(&db).await.unwrap();
        assert_eq!(notes, 1, "only for what was copied");
        crate::remote::share::start(&db, "dst", Some(1.0), None).await.unwrap();
        assert_eq!(crate::remote::share::asked_again(&db, "dst").await.unwrap().expect("Ana's question").name, "Ana");
    }

    /// It breaks off at the last thing it copies: nothing of the branch is left.
    #[tokio::test]
    async fn a_branch_is_made_whole_or_not_at_all() {
        let pool = pool().await;
        chat(&pool, "src", None, None).await;
        for i in 0..200 {
            msg(&pool, &format!("m{i}"), "src", i).await;
        }
        sqlx::query("INSERT INTO attachments (id, message_id, chat_id, file_name, file_type, storage_path, created_at) VALUES ('a', 'm3', 'src', 'n.txt', 'text', '/n.txt', 3)").execute(&pool).await.unwrap();
        chat(&pool, "kid", Some("src"), Some("m3")).await;
        msg(&pool, "k", "kid", 5).await;
        let whole = |t: &'static str| { let pool = pool.clone(); async move { sqlx::query_scalar::<_, i64>(&format!("SELECT COUNT(*) FROM {t}")).fetch_one(&pool).await.unwrap() } };
        let fork = || branch(&pool, "src".into(), "m199".into(), false, None, ForkScope::All, false);

        sqlx::query("CREATE TRIGGER full BEFORE INSERT ON messages WHEN NEW.content LIKE '%\"k\"%' BEGIN SELECT RAISE(ABORT, 'full'); END").execute(&pool).await.unwrap();
        assert!(fork().await.is_err());
        assert_eq!((whole("chats").await, whole("messages").await, whole("attachments").await), (2, 201, 1));

        sqlx::query("DROP TRIGGER full").execute(&pool).await.unwrap();
        let made = fork().await.unwrap();
        assert_eq!((whole("chats").await, whole("messages").await, whole("attachments").await), (4, 402, 2));
        let same: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM attachments a JOIN messages m ON m.id = a.message_id WHERE a.chat_id = ?1 AND m.chat_id = ?1 AND m.created_at = 3 AND a.storage_path = '/n.txt'").bind(&made.id).fetch_one(&pool).await.unwrap();
        assert_eq!(same, 1, "the copy's file hangs from the copy's message");
        let turned: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages a JOIN messages b ON b.chat_id = a.chat_id AND b.rowid > a.rowid AND b.created_at < a.created_at WHERE a.chat_id = ?1").bind(&made.id).fetch_one(&pool).await.unwrap();
        assert_eq!(turned, 0, "in the order they were said");
    }

    /// A branch points at a message; its copy has to point at *that message's
    /// copy*, or the fork's tree hangs off ids belonging to another chat.
    #[tokio::test]
    async fn a_branch_is_re_anchored_onto_the_copied_message() {
        let pool = pool().await;
        chat(&pool, "src", None, None).await;
        chat(&pool, "dst", None, None).await;
        msg(&pool, "m1", "src", 10).await;
        chat(&pool, "kid", Some("src"), Some("m1")).await;
        msg(&pool, "k1", "kid", 15).await;

        let map = copy_messages_and_attachments(&mut *pool.acquire().await.unwrap(), "src", "dst", i64::MAX).await.unwrap();
        copy_child_chats(&mut *pool.acquire().await.unwrap(), "src", "dst", &map, i64::MAX).await.unwrap();

        let (new_kid, anchor): (String, Option<String>) = sqlx::query_as(
            "SELECT id, branched_from_message_id FROM chats WHERE parent_chat_id = 'dst'",
        )
        .fetch_one(&pool).await.unwrap();
        assert_eq!(anchor.as_deref(), map.get("m1").map(|s| s.as_str()));
        assert_eq!(count(&pool, &new_kid).await, 1, "the child's own history comes with it");
    }

    /// A branch taken off a turn this fork stopped short of cannot come along —
    /// it would hang from a message the fork does not have.
    #[tokio::test]
    async fn a_branch_past_the_cut_is_left_behind() {
        let pool = pool().await;
        chat(&pool, "src", None, None).await;
        chat(&pool, "dst", None, None).await;
        msg(&pool, "m1", "src", 10).await;
        msg(&pool, "m2", "src", 30).await;
        chat(&pool, "late", Some("src"), Some("m2")).await;

        let map = copy_messages_and_attachments(&mut *pool.acquire().await.unwrap(), "src", "dst", 20).await.unwrap();
        copy_child_chats(&mut *pool.acquire().await.unwrap(), "src", "dst", &map, 20).await.unwrap();

        let kids: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chats WHERE parent_chat_id = 'dst'")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(kids, 0);
    }

    /// A sub-agent chat has no anchor message — it belongs to the chat, not to
    /// one of its turns — so it travels whenever its parent does.
    #[tokio::test]
    async fn a_sub_agent_run_has_no_anchor_and_still_travels() {
        let pool = pool().await;
        chat(&pool, "src", None, None).await;
        chat(&pool, "dst", None, None).await;
        msg(&pool, "m1", "src", 10).await;
        chat(&pool, "agent", Some("src"), None).await;

        let map = copy_messages_and_attachments(&mut *pool.acquire().await.unwrap(), "src", "dst", i64::MAX).await.unwrap();
        copy_child_chats(&mut *pool.acquire().await.unwrap(), "src", "dst", &map, i64::MAX).await.unwrap();

        let kids: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chats WHERE parent_chat_id = 'dst'")
            .fetch_one(&pool).await.unwrap();
        assert_eq!(kids, 1);
    }

    /// A sub-agent spawned by a turn past the cut stays behind with that turn;
    /// one spawned before it travels, along with whatever hangs off it however
    /// late that was made.
    #[tokio::test]
    async fn a_sub_agent_run_past_the_cut_is_left_behind() {
        let pool = pool().await;
        chat(&pool, "src", None, None).await;
        chat(&pool, "dst", None, None).await;
        msg(&pool, "m1", "src", 10).await;
        msg(&pool, "m2", "src", 30).await;
        chat(&pool, "early", Some("src"), None).await;
        chat(&pool, "late", Some("src"), None).await;
        chat(&pool, "early_kid", Some("early"), None).await;
        for (id, ts) in [("early", 12), ("late", 32), ("early_kid", 40)] {
            sqlx::query("UPDATE chats SET created_at = ?1 WHERE id = ?2")
                .bind(ts).bind(id).execute(&pool).await.unwrap();
        }

        let map = copy_messages_and_attachments(&mut *pool.acquire().await.unwrap(), "src", "dst", 20).await.unwrap();
        copy_child_chats(&mut *pool.acquire().await.unwrap(), "src", "dst", &map, 20).await.unwrap();

        let kids: Vec<String> = sqlx::query_scalar("SELECT title FROM chats WHERE parent_chat_id = 'dst'")
            .fetch_all(&pool).await.unwrap();
        assert_eq!(kids, vec!["chat early".to_string()]);
        let grandkids: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM chats WHERE parent_chat_id = (SELECT id FROM chats WHERE parent_chat_id = 'dst')",
        )
        .fetch_one(&pool).await.unwrap();
        assert_eq!(grandkids, 1, "a run carried whole carries its own children");
    }

    /// A branch with a password of its own is copied with it, so the same password opens the copy.
    #[tokio::test]
    async fn a_child_with_its_own_lock_is_copied_with_it() {
        let pool = pool().await;
        for (id, parent) in [("lk-src", None), ("lk-dst", None), ("lk-kid", Some("lk-src")), ("lk-open", Some("lk-src"))] {
            chat(&pool, id, parent, None).await;
        }
        sqlx::query("UPDATE chats SET lock_kind = 'chat', lock_hash = 'h', lock_public = 'p', lock_secret = 's', lock_secret_app = 'a', sealed_title = 'st', sealed_summary = 'ss' WHERE id = 'lk-kid'")
            .execute(&pool).await.unwrap();
        copy_child_chats(&mut *pool.acquire().await.unwrap(), "lk-src", "lk-dst", &Default::default(), i64::MAX).await.unwrap();
        let locks: Vec<Option<String>> = sqlx::query_scalar(
            "SELECT lock_kind || lock_hash || lock_public || lock_secret || lock_secret_app || sealed_title || sealed_summary FROM chats WHERE parent_chat_id = 'lk-dst' ORDER BY 1",
        )
        .fetch_all(&pool).await.unwrap();
        assert_eq!(locks, [None, Some("chathpsastss".into())]);
    }

    /// A continuation fork hangs under the chat it copies, so it is among the
    /// children being copied. It must not copy itself into itself.
    #[tokio::test]
    async fn a_continuation_fork_does_not_copy_itself() {
        let pool = pool().await;
        chat(&pool, "src", None, None).await;
        msg(&pool, "m1", "src", 10).await;
        chat(&pool, "kid", Some("src"), Some("m1")).await;
        chat(&pool, "dst", Some("src"), Some("m1")).await;

        let map = copy_messages_and_attachments(&mut *pool.acquire().await.unwrap(), "src", "dst", i64::MAX).await.unwrap();
        copy_child_chats(&mut *pool.acquire().await.unwrap(), "src", "dst", &map, i64::MAX).await.unwrap();

        let kids: Vec<String> = sqlx::query_scalar("SELECT title FROM chats WHERE parent_chat_id = 'dst'")
            .fetch_all(&pool).await.unwrap();
        assert_eq!(kids, vec!["chat kid".to_string()]);
    }

    /// A branch of a branch. The recursion has to re-link each level against
    /// the level above it, not against the original.
    #[tokio::test]
    async fn the_whole_subtree_comes_across() {
        let pool = pool().await;
        chat(&pool, "src", None, None).await;
        chat(&pool, "dst", None, None).await;
        msg(&pool, "m1", "src", 10).await;
        chat(&pool, "kid", Some("src"), Some("m1")).await;
        msg(&pool, "k1", "kid", 15).await;
        chat(&pool, "grandkid", Some("kid"), Some("k1")).await;
        msg(&pool, "g1", "grandkid", 18).await;

        let map = copy_messages_and_attachments(&mut *pool.acquire().await.unwrap(), "src", "dst", i64::MAX).await.unwrap();
        copy_child_chats(&mut *pool.acquire().await.unwrap(), "src", "dst", &map, i64::MAX).await.unwrap();

        let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chats").fetch_one(&pool).await.unwrap();
        // src, kid, grandkid, dst, and the two copies underneath dst.
        assert_eq!(total, 6);
        let new_kid: String = sqlx::query_scalar("SELECT id FROM chats WHERE parent_chat_id = 'dst'")
            .fetch_one(&pool).await.unwrap();
        let grandkids: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chats WHERE parent_chat_id = ?1")
            .bind(&new_kid).fetch_one(&pool).await.unwrap();
        assert_eq!(grandkids, 1, "the branch of the branch re-linked onto the new middle chat");
    }
}

/// What a manual compaction did.
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactReport {
    pub method: String,
    /// Messages now at or before the cutoff; 0 when there was nothing to do.
    pub messages: i64,
    /// Why nothing changed, when nothing did — said rather than left to a
    /// silent `messages: 0` (audit B).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Compact a chat's context on the user's say-so (0.18), from the button under
/// the composer. `smart` is the free rule-based rewrite; `summary` asks the
/// chat's model to write one, which is a full-context request.
#[tauri::command(root = "crate")]
pub async fn compact_chat(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
    method: String,
) -> AppResult<CompactReport> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let mut note = None;
    let (n, text) = match method.as_str() {
        "smart" => {
            use crate::tools::smart_compact as smart;
            let keep = smart::DEFAULT_KEEP_RECENT;
            let cpt = crate::llm::tokens::DEFAULT_CHARS_PER_TOKEN;
            let before = smart::saved_tokens(&state.db, &chat_id, cpt).await;
            let n = smart::compact(&state.db, &chat_id, keep).await?;
            note = match n {
                None => Some(format!(
                    "Nothing to compact yet: this chat is short. Smart compact leaves the newest {keep} messages as they are."
                )),
                Some(_) if smart::saved_tokens(&state.db, &chat_id, cpt).await <= before => Some(format!(
                    "Nothing more to trim: the older messages hold no long tool output, and the newest {keep} are left as they are."
                )),
                Some(_) => None,
            };
            (n, "You trimmed old tool output (smart compaction)")
        }
        "summary" => {
            let (zone, provider) =
                crate::commands::messages::effective_zone_and_provider(&state.db, &chat_id).await?;
            let n = crate::tools::compact::auto_compact(&state.db, &state.http, &chat_id, &zone, &provider)
                .await?;
            if n.is_none() {
                note = Some("Nothing to summarize yet: this chat is short.".into());
            }
            (n, "You had the model summarize the earlier conversation")
        }
        other => {
            return Err(crate::error::AppError::Invalid(format!(
                "unknown compaction method '{other}' (expected smart or summary)"
            )))
        }
    };
    // A compact that freed nothing says so in `note` and leaves no event.
    if let (Some(count), None) = (n, &note) {
        crate::events::record(
            &state.db,
            &chat_id,
            None,
            None,
            "compacted",
            format!("{text} across {count} messages"),
            Some(serde_json::json!({ "method": method, "messages": count })),
        )
        .await;
    }
    let _ = app.emit("chats-changed", serde_json::json!({}));
    Ok(CompactReport { method, messages: n.unwrap_or(0), note })
}

/// Set (or clear, with `None`) a chat's rolling context limit (0.18). `0`
/// turns rolling off for this chat whatever the global default says.
#[tauri::command(root = "crate")]
pub async fn set_chat_rolling_context(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
    tokens: Option<i64>,
) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    sqlx::query("UPDATE chats SET rolling_context_tokens = ?1, edited_at = ?2 WHERE id = ?3")
        .bind(tokens.map(|n| n.max(0)))
        .bind(now_ts())
        .bind(&chat_id)
        .execute(&state.db)
        .await?;
    let _ = app.emit("chats-changed", serde_json::json!({}));
    Ok(())
}

/// What the model marked important in a chat (0.18), oldest first.
#[tauri::command(root = "crate")]
pub async fn list_context_pins(
    state: State<'_, AppState>,
    chat_id: String,
) -> AppResult<Vec<crate::tools::rolling::Pin>> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    Ok(crate::tools::rolling::pins(&state.db, &chat_id).await)
}

/// Remove a note from a chat's marked-important list.
#[tauri::command(root = "crate")]
pub async fn delete_context_pin(
    state: State<'_, AppState>,
    chat_id: String,
    pin_id: String,
) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    if crate::tools::rolling::delete(&state.db, &chat_id, &pin_id).await? == 0 {
        return Err(AppError::NotFound(format!("pin {pin_id} in chat {chat_id}")));
    }
    Ok(())
}

#[cfg(test)]
mod snapshot_tests {
    /// A branch that carries its sub-agent chats carries their zone snapshots
    /// too, as the branch itself does (bug sweep 5).
    #[tokio::test]
    async fn copied_sub_agent_chats_keep_their_zone_snapshots() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Z', 'm', 0, 0)").execute(&db).await.unwrap();
        for (id, parent) in [("p", None), ("d", None), ("sub", Some("p"))] {
            sqlx::query("INSERT INTO chats (id, title, parent_chat_id, initiated_by_zone_id, created_at, updated_at) VALUES (?1, 't', ?2, ?3, 0, 0)")
                .bind(id)
                .bind(parent)
                .bind(parent.map(|_| "z"))
                .execute(&db)
                .await
                .unwrap();
        }
        sqlx::query("INSERT INTO chat_zone_snapshots (chat_id, zone_id, zone_json, zone_updated_at, taken_at) VALUES ('sub', 'z', '{}', 0, 0)")
            .execute(&db)
            .await
            .unwrap();
        super::copy_child_chats(&mut *db.acquire().await.unwrap(), "p", "d", &Default::default(), i64::MAX).await.unwrap();
        let n: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM chat_zone_snapshots s JOIN chats c ON c.id = s.chat_id WHERE c.parent_chat_id = 'd'",
        )
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(n, 1);
    }
}

#[cfg(test)]
mod perspective_tests {
    /// The primary never doubles as a perspective, so it never answers twice (sweep 35).
    #[tokio::test]
    async fn the_primary_zone_is_never_also_a_perspective() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for z in ["a", "b"] {
            sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES (?1, ?1, 'm', 0, 0)").bind(z).execute(&db).await.unwrap();
        }
        sqlx::query("INSERT INTO chats (id, title, zone_id, smart_routing, created_at, updated_at) VALUES ('c', 't', 'a', 1, 0, 0)").execute(&db).await.unwrap();
        let persp = |db: sqlx::SqlitePool| async move {
            sqlx::query_scalar::<_, String>("SELECT zone_id FROM chat_zones WHERE chat_id = 'c'").fetch_all(&db).await.unwrap()
        };
        assert!(matches!(super::add_perspective(&db, "c", "a").await, Err(crate::error::AppError::Invalid(_))));
        assert!(matches!(super::add_perspective(&db, "gone", "b").await, Err(crate::error::AppError::NotFound(_))));
        super::add_perspective(&db, "c", "b").await.unwrap();
        assert_eq!(persp(db.clone()).await, ["b"]);
        // Promoting the perspective to primary takes it off the perspectives, and smart routing off.
        super::set_zone(&db, "c", Some("b")).await.unwrap();
        assert!(persp(db.clone()).await.is_empty());
        let smart: i64 = sqlx::query_scalar("SELECT smart_routing FROM chats WHERE id = 'c'").fetch_one(&db).await.unwrap();
        assert_eq!(smart, 0);
    }

    /// Side by side: each model gets a zone only this chat has, asking again reuses it, and it goes with
    /// the last chat that shows its answers, or stays once kept.
    #[tokio::test]
    async fn models_asked_side_by_side_leave_no_zones_behind() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for p in ["p1", "p2"] {
            sqlx::query("INSERT INTO providers (id, name, base_url, created_at) VALUES (?1, ?1, 'http://x', 0)").bind(p).execute(&db).await.unwrap();
        }
        for c in ["c", "branch"] {
            sqlx::query("INSERT INTO chats (id, title, smart_routing, created_at, updated_at) VALUES (?1, 't', 1, 0, 0)").bind(c).execute(&db).await.unwrap();
        }
        let m = |p: &str, m: &str| super::ModelRef { provider_id: p.into(), model: m.into() };
        let count = |db: sqlx::SqlitePool| async move { sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM zones").fetch_one(&db).await.unwrap() };

        assert!(matches!(super::set_models(&db, "c", vec![]).await, Err(crate::error::AppError::Invalid(_))));
        assert!(matches!(super::set_models(&db, "c", vec![m("p1", " ")]).await, Err(crate::error::AppError::Invalid(_))));
        assert!(matches!(super::set_models(&db, "c", vec![m("p1", "a"), m("gone", "b")]).await, Err(crate::error::AppError::NotFound(_))));
        assert_eq!(count(db.clone()).await, 0, "a refused ask makes nothing");

        let two = super::set_models(&db, "c", vec![m("p1", "org/a"), m("p2", "a"), m("p1", "org/a")]).await.unwrap();
        assert_eq!(two.iter().map(|z| z.name.as_str()).collect::<Vec<_>>(), ["a", "a (p2)"]);
        assert_ne!(two[0].accent_color, two[1].accent_color);
        let chat: (Option<String>, i64, Option<String>) = sqlx::query_as("SELECT zone_id, smart_routing, zone_layout FROM chats WHERE id = 'c'").fetch_one(&db).await.unwrap();
        assert_eq!(chat, (Some(two[0].id.clone()), 0, Some("columns".into())));
        assert!(crate::commands::zones::zones_in(&db, false).await.unwrap().is_empty(), "no list of zones shows them");
        assert_eq!(crate::commands::zones::zones_in(&db, true).await.unwrap().len(), 2);

        // A third, and the other two are the zones they were.
        let three = super::set_models(&db, "c", vec![m("p1", "org/a"), m("p2", "a"), m("p2", "b")]).await.unwrap();
        assert_eq!((&three[0].id, &three[1].id), (&two[0].id, &two[1].id));
        assert_eq!(count(db.clone()).await, 3);

        // One is kept, one answers in a branch; the third goes with the chat.
        crate::commands::zones::keep(&db, &three[2].id).await.unwrap();
        super::set_zone(&db, "branch", Some(&three[0].id)).await.unwrap();
        sqlx::query("DELETE FROM chats WHERE id = 'c'").execute(&db).await.unwrap();
        let left: Vec<(String, Option<String>)> = sqlx::query_as("SELECT name, chat_id FROM zones ORDER BY name").fetch_all(&db).await.unwrap();
        assert_eq!(left, [("a".to_string(), Some("branch".to_string())), ("b".to_string(), None)]);
        sqlx::query("DELETE FROM chats WHERE id = 'branch'").execute(&db).await.unwrap();
        assert_eq!(count(db.clone()).await, 1);
    }
}

#[cfg(test)]
mod home_tests {
    use super::*;

    /// The home list: chats with words, newest first, no sub-agents; locked and
    /// opted-out chats never show a line, and the setting turns lines off.
    #[tokio::test]
    async fn home_chats_show_lines_only_where_they_may() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Z', 'm', 0, 0)").execute(&db).await.unwrap();
        for (id, at, sub, lock) in [("open", 5, false, None), ("sub", 9, true, None), ("locked", 8, false, Some("chat")), ("empty", 10, false, None), ("hidden", 7, false, None)] {
            sqlx::query("INSERT INTO chats (id, title, initiated_by_zone_id, lock_kind, created_at, updated_at) VALUES (?1, 't', ?2, ?3, 0, ?4)")
                .bind(id).bind(sub.then_some("z")).bind(lock).bind(at).execute(&db).await.unwrap();
        }
        for (i, chat) in ["open", "sub", "locked", "hidden"].iter().enumerate() {
            let content = serde_json::json!([{ "type": "text", "text": format!("## Heading\n\n**Wires** hold for {chat}\nmore") }]).to_string();
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, ?2, 'assistant', ?3, ?4)")
                .bind(format!("m{i}")).bind(chat).bind(content).bind(i as i64).execute(&db).await.unwrap();
        }
        sqlx::query("INSERT INTO brain_optout (kind, id) VALUES ('chat', 'hidden')").execute(&db).await.unwrap();
        let got = home_chats_in(&db, 10).await.unwrap();
        assert_eq!(got.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["locked", "hidden", "open"]);
        assert_eq!(got[2].line.as_deref(), Some("Wires hold for open"));
        assert_eq!(got[0].line, None);
        assert_eq!(got[1].line, None);
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"homeLastLines\": false}')
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value").execute(&db).await.unwrap();
        assert!(home_chats_in(&db, 10).await.unwrap().iter().all(|c| c.line.is_none()));
    }

    #[test]
    fn the_opening_line_skips_code_and_marks() {
        assert_eq!(opening_line("```\ncode\n```\n---\n> - Done: `x`").as_deref(), Some("Done: x"));
        assert_eq!(opening_line("\n\n"), None);
        assert_eq!(opening_line("# Summary\n\nAll good").as_deref(), Some("All good"));
        assert_eq!(opening_line("## Only a title").as_deref(), Some("Only a title"));
        assert_eq!(opening_line(&"a".repeat(200)).map(|s| s.chars().count()), Some(161));
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn a_sub_agent_whose_turn_failed_says_so_in_the_list_and_to_its_leader() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("PRAGMA foreign_keys = OFF").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, initiated_by_zone_id, created_at, updated_at) VALUES ('s', 't', 'z', 0, 0)").execute(&db).await.unwrap();
        let ended = || async { sqlx::query_as::<_, crate::db::models::Chat>(&super::list_sql()).fetch_one(&db).await.unwrap().agent_ended };
        for (turn, kind, want) in [("t1", "turn_error", Some("failed")), ("t2", "cancelled", Some("stopped")), ("t3", "turn_end", None)] {
            crate::events::record(&db, "s", Some(turn), None, "turn_start", "x", None).await;
            crate::events::record(&db, "s", Some(turn), None, kind, "The turn failed: 401", None).await;
            assert_eq!(ended().await.as_deref(), want, "{kind}");
            if kind == "turn_error" {
                let out = crate::tools::subchat::with_outcome(&db, "s", serde_json::json!({ "status": "ok" })).await;
                assert_eq!(out["status"], "failed");
                assert!(out["failed"].as_str().unwrap().ends_with("The turn failed: 401"));
            }
            tokio::time::sleep(std::time::Duration::from_millis(3)).await;
        }
    }

    #[tokio::test]
    async fn a_plan_waits_until_it_is_settled_or_talked_past() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for (chat, status, said) in [("waits", "draft", 1), ("past", "draft", 9), ("settled", "approved", 1)] {
            sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES (?1, 't', 0, 0)").bind(chat).execute(&db).await.unwrap();
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, ?1, 'user', '[]', ?2)").bind(chat).bind(said).execute(&db).await.unwrap();
            let plan = crate::plans::save_draft(&db, chat, None, "P", None, None, &[]).await.unwrap();
            sqlx::query("UPDATE plans SET status = ?2, created_at = 5 WHERE id = ?1").bind(&plan.id).bind(status).execute(&db).await.unwrap();
        }
        let chats: Vec<crate::db::models::Chat> = sqlx::query_as(&super::list_sql()).fetch_all(&db).await.unwrap();
        assert_eq!(chats.iter().filter(|c| c.plan_waiting).map(|c| c.id.as_str()).collect::<Vec<_>>(), ["waits"]);
    }

    /// The message that asked for the plan may have a time ahead of this computer's clock: another device wrote it.
    #[tokio::test]
    async fn a_plan_waits_whatever_the_time_of_the_message_that_asked_for_it() {
        use crate::commands::now_ts;
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let ask = |chat: &'static str, id: &'static str, at: i64| sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, ?2, 'user', '[]', ?3)").bind(id).bind(chat).bind(at).execute(&db);
        for (chat, ahead) in [("right", -10), ("ahead", 3_600_000)] {
            sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES (?1, 't', 0, 0)").bind(chat).execute(&db).await.unwrap();
            ask(chat, chat, now_ts() + ahead).await.unwrap();
            crate::plans::save_draft(&db, chat, None, "P", None, None, &[]).await.unwrap();
        }
        let waits = || async {
            let chats: Vec<crate::db::models::Chat> = sqlx::query_as(&super::list_sql()).fetch_all(&db).await.unwrap();
            let mut ids: Vec<String> = chats.into_iter().filter(|c| c.plan_waiting).map(|c| c.id).collect();
            ids.sort();
            ids
        };
        assert_eq!(waits().await, ["ahead", "right"]);
        tokio::time::sleep(std::time::Duration::from_millis(3)).await;
        for (chat, id) in [("right", "r2"), ("ahead", "a2")] {
            // The step that filed it, then the user's reply.
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1 || '-tool', ?2, 'tool', '[]', ?3)").bind(id).bind(chat).bind(crate::commands::message_time(&db, chat, now_ts()).await.unwrap()).execute(&db).await.unwrap();
            ask(chat, id, crate::commands::message_time(&db, chat, now_ts()).await.unwrap()).await.unwrap();
        }
        assert!(waits().await.is_empty(), "talked past");

        // A plan saved with nothing said after it (over the API, or a crash before the step was): the reply alone settles it.
        for chat in ["right", "ahead"] {
            crate::plans::save_draft(&db, chat, None, "P2", None, None, &[]).await.unwrap();
        }
        assert_eq!(waits().await, ["ahead", "right"]);
        tokio::time::sleep(std::time::Duration::from_millis(3)).await;
        for (chat, id) in [("right", "r3"), ("ahead", "a3")] {
            ask(chat, id, crate::commands::message_time(&db, chat, now_ts()).await.unwrap()).await.unwrap();
        }
        assert!(waits().await.is_empty(), "talked past with no step between");
    }

    #[tokio::test]
    async fn moving_a_chat_takes_its_sub_agents_and_leaves_your_branches() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::raw_sql(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO chats (id, title, parent_chat_id, initiated_by_zone_id, created_at, updated_at) VALUES
               ('lead', 't', NULL, NULL, 0, 0), ('worker', 't', 'lead', 'z', 0, 0), ('helper', 't', 'worker', 'z', 0, 0),
               ('branch', 't', 'lead', NULL, 0, 0), ('branch-worker', 't', 'branch', 'z', 0, 0);",
        ).execute(&db).await.unwrap();
        super::move_to_project(&db, "lead", Some("p")).await.unwrap();
        let moved: Vec<String> = sqlx::query_scalar("SELECT id FROM chats WHERE project_id = 'p' AND edited_at > 0 ORDER BY id").fetch_all(&db).await.unwrap();
        assert_eq!(moved, ["helper", "lead", "worker"]);
        assert!(super::move_to_project(&db, "gone", None).await.is_err());
    }

    #[tokio::test]
    async fn a_deleted_chat_takes_what_it_remembered_for_itself() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO chats (id, title, lock_kind, created_at, updated_at) VALUES ('open', 't', NULL, 0, 0), ('shut', 't', 'chat', 0, 0);
             INSERT INTO memories (id, scope, scope_id, content, origin_chat_id, created_at, updated_at) VALUES
               ('own', 'chat', 'open', 'x', 'open', 0, 0), ('shared', 'global', NULL, 'x', 'open', 0, 0), ('secret', 'global', NULL, 'x', 'shut', 0, 0);
             UPDATE memories SET title = 'Topic' WHERE id = 'secret'; UPDATE memories SET parent_id = 'secret' WHERE id = 'shared';",
        ).execute(&db).await.unwrap();
        for id in ["open", "shut"] {
            crate::chat_lock::hand_down(&db, id).await.unwrap();
            sqlx::query("DELETE FROM chats WHERE id = ?1").bind(id).execute(&db).await.unwrap();
            super::after_delete(&db, id).await;
        }
        let left: Vec<String> = sqlx::query_scalar("SELECT id FROM memories").fetch_all(&db).await.unwrap();
        assert_eq!(left, ["shared"]);
        let under: Option<String> = sqlx::query_scalar("SELECT parent_id FROM memories").fetch_one(&db).await.unwrap();
        assert_eq!(under, None, "not left under a topic that is gone");
    }
}
