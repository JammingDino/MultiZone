use crate::commands::now_ts;
use crate::db::models::Zone;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use serde::Deserialize;
use tauri::State;

use crate::db::models::ZONE_COLS;

#[tauri::command(root = "crate")]
pub async fn list_zones(state: State<'_, AppState>, all: Option<bool>) -> AppResult<Vec<Zone>> {
    zones_in(&state.db, all.unwrap_or(false)).await
}

/// The user's zones; with `all`, also those that belong to one chat (`Zone::chat_id`).
pub async fn zones_in(db: &sqlx::SqlitePool, all: bool) -> AppResult<Vec<Zone>> {
    Ok(sqlx::query_as(&format!("SELECT {ZONE_COLS} FROM zones WHERE ?1 OR chat_id IS NULL ORDER BY name")).bind(all).fetch_all(db).await?)
}

/// Keep a zone that belongs to one chat: it joins the user's own, and still answers there.
#[tauri::command(root = "crate")]
pub async fn keep_zone(state: State<'_, AppState>, id: String) -> AppResult<()> {
    keep(&state.db, &id).await
}

pub async fn keep(db: &sqlx::SqlitePool, id: &str) -> AppResult<()> {
    let done = sqlx::query("UPDATE zones SET chat_id = NULL, updated_at = ?1 WHERE id = ?2").bind(now_ts()).bind(id).execute(db).await?;
    if done.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("zone {id}")));
    }
    Ok(())
}

/// Refuse to save something that lives on (an automation, a goal, a schedule) on a zone that goes with its chat.
pub async fn none_of_a_chat(db: &sqlx::SqlitePool, ids: &[&str]) -> AppResult<()> {
    for id in ids {
        let name: Option<String> = sqlx::query_scalar("SELECT name FROM zones WHERE id = ?1 AND chat_id IS NOT NULL").bind(id).fetch_optional(db).await?;
        if let Some(name) = name {
            return Err(AppError::Invalid(format!("\"{name}\" belongs to one side by side chat and is deleted with it. Keep it first (\"Keep {name}\", under This chat in that chat), or pick another zone.")));
        }
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoneInput {
    pub id: Option<String>,
    pub name: String,
    pub provider_id: Option<String>,
    pub model: String,
    pub system_prompt: Option<String>,
    pub temperature: Option<f64>,
    pub max_tokens: Option<i64>,
    pub top_p: Option<f64>,
    /// JSON-encoded array of tool IDs
    pub tools_enabled: Option<String>,
    /// JSON-encoded config object
    pub tool_config: Option<String>,
    pub thinking_enabled: Option<bool>,
    /// A rung of `llm::thinking::LADDER` (`none` … `max`); anything else is
    /// stored as medium. What the model takes is snapped at request time.
    pub thinking_effort: Option<String>,
    pub include_thinking_in_context: Option<bool>,
    pub icon: Option<String>,
    pub accent_color: Option<String>,
    /// Response Leader flag — marks the zone as a sub-agent coordinator.
    pub is_leader: Option<bool>,
    /// Zone to answer with when this one's provider will not serve (0.14.1).
    pub fallback_zone_id: Option<String>,
    /// JSON approval overrides for this zone (0.14.2). Null inherits.
    pub approvals: Option<String>,
    /// The library entry it was installed from (0.23.2). Left out, an
    /// existing zone keeps the one it has.
    #[serde(default)]
    pub library_entry_id: Option<String>,
    /// The one it was read with: refused with "stale: …" when it was changed since. Left out: written over.
    #[serde(default)]
    pub updated_at: Option<i64>,
}

#[tauri::command(root = "crate")]
pub async fn upsert_zone(state: State<'_, AppState>, zone: ZoneInput) -> AppResult<Zone> {
    save_zone(&state.db, zone).await
}

/// From a file or a pack: the `updatedAt` it carries is of another day or computer, and says nothing about the zone here.
pub(crate) async fn upsert_zone_in(db: &sqlx::SqlitePool, zone: ZoneInput) -> AppResult<Zone> {
    save_zone(db, ZoneInput { updated_at: None, ..zone }).await
}

async fn save_zone(db: &sqlx::SqlitePool, zone: ZoneInput) -> AppResult<Zone> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let row = save_zone_on(&mut tx, zone).await?;
    tx.commit().await?;
    Ok(row)
}

pub(super) async fn save_zone_on(tx: &mut sqlx::SqliteConnection, zone: ZoneInput) -> AppResult<Zone> {
    let id = crate::commands::id_or_new(zone.id);
    crate::commands::plain_id(&id, "zone")?;
    let now = now_ts();
    let tools_enabled = zone.tools_enabled.unwrap_or_else(|| "[]".to_string());
    let tool_config = zone.tool_config.unwrap_or_else(|| "{}".to_string());
    let home = crate::secret_places::home();
    let stored: String = sqlx::query_scalar("SELECT tool_config FROM zones WHERE id = ?1").bind(&id).fetch_optional(&mut *tx).await?.unwrap_or_default();
    let tool_config = crate::sandbox::clean_config(&tool_config, &stored, &home).map_err(crate::error::AppError::Invalid)?;
    crate::tools::lead::check(&mut *tx, &tool_config).await.map_err(crate::error::AppError::Invalid)?;
    // Thinking is on unless a zone says otherwise (0.18.1): the profile turns
    // it into nothing for a model with no reasoning mode, so on costs nothing
    // there, and off hid the feature from every model that has one.
    let thinking_enabled = zone.thinking_enabled.unwrap_or(true);
    let thinking_effort = zone
        .thinking_effort
        .as_deref()
        .and_then(|e| crate::llm::thinking::LADDER.iter().copied().find(|l| *l == e.trim()))
        .unwrap_or("medium");
    let include_thinking_in_context = zone.include_thinking_in_context.unwrap_or(false);
    let is_leader = zone.is_leader.unwrap_or(false);

    crate::commands::unchanged_since(tx, "zones", "zone", &id, zone.updated_at).await?;
    sqlx::query(
        "INSERT INTO zones (id, name, provider_id, model, system_prompt, temperature_override,
                            max_tokens, top_p, tools_enabled, tool_config, thinking_enabled,
                            include_thinking_in_context, icon, accent_color, is_leader,
                            fallback_zone_id, approvals, created_at, updated_at, thinking_effort, library_entry_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?18, ?19, ?20)
         ON CONFLICT(id) DO UPDATE SET
           name = excluded.name,
           provider_id = excluded.provider_id,
           model = excluded.model,
           system_prompt = excluded.system_prompt,
           temperature_override = excluded.temperature_override,
           max_tokens = excluded.max_tokens,
           top_p = excluded.top_p,
           tools_enabled = excluded.tools_enabled,
           tool_config = excluded.tool_config,
           thinking_enabled = excluded.thinking_enabled,
           thinking_effort = excluded.thinking_effort,
           include_thinking_in_context = excluded.include_thinking_in_context,
           icon = excluded.icon,
           accent_color = excluded.accent_color,
           is_leader = excluded.is_leader,
           fallback_zone_id = excluded.fallback_zone_id,
           approvals = excluded.approvals,
           library_entry_id = COALESCE(excluded.library_entry_id, zones.library_entry_id),
           updated_at = MAX(excluded.updated_at, zones.updated_at + 1)",
    )
    .bind(&id)
    .bind(&zone.name)
    .bind(&zone.provider_id)
    .bind(&zone.model)
    .bind(&zone.system_prompt)
    .bind(zone.temperature)
    .bind(zone.max_tokens)
    .bind(zone.top_p)
    .bind(&tools_enabled)
    .bind(&tool_config)
    .bind(thinking_enabled)
    .bind(include_thinking_in_context)
    .bind(&zone.icon)
    .bind(&zone.accent_color)
    .bind(is_leader)
    // A zone that falls back to itself would retry the dead provider and call
    // it recovery. Normalised here rather than trusted from the editor, since
    // the API writes zones too.
    .bind(zone.fallback_zone_id.filter(|f| f != &id))
    // An empty object is "this zone overrides nothing", which is what NULL
    // already means — stored as NULL so the two cannot drift apart.
    .bind(zone.approvals.filter(|a| {
        let t = a.trim();
        !t.is_empty() && t != "{}"
    }))
    .bind(now)
    .bind(thinking_effort)
    .bind(zone.library_entry_id.filter(|e| !e.trim().is_empty()))
    .execute(&mut *tx)
    .await?;

    let row = sqlx::query_as::<_, Zone>(&format!(
        "SELECT {ZONE_COLS} FROM zones WHERE id = ?1"
    ))
    .bind(&id)
    .fetch_one(tx)
    .await?;
    Ok(row)
}

#[tauri::command(root = "crate")]
pub async fn delete_zone(state: State<'_, AppState>, id: String) -> AppResult<()> {
    delete_zone_in(&state.db, &id).await
}

/// A goal can't change its zones, so one still going keeps them.
pub async fn delete_zone_in(db: &sqlx::SqlitePool, id: &str) -> AppResult<()> {
    let goal: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT title, lead_chat_id FROM goals WHERE (lead_zone_id = ?1 OR worker_zone_id = ?1) AND status IN ('planning', 'running', 'paused', 'capped') LIMIT 1",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    if let Some((title, lead)) = goal {
        let title = crate::chat_lock::results::goal_title(db, title, lead.as_deref()).await;
        return Err(AppError::Invalid(format!("The goal \"{title}\" runs on this zone. Finish or cancel it first.")));
    }
    // `initiated_by_zone_id` is what makes a chat a sub-agent's: emptied by the delete, its conversation could no longer
    // list, message or collect it. Another zone takes it over: its own, else its parent's, else any.
    sqlx::query(
        "UPDATE chats SET initiated_by_zone_id = COALESCE(
             NULLIF(zone_id, ?1),
             (SELECT NULLIF(p.zone_id, ?1) FROM chats p WHERE p.id = chats.parent_chat_id),
             (SELECT id FROM zones WHERE chat_id IS NULL AND id != ?1 ORDER BY created_at LIMIT 1))
         WHERE initiated_by_zone_id = ?1",
    )
    .bind(id)
    .execute(db)
    .await?;
    let gone = sqlx::query("DELETE FROM zones WHERE id = ?1")
        .bind(id)
        .execute(db)
        .await?;
    if gone.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("zone {id}")));
    }
    crate::commands::pending::zone_gone(db, id).await;
    Ok(())
}

/// What the thinking switch will do for this model on this provider (0.17.9),
/// so the zone editor can show the levels it takes — or say that it has no
/// reasoning mode — instead of offering every model the same checkbox.
///
/// With no provider id the first provider stands in, as it does for quick chat;
/// with none at all the model is judged as hosted, which only affects the
/// unrecognised-model fallback.
#[tauri::command(root = "crate")]
pub async fn thinking_profile(
    state: State<'_, AppState>,
    provider_id: Option<String>,
    model: String,
) -> AppResult<crate::llm::thinking::Profile> {
    let row: Option<(String, Option<String>)> = match provider_id.filter(|p| !p.is_empty()) {
        Some(id) => {
            sqlx::query_as("SELECT base_url, api_key FROM providers WHERE id = ?1")
                .bind(id)
                .fetch_optional(&state.db)
                .await?
        }
        None => {
            sqlx::query_as("SELECT base_url, api_key FROM providers ORDER BY created_at ASC LIMIT 1")
                .fetch_optional(&state.db)
                .await?
        }
    };
    let (base_url, api_key) = row.unwrap_or_default();
    let hint = crate::commands::messages::thinking_hint(&state.db, &base_url, api_key.as_deref(), &model).await;
    Ok(crate::llm::thinking::profile_with(&model, &base_url, &hint))
}

// ── Fallback zones coming back (0.22) ────────────────────────────────────────

/// Every zone standing down behind its fallback, with its probe's progress.
#[tauri::command(root = "crate")]
pub fn list_zone_fallbacks() -> Vec<crate::fallback::Down> {
    crate::fallback::list()
}

/// Ask a down zone's provider now instead of waiting for the next probe.
/// True when it answered — the zone is back and the next turn is its own.
#[tauri::command(root = "crate")]
pub async fn probe_zone(app: tauri::AppHandle, state: State<'_, AppState>, zone_id: String) -> AppResult<bool> {
    Ok(crate::fallback::probe_now(&app, &state.db, &state.http, &zone_id).await)
}

/// Stop standing in for a zone without asking it first: its next turn tries
/// it, and fails over again if it is still down. False when it was not down.
#[tauri::command(root = "crate")]
pub fn return_zone(app: tauri::AppHandle, zone_id: String) -> bool {
    crate::fallback::return_now(&app, &zone_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The editor no longer shows sampling, thinking-in-history or headless
    /// (0.24); the API still sets them, and a zone keeps what it had.
    #[tokio::test]
    async fn a_zone_cannot_allow_the_home_folder_or_the_root() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let home = crate::secret_places::home().to_string_lossy().into_owned();
        let with = |f: &str| -> ZoneInput {
            let cfg = serde_json::json!({ "shell_sandbox_allow": [f] }).to_string();
            serde_json::from_value(serde_json::json!({ "name": "Fenced", "model": "m", "toolConfig": cfg })).unwrap()
        };
        for bad in [home.as_str(), "/", "relative/dir"] {
            assert!(upsert_zone_in(&db, with(bad)).await.is_err(), "{bad} should be refused");
        }
        let out = std::path::Path::new(&home).join("proj").join("out").to_string_lossy().into_owned();
        let z = upsert_zone_in(&db, with(&out)).await.unwrap();
        assert_eq!(crate::sandbox::allowed_folders(&serde_json::from_str(&z.tool_config).unwrap()), [out]);
    }

    #[tokio::test]
    async fn fields_the_editor_hides_still_round_trip() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let input: ZoneInput = serde_json::from_value(serde_json::json!({
            "name": "Hidden", "model": "m", "temperature": 0.3, "maxTokens": 777, "topP": 0.9,
            "includeThinkingInContext": true, "thinkingEffort": "xhigh",
            "toolConfig": "{\"code_exec\":{\"headless\":false}}"
        }))
        .unwrap();
        let z = upsert_zone_in(&db, input).await.unwrap();
        assert_eq!((z.temperature, z.max_tokens, z.top_p), (Some(0.3), Some(777), Some(0.9)));
        assert!(z.include_thinking_in_context);
        assert_eq!(z.thinking_effort, "xhigh", "levels past high are kept for models that take them");
        assert!(z.tool_config.contains("\"headless\":false"));
        let odd: ZoneInput = serde_json::from_value(serde_json::json!({ "id": z.id, "name": "Hidden", "model": "m", "thinkingEffort": "ultra" })).unwrap();
        assert_eq!(upsert_zone_in(&db, odd).await.unwrap().thinking_effort, "medium");
        // A provider that lists `none` (LM Studio, claude --help) offers it in the picker.
        let none: ZoneInput = serde_json::from_value(serde_json::json!({ "id": z.id, "name": "Hidden", "model": "m", "thinkingEffort": "none" })).unwrap();
        assert_eq!(upsert_zone_in(&db, none).await.unwrap().thinking_effort, "none");
    }

    #[tokio::test]
    async fn a_zone_a_live_goal_runs_on_stays_until_the_goal_ends() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'W', 'm', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, worker_zone_id, status, created_at, updated_at)
                     VALUES ('g', 'Ship it', 'd', '/f', 'main', 'goal/g', 'z', 'running', 0, 0)").execute(&db).await.unwrap();
        let e = delete_zone_in(&db, "z").await.unwrap_err().to_string();
        assert!(e.contains("Ship it"), "{e}");
        sqlx::query("UPDATE goals SET status = 'done'").execute(&db).await.unwrap();
        delete_zone_in(&db, "z").await.unwrap();
    }

    /// The library entry a zone came from is kept through a rename and through
    /// a save that doesn't send it, so the link doesn't hang on the name.
    #[tokio::test]
    async fn the_library_link_survives_a_rename() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let input = |v: serde_json::Value| serde_json::from_value::<ZoneInput>(v).unwrap();
        let z = upsert_zone_in(&db, input(serde_json::json!({ "name": "Code Companion", "model": "", "libraryEntryId": "curated-code-companion" }))).await.unwrap();
        assert_eq!(z.library_entry_id.as_deref(), Some("curated-code-companion"));
        let renamed = upsert_zone_in(&db, input(serde_json::json!({ "id": z.id, "name": "My pair", "model": "" }))).await.unwrap();
        assert_eq!((renamed.name.as_str(), renamed.library_entry_id.as_deref()), ("My pair", Some("curated-code-companion")));
        let plain = upsert_zone_in(&db, input(serde_json::json!({ "name": "Mine", "model": "" }))).await.unwrap();
        assert_eq!(plain.library_entry_id, None);
    }

    /// Migration 075 marks the zones that had no entry id as matching by name;
    /// a linked zone keeps its id, and a zone made after has none.
    #[tokio::test]
    async fn zones_from_before_the_link_match_by_name_and_new_ones_do_not() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let input = |v: serde_json::Value| serde_json::from_value::<ZoneInput>(v).unwrap();
        let old = upsert_zone_in(&db, input(serde_json::json!({ "name": "Data Analyst", "model": "" }))).await.unwrap();
        let linked = upsert_zone_in(&db, input(serde_json::json!({ "name": "Coder", "model": "", "libraryEntryId": "curated-coder" }))).await.unwrap();
        sqlx::raw_sql(include_str!("../../migrations/075_zone_library_by_name.sql")).execute(&db).await.unwrap();
        let id = |z: &str| sqlx::query_scalar::<_, Option<String>>("SELECT library_entry_id FROM zones WHERE id = ?1").bind(z.to_string()).fetch_one(&db);
        assert_eq!(id(&old.id).await.unwrap().as_deref(), Some("by-name"));
        assert_eq!(id(&linked.id).await.unwrap().as_deref(), Some("curated-coder"));
        let mine = upsert_zone_in(&db, input(serde_json::json!({ "name": "Data Analyst", "model": "" }))).await.unwrap();
        assert_eq!(mine.library_entry_id, None);
    }

    /// An editor back from no connection names the version its form was read with: it doesn't write over a newer one, nor
    /// bring back a deleted one. Left out, all is as it was.
    #[tokio::test]
    async fn a_zone_read_before_a_change_is_not_saved_over_it() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let input = |v: serde_json::Value| serde_json::from_value::<ZoneInput>(v).unwrap();
        let read = save_zone(&db, input(serde_json::json!({ "name": "A", "model": "m" }))).await.unwrap();
        let second = save_zone(&db, input(serde_json::json!({ "id": read.id, "name": "B", "model": "m", "updatedAt": read.updated_at }))).await.unwrap();
        assert!(second.updated_at > read.updated_at, "never the same version twice");
        let e = save_zone(&db, input(serde_json::json!({ "id": read.id, "name": "C", "model": "m", "updatedAt": read.updated_at }))).await.unwrap_err();
        assert!(matches!(&e, AppError::Conflict(m) if m.starts_with("stale: ")), "{e}");
        assert_eq!(sqlx::query_scalar::<_, String>("SELECT name FROM zones WHERE id = ?1").bind(&read.id).fetch_one(&db).await.unwrap(), "B");
        assert_eq!(save_zone(&db, input(serde_json::json!({ "id": read.id, "name": "D", "model": "m" }))).await.unwrap().name, "D");
        sqlx::query("DELETE FROM zones").execute(&db).await.unwrap();
        assert!(save_zone(&db, input(serde_json::json!({ "id": read.id, "name": "E", "model": "m", "updatedAt": second.updated_at }))).await.is_err());
        // A file's says nothing about the one here.
        assert!(upsert_zone_in(&db, input(serde_json::json!({ "id": read.id, "name": "F", "model": "m", "updatedAt": 5 }))).await.is_ok());
    }
}
