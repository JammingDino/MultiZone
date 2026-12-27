//! Zone snapshots (0.23.3): a chat keeps its zone's role as it was when the
//! chat first ran on it, so editing a zone does not change old chats.
//!
//! The role is the prompt, tools, approvals, sampling and thinking settings.
//! Provider and model stay live: 0.20 made them follow the chat, and fallback
//! and auto-resume depend on that. Snapshots are captured always and applied
//! only with app_settings `zoneSnapshots: "keep"` (default `"live"`).

use crate::commands::now_ts;
use crate::db::models::{Zone, ZONE_COLS};
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use tauri::State;

/// The frozen fields, by their serialised names.
const ROLE: [&str; 12] = [
    "systemPrompt", "toolsEnabled", "toolConfig", "approvals", "temperature", "maxTokens", "topP",
    "thinkingEnabled", "thinkingEffort", "includeThinkingInContext", "isLeader", "fallbackZoneId",
];

fn real(zone: &Zone) -> bool {
    !zone.id.is_empty() && zone.id != crate::commands::messages::SIMPLE_ZONE_ID
}

async fn take(db: &SqlitePool, chat_id: &str, zone: &Zone, replace: bool) -> AppResult<()> {
    let verb = if replace { "INSERT OR REPLACE" } else { "INSERT OR IGNORE" };
    sqlx::query(&format!(
        "{verb} INTO chat_zone_snapshots (chat_id, zone_id, zone_json, zone_updated_at, taken_at) VALUES (?1, ?2, ?3, ?4, ?5)"
    ))
    .bind(chat_id)
    .bind(&zone.id)
    .bind(serde_json::to_string(zone)?)
    .bind(zone.updated_at)
    .bind(now_ts())
    .execute(db)
    .await?;
    Ok(())
}

async fn stored(db: &SqlitePool, chat_id: &str, zone_id: &str) -> Option<(Value, i64, i64)> {
    let row: (String, i64, i64) = sqlx::query_as(
        "SELECT zone_json, zone_updated_at, taken_at FROM chat_zone_snapshots WHERE chat_id = ?1 AND zone_id = ?2",
    )
    .bind(chat_id)
    .bind(zone_id)
    .fetch_optional(db)
    .await
    .ok()??;
    Some((serde_json::from_str(&row.0).ok()?, row.1, row.2))
}

/// Before a turn on `zone` (and before a sub-agent's spec, which still lays
/// over last): take the chat's snapshot of this zone if it has none
/// (`capture`), then, with "keep" on, put its role fields back on `zone`.
/// Best-effort: a failure leaves the live zone.
pub async fn apply(db: &SqlitePool, chat_id: &str, zone: &mut Zone, capture: bool) {
    if !real(zone) {
        return;
    }
    if capture {
        if let Err(e) = take(db, chat_id, zone, false).await {
            tracing::debug!("zone snapshot: capture failed for {chat_id}: {e}");
        }
    }
    if crate::limit_resume::app_setting(db, "zoneSnapshots").await == "keep" {
        kept(db, chat_id, zone).await;
    }
}

/// `zone` as this chat keeps it with "keep" on.
pub async fn kept(db: &SqlitePool, chat_id: &str, zone: &mut Zone) {
    let Some((snap, _, _)) = stored(db, chat_id, &zone.id).await else { return };
    if let Some(z) = overlay(zone, &snap) {
        *zone = z;
    }
}

fn overlay(zone: &Zone, snap: &Value) -> Option<Zone> {
    let mut cur = serde_json::to_value(zone).ok()?;
    for k in ROLE {
        cur[k] = snap[k].clone();
    }
    // A secret the user has since unticked is gone from old chats too.
    if let Some(tc) = snap["toolConfig"].as_str() {
        cur["toolConfig"] = json!(crate::secrets::keep_list(tc, &zone.tool_config));
    }
    serde_json::from_value(cur).ok()
}

fn changed(snap: &Value, current: &Value) -> Vec<&'static str> {
    ROLE.into_iter().filter(|k| norm(&snap[k]) != norm(&current[k])).collect()
}

/// Tools, tool settings and approvals are JSON kept in strings: compare what
/// they say, so a re-save that only reorders keys or spacing is no change.
fn norm(v: &Value) -> Value {
    match v.as_str().map(serde_json::from_str::<Value>) {
        Some(Ok(p @ (Value::Object(_) | Value::Array(_)))) => p,
        _ => v.clone(),
    }
}

async fn live_zone(db: &SqlitePool, zone_id: &str) -> AppResult<Option<Zone>> {
    Ok(sqlx::query_as(&format!("SELECT {ZONE_COLS} FROM zones WHERE id = ?1")).bind(zone_id).fetch_optional(db).await?)
}

/// None: the chat has no zone, or its zone was deleted.
async fn zone_of(db: &SqlitePool, chat_id: &str, zone_id: Option<String>) -> AppResult<Option<String>> {
    match zone_id {
        Some(z) => Ok(Some(z)),
        None => sqlx::query_scalar("SELECT zone_id FROM chats WHERE id = ?1")
            .bind(chat_id)
            .fetch_optional(db)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("chat {chat_id}"))),
    }
}

/// `{zoneId, takenAt, stale, changed: [field], promptDiff, snapshot, current}` for the
/// chat's zone (or `zone_id`), or null when none was taken. `stale`: the zone
/// was edited since and a role field differs.
pub async fn get(db: &SqlitePool, chat_id: &str, zone_id: Option<String>) -> AppResult<Value> {
    let Some(zone_id) = zone_of(db, chat_id, zone_id).await? else { return Ok(Value::Null) };
    let Some((snap, zone_updated_at, taken_at)) = stored(db, chat_id, &zone_id).await else { return Ok(Value::Null) };
    let current = live_zone(db, &zone_id).await?.map(|z| serde_json::to_value(z)).transpose()?;
    let changed = current.as_ref().map(|c| changed(&snap, c)).unwrap_or_default();
    let edited = current.as_ref().is_some_and(|c| c["updatedAt"].as_i64().unwrap_or(0) > zone_updated_at);
    // The prompt as a diff the edit-review renderer draws.
    let prompt_diff = (changed.contains(&"systemPrompt")).then(|| {
        let text = |v: &Value| v["systemPrompt"].as_str().unwrap_or("").to_string();
        let new = current.as_ref().map(text).unwrap_or_default();
        crate::diffs::file_diff("System prompt", "System prompt", Some(&text(&snap)), &new)
    });
    Ok(json!({
        "zoneId": zone_id,
        "takenAt": taken_at,
        "stale": edited && !changed.is_empty(),
        "changed": changed,
        "promptDiff": prompt_diff,
        "snapshot": snap,
        "current": current,
    }))
}

/// A branch carries on the same conversation, so it keeps the source's
/// snapshots; without them its first turn would snapshot the edited zone.
pub async fn copy(db: impl sqlx::SqliteExecutor<'_>, from_chat: &str, to_chat: &str) -> AppResult<()> {
    sqlx::query(
        "INSERT OR IGNORE INTO chat_zone_snapshots (chat_id, zone_id, zone_json, zone_updated_at, taken_at)
         SELECT ?2, zone_id, zone_json, zone_updated_at, taken_at FROM chat_zone_snapshots WHERE chat_id = ?1",
    )
    .bind(from_chat)
    .bind(to_chat)
    .execute(db)
    .await?;
    Ok(())
}

/// Re-take the chat's snapshot from the live zone: "Use the zone's current setup".
pub async fn refresh(db: &SqlitePool, chat_id: &str, zone_id: Option<String>) -> AppResult<Value> {
    let zone_id = zone_of(db, chat_id, zone_id).await?.ok_or_else(|| AppError::NotFound("the chat has no zone".into()))?;
    let zone = live_zone(db, &zone_id).await?.ok_or_else(|| AppError::NotFound(format!("zone {zone_id}")))?;
    take(db, chat_id, &zone, true).await?;
    get(db, chat_id, Some(zone_id)).await
}

#[tauri::command(root = "crate")]
pub async fn get_zone_snapshot(state: State<'_, AppState>, chat_id: String, zone_id: Option<String>) -> AppResult<Value> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    get(&state.db, &chat_id, zone_id).await
}

#[tauri::command(root = "crate")]
pub async fn refresh_zone_snapshot(state: State<'_, AppState>, chat_id: String, zone_id: Option<String>) -> AppResult<Value> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    refresh(&state.db, &chat_id, zone_id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn db() -> SqlitePool {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        sqlx::query("INSERT INTO providers (id, name, base_url, created_at) VALUES ('p', 'P', 'http://x', 0)").execute(&db).await.unwrap();
        sqlx::query(
            "INSERT INTO zones (id, name, provider_id, model, system_prompt, tools_enabled, tool_config, created_at, updated_at)
             VALUES ('z', 'Coder', 'p', 'm1', 'old prompt', '[\"read_file\"]', '{}', 0, 1)",
        )
        .execute(&db)
        .await
        .unwrap();
        for c in ["c1", "c2"] {
            sqlx::query("INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES (?1, 't', 'z', 0, 0)")
                .bind(c)
                .execute(&db)
                .await
                .unwrap();
        }
        db
    }

    async fn keep(db: &SqlitePool, on: bool) {
        let v = if on { "keep" } else { "live" };
        sqlx::query("INSERT OR REPLACE INTO settings (key, value) VALUES ('app_settings', ?1)")
            .bind(json!({"zoneSnapshots": v}).to_string())
            .execute(db)
            .await
            .unwrap();
    }

    async fn edit(db: &SqlitePool) {
        sqlx::query("UPDATE zones SET system_prompt = 'new prompt', tools_enabled = '[]', model = 'm2', updated_at = 2 WHERE id = 'z'")
            .execute(db)
            .await
            .unwrap();
    }

    async fn turn(db: &SqlitePool, chat: &str) -> Zone {
        let mut z = live_zone(db, "z").await.unwrap().unwrap();
        apply(db, chat, &mut z, true).await;
        z
    }

    #[tokio::test]
    async fn live_sends_the_edit_and_still_captures() {
        let db = db().await;
        turn(&db, "c1").await;
        edit(&db).await;
        assert_eq!(turn(&db, "c1").await.system_prompt.as_deref(), Some("new prompt"));
        let s = get(&db, "c1", None).await.unwrap();
        assert_eq!(s["snapshot"]["systemPrompt"], "old prompt");
        assert_eq!(s["stale"], true);
    }

    #[tokio::test]
    async fn keep_freezes_the_role_but_not_the_model() {
        let db = db().await;
        keep(&db, true).await;
        turn(&db, "c1").await;
        edit(&db).await;
        let z = turn(&db, "c1").await;
        assert_eq!(z.system_prompt.as_deref(), Some("old prompt"));
        assert_eq!(z.tools_enabled, "[\"read_file\"]");
        assert_eq!(z.model, "m2");
        // A chat that starts after the edit gets the new prompt.
        assert_eq!(turn(&db, "c2").await.system_prompt.as_deref(), Some("new prompt"));
        // Without capture (a meter, the dry run) an existing snapshot still applies.
        let mut z = live_zone(&db, "z").await.unwrap().unwrap();
        apply(&db, "c1", &mut z, false).await;
        assert_eq!(z.system_prompt.as_deref(), Some("old prompt"));
    }

    #[tokio::test]
    async fn the_diff_lists_the_changed_fields_and_refresh_takes_the_edit() {
        let db = db().await;
        keep(&db, true).await;
        turn(&db, "c1").await;
        assert_eq!(get(&db, "c1", None).await.unwrap()["stale"], false);
        edit(&db).await;
        let s = get(&db, "c1", None).await.unwrap();
        assert_eq!(s["changed"], json!(["systemPrompt", "toolsEnabled"]));
        assert_eq!(s["promptDiff"]["added"], 1);
        assert_eq!(s["promptDiff"]["removed"], 1);
        let s = refresh(&db, "c1", None).await.unwrap();
        assert_eq!(s["stale"], false);
        assert_eq!(turn(&db, "c1").await.system_prompt.as_deref(), Some("new prompt"));
    }

    #[tokio::test]
    async fn a_chat_whose_zone_was_deleted_has_none() {
        let db = db().await;
        sqlx::query("DELETE FROM zones").execute(&db).await.unwrap();
        assert_eq!(get(&db, "c1", None).await.unwrap(), Value::Null);
        assert!(refresh(&db, "c1", None).await.is_err(), "nothing to take");
        assert!(get(&db, "no such chat", None).await.is_err());
    }

    #[tokio::test]
    async fn a_resave_that_only_reorders_json_is_not_a_change() {
        let db = db().await;
        sqlx::query("UPDATE zones SET tool_config = '{\"a\":1,\"b\":{\"c\":2}}', approvals = '{\"edit\":\"ask\",\"shell\":\"never\"}' WHERE id = 'z'")
            .execute(&db).await.unwrap();
        turn(&db, "c1").await;
        sqlx::query("UPDATE zones SET tool_config = '{ \"b\": {\"c\": 2}, \"a\": 1 }', approvals = '{\"shell\":\"never\",\"edit\":\"ask\"}', tools_enabled = '[ \"read_file\" ]', updated_at = 2 WHERE id = 'z'")
            .execute(&db).await.unwrap();
        let s = get(&db, "c1", None).await.unwrap();
        assert_eq!(s["changed"], json!([]));
        assert_eq!(s["stale"], false);
        // A real change to one of them still counts.
        sqlx::query("UPDATE zones SET approvals = '{\"shell\":\"ask\",\"edit\":\"ask\"}', updated_at = 3 WHERE id = 'z'")
            .execute(&db).await.unwrap();
        assert_eq!(get(&db, "c1", None).await.unwrap()["changed"], json!(["approvals"]));
    }

    #[tokio::test]
    async fn an_old_chat_does_not_keep_a_secret_the_user_unticked() {
        let db = db().await;
        keep(&db, true).await;
        sqlx::query("UPDATE zones SET tool_config = '{\"a\":1,\"secrets\":[\"T\"]}' WHERE id = 'z'").execute(&db).await.unwrap();
        assert!(turn(&db, "c1").await.tool_config.contains("secrets"));
        sqlx::query("UPDATE zones SET tool_config = '{\"a\":2}', updated_at = 2 WHERE id = 'z'").execute(&db).await.unwrap();
        assert_eq!(turn(&db, "c1").await.tool_config, r#"{"a":1}"#);
    }

    #[tokio::test]
    async fn perspective_and_consult_zones_keep_their_snapshot() {
        let db = db().await;
        keep(&db, true).await;
        let p = |db: SqlitePool| async move {
            crate::commands::messages::participant_zone(&db, "c1", "z").await.unwrap().0
        };
        assert_eq!(p(db.clone()).await.system_prompt.as_deref(), Some("old prompt"));
        edit(&db).await;
        let z = p(db.clone()).await;
        assert_eq!(z.system_prompt.as_deref(), Some("old prompt"));
        assert_eq!(z.model, "m2");
        // Live: the edit reaches it.
        keep(&db, false).await;
        assert_eq!(p(db.clone()).await.system_prompt.as_deref(), Some("new prompt"));
    }

    #[tokio::test]
    async fn a_frozen_tool_list_naming_a_removed_mcp_tool_still_runs() {
        let db = db().await;
        keep(&db, true).await;
        sqlx::query("UPDATE zones SET tools_enabled = '[\"file_system\",\"mcp__deadbeef__gone\"]' WHERE id = 'z'")
            .execute(&db).await.unwrap();
        turn(&db, "c1").await;
        // The zone drops the MCP tool (its server was removed); the chat keeps the old list.
        sqlx::query("UPDATE zones SET tools_enabled = '[\"file_system\"]', updated_at = 2 WHERE id = 'z'")
            .execute(&db).await.unwrap();
        assert!(turn(&db, "c1").await.tools_enabled.contains("mcp__deadbeef__gone"));
        // The dry run builds the turn's real toolset: the unknown tool is dropped, nothing fails.
        let fr = crate::commands::messages::context::first_request(&db, Some("c1"), None, None).await.unwrap();
        let body = serde_json::to_string(&fr).unwrap();
        assert!(!body.contains("deadbeef"), "the removed tool is not offered");
        assert!(body.contains("\"tools\""), "the rest of the toolset is");
    }

    #[tokio::test]
    async fn a_branch_keeps_the_zone_its_source_had() {
        let db = db().await;
        keep(&db, true).await;
        turn(&db, "c1").await;
        edit(&db).await;
        // c2 stands in for the branch: a new chat row, given c1's snapshots.
        copy(&db, "c1", "c2").await.unwrap();
        assert_eq!(turn(&db, "c2").await.system_prompt.as_deref(), Some("old prompt"));
    }

    #[tokio::test]
    async fn the_quick_chat_zone_is_never_frozen() {
        let db = db().await;
        let mut z = live_zone(&db, "z").await.unwrap().unwrap();
        z.id = crate::commands::messages::SIMPLE_ZONE_ID.into();
        apply(&db, "c1", &mut z, true).await;
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chat_zone_snapshots").fetch_one(&db).await.unwrap();
        assert_eq!(n, 0);
    }
}
