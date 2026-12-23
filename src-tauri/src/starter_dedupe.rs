//! A one-time cleanup of starter zones that first-run setup made twice (5 Dec).
//!
//! In browser mode the hidden main window runs the app too, and up to 0.23.1
//! both it and the tab seeded the starter zones when the provider was saved, so
//! an install could have two of each (96bd5f2 stops it for new installs). Two
//! zones are taken for one only when they share name, provider and preset, both
//! still match that preset and each other, and neither was saved since it was
//! made. The one something points at is kept (the older if both are); every
//! reference to the other moves to it, and the other is deleted.

use std::collections::HashMap;
use std::path::Path;

use serde_json::Value;
use sqlx::SqlitePool;

use crate::commands::library::LibraryEntry;
use crate::error::AppResult;

const DONE_KEY: &str = "starter_zones_deduped";

/// Every column that holds a zone id. `OR IGNORE` leaves a row whose key would
/// collide (the chat already has the kept zone); the delete's cascade takes it.
const REFERENCES: [(&str, &str); 20] = [
    ("zones", "fallback_zone_id"),
    ("chats", "zone_id"),
    ("chats", "initiated_by_zone_id"),
    ("messages", "zone_id"),
    ("messages", "active_zone_id"),
    ("projects", "default_zone_id"),
    ("chat_zones", "zone_id"),
    ("skills", "authored_by_zone_id"),
    ("zone_skills", "zone_id"),
    ("chat_subagents", "zone_id"),
    ("tool_usage", "zone_id"),
    ("checkpoints", "zone_id"),
    ("staged_edits", "zone_id"),
    ("plans", "zone_id"),
    ("session_events", "zone_id"),
    ("saved_runs", "zone_id"),
    ("scheduled_runs", "zone_id"),
    ("limit_resumes", "zone_id"),
    ("usage_daily", "zone_id"),
    ("chat_zone_snapshots", "zone_id"),
];

/// Where a chat, schedule, saved run or team points at a zone: what decides which one stays.
const POINTED_AT: &str = "SELECT (SELECT COUNT(*) FROM chats WHERE zone_id = ?1)
    + (SELECT COUNT(*) FROM chat_zones WHERE zone_id = ?1)
    + (SELECT COUNT(*) FROM scheduled_runs WHERE zone_id = ?1)
    + (SELECT COUNT(*) FROM saved_runs WHERE zone_id = ?1)
    + (SELECT COUNT(*) FROM projects WHERE default_zone_id = ?1)
    + (SELECT COUNT(*) FROM zones WHERE fallback_zone_id = ?1)";

#[derive(sqlx::FromRow, Clone, Debug)]
struct Row {
    id: String,
    name: String,
    provider_id: Option<String>,
    model: Option<String>,
    system_prompt: Option<String>,
    temperature_override: Option<f64>,
    max_tokens: Option<i64>,
    top_p: Option<f64>,
    tools_enabled: String,
    tool_config: String,
    thinking_enabled: bool,
    thinking_effort: Option<String>,
    include_thinking_in_context: bool,
    icon: Option<String>,
    accent_color: Option<String>,
    is_leader: bool,
    fallback_zone_id: Option<String>,
    approvals: Option<String>,
    library_entry_id: Option<String>,
    created_at: i64,
    updated_at: i64,
}

fn json(s: &str) -> Value {
    serde_json::from_str(s).unwrap_or(Value::Null)
}

/// Still exactly what seeding made from `preset`: never saved since, and its prompt, tools and look unchanged.
fn as_seeded(z: &Row, preset: &LibraryEntry) -> bool {
    z.updated_at == z.created_at
        && z.library_entry_id.as_deref().is_none_or(|e| e == "by-name" || e == preset.id)
        && z.system_prompt == preset.system_prompt
        && json(&z.tools_enabled) == json(&preset.tools_enabled)
        && json(&z.tool_config) == json(&preset.tool_config)
        && z.temperature_override == preset.temperature
        && z.icon == preset.icon
        && z.accent_color == preset.accent_color
        && z.is_leader == preset.is_leader
}

/// Everything a person could set, other than the id and the times.
fn config(z: &Row) -> impl PartialEq + '_ {
    (
        (&z.name, &z.provider_id, &z.model, &z.system_prompt, z.temperature_override, z.max_tokens, z.top_p),
        (&z.tools_enabled, &z.tool_config, z.thinking_enabled, &z.thinking_effort, z.include_thinking_in_context),
        (&z.icon, &z.accent_color, z.is_leader, &z.fallback_zone_id, &z.approvals),
    )
}

/// The curated presets on disk, by name. Empty when the library isn't written yet.
fn presets(library: &Path) -> HashMap<String, LibraryEntry> {
    let Ok(dir) = std::fs::read_dir(library) else { return HashMap::new() };
    dir.flatten()
        .filter(|f| f.file_name().to_string_lossy().starts_with("curated-"))
        .filter_map(|f| serde_json::from_str::<LibraryEntry>(&std::fs::read_to_string(f.path()).ok()?).ok())
        .filter(|e| e.curated)
        .map(|e| (e.name.clone(), e))
        .collect()
}

/// Run once per install; returns what it did, one line per zone removed.
pub async fn run(db: &SqlitePool, library: &Path) -> AppResult<Vec<String>> {
    let done: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?1").bind(DONE_KEY).fetch_optional(db).await?;
    if done.is_some() {
        return Ok(vec![]);
    }
    let presets = presets(library);
    if presets.is_empty() {
        return Ok(vec![]); // the page writes the library; try again next start
    }
    let log = dedupe(db, &presets).await?;
    sqlx::query("INSERT INTO settings (key, value) VALUES (?1, '1') ON CONFLICT(key) DO NOTHING").bind(DONE_KEY).execute(db).await?;
    Ok(log)
}

async fn dedupe(db: &SqlitePool, presets: &HashMap<String, LibraryEntry>) -> AppResult<Vec<String>> {
    let rows: Vec<Row> = sqlx::query_as("SELECT * FROM zones WHERE chat_id IS NULL ORDER BY created_at, id").fetch_all(db).await?;
    let mut groups: HashMap<(String, Option<String>), Vec<Row>> = HashMap::new();
    for z in rows {
        if presets.get(&z.name).is_some_and(|p| as_seeded(&z, p)) {
            groups.entry((z.name.clone(), z.provider_id.clone())).or_default().push(z);
        }
    }
    let mut log = Vec::new();
    for (_, group) in groups {
        // Only copies of the oldest one: a zone that differs in anything a person sets stays.
        let Some(first) = group.first() else { continue };
        let same: Vec<&Row> = group.iter().filter(|z| config(z) == config(first)).collect();
        if same.len() < 2 {
            continue;
        }
        let mut pointed = Vec::new();
        for z in &same {
            let n: i64 = sqlx::query_scalar(POINTED_AT).bind(&z.id).fetch_one(db).await?;
            pointed.push(n > 0);
        }
        // Rows are oldest first: the first one pointed at, else the oldest.
        let keep = same.iter().zip(&pointed).find(|(_, p)| **p).map(|(z, _)| *z).unwrap_or(same[0]);
        let mut tx = db.begin_with(crate::db::WRITE).await?;
        for z in same.iter().filter(|z| z.id != keep.id) {
            for (table, col) in REFERENCES {
                sqlx::query(&format!("UPDATE OR IGNORE {table} SET {col} = ?1 WHERE {col} = ?2"))
                    .bind(&keep.id)
                    .bind(&z.id)
                    .execute(&mut *tx)
                    .await?;
            }
            for key in ["default_zone_id"] {
                sqlx::query("UPDATE settings SET value = ?1 WHERE key = ?2 AND value = ?3")
                    .bind(&keep.id)
                    .bind(key)
                    .bind(&z.id)
                    .execute(&mut *tx)
                    .await?;
            }
            sqlx::query(
                "UPDATE settings SET value = json_set(value, '$.baseZoneId', ?1)
                 WHERE key = 'app_settings' AND json_extract(value, '$.baseZoneId') = ?2",
            )
            .bind(&keep.id)
            .bind(&z.id)
            .execute(&mut *tx)
            .await?;
            sqlx::query("DELETE FROM zones WHERE id = ?1").bind(&z.id).execute(&mut *tx).await?;
            log.push(format!("removed starter zone \"{}\" {} (a copy of {}; its references moved there)", z.name, z.id, keep.id));
        }
        tx.commit().await?;
    }
    Ok(log)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn db() -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO providers (id, name, base_url, created_at) VALUES ('p', 'P', 'http://x/v1', 0)").execute(&db).await.unwrap();
        db
    }

    fn preset() -> LibraryEntry {
        serde_json::from_value(serde_json::json!({
            "id": "curated-critic", "name": "Critic", "curated": true, "icon": "Scale", "accentColor": "#f00",
            "systemPrompt": "Argue.", "temperature": 0.5, "toolsEnabled": "[\"ask_user\"]", "toolConfig": "{}",
        }))
        .unwrap()
    }

    async fn zone(db: &SqlitePool, id: &str, created: i64, updated: i64, prompt: &str) {
        sqlx::query(
            "INSERT INTO zones (id, name, provider_id, model, system_prompt, temperature_override, tools_enabled, tool_config,
               thinking_enabled, icon, accent_color, is_leader, library_entry_id, created_at, updated_at)
             VALUES (?1, 'Critic', 'p', 'm', ?2, 0.5, '[\"ask_user\"]', '{}', 1, 'Scale', '#f00', 0, 'by-name', ?3, ?4)",
        )
        .bind(id)
        .bind(prompt)
        .bind(created)
        .bind(updated)
        .execute(db)
        .await
        .unwrap();
    }

    async fn ids(db: &SqlitePool) -> Vec<String> {
        sqlx::query_scalar("SELECT id FROM zones ORDER BY created_at").fetch_all(db).await.unwrap()
    }

    #[tokio::test]
    async fn the_pointed_at_copy_stays_and_takes_the_others_references() {
        let db = db().await;
        let presets = HashMap::from([("Critic".to_string(), preset())]);
        zone(&db, "a", 1, 1, "Argue.").await;
        zone(&db, "b", 2, 2, "Argue.").await;
        zone(&db, "c", 3, 3, "Argue.").await;
        sqlx::query("INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES ('ch', 't', 'b', 0, 0)").execute(&db).await.unwrap();
        let log = dedupe(&db, &presets).await.unwrap();
        assert_eq!(ids(&db).await, ["b"], "{log:?}");
        assert_eq!(log.len(), 2);
    }

    #[tokio::test]
    async fn both_pointed_at_keeps_the_older_and_moves_the_chats() {
        let db = db().await;
        let presets = HashMap::from([("Critic".to_string(), preset())]);
        zone(&db, "a", 1, 1, "Argue.").await;
        zone(&db, "b", 2, 2, "Argue.").await;
        for (c, z) in [("c1", "a"), ("c2", "b")] {
            sqlx::query("INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES (?1, 't', ?2, 0, 0)").bind(c).bind(z).execute(&db).await.unwrap();
        }
        dedupe(&db, &presets).await.unwrap();
        assert_eq!(ids(&db).await, ["a"]);
        let z: String = sqlx::query_scalar("SELECT zone_id FROM chats WHERE id = 'c2'").fetch_one(&db).await.unwrap();
        assert_eq!(z, "a");
    }

    #[tokio::test]
    async fn an_edited_or_changed_zone_is_never_touched() {
        let db = db().await;
        let presets = HashMap::from([("Critic".to_string(), preset())]);
        zone(&db, "a", 1, 1, "Argue.").await;
        zone(&db, "b", 2, 9, "Argue.").await; // saved since it was made
        zone(&db, "c", 3, 3, "Argue harder.").await; // not the preset's prompt
        assert!(dedupe(&db, &presets).await.unwrap().is_empty());
        assert_eq!(ids(&db).await, ["a", "b", "c"]);
    }

    #[tokio::test]
    async fn it_runs_once_and_waits_for_the_library() {
        let db = db().await;
        let dir = std::env::temp_dir().join(format!("mz-dedupe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(run(&db, &dir).await.unwrap().is_empty());
        let done: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?1").bind(DONE_KEY).fetch_optional(&db).await.unwrap();
        assert!(done.is_none(), "no library yet: not marked done");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("curated-critic.json"), serde_json::to_string(&preset()).unwrap()).unwrap();
        zone(&db, "a", 1, 1, "Argue.").await;
        zone(&db, "b", 2, 2, "Argue.").await;
        assert_eq!(run(&db, &dir).await.unwrap().len(), 1);
        zone(&db, "c", 3, 3, "Argue.").await;
        assert!(run(&db, &dir).await.unwrap().is_empty(), "done once");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
