//! The session event log (0.12.2).
//!
//! What an agent did is currently only inspectable *while* it scrolls past. The
//! transcript keeps the tool calls, but not their order relative to anything
//! else, and the moments that matter most when something has gone wrong —
//! an approval denied, a zone switched mid-turn, plan mode entered, a turn that
//! ended in a provider error — leave no trace at all once the toast is gone.
//!
//! This is the record: one ordered row per thing that happened, written as it
//! happens, cheap enough that nothing has to decide whether an event is
//! important enough to keep.
//!
//! Two rules hold the design together:
//!
//! - **Recording never fails a turn.** Every writer here is best-effort and
//!   logs rather than propagates. A log that can break the thing it observes is
//!   worse than no log.
//! - **The label is written for a person, at write time.** Replaying a session
//!   months later must not depend on the zone, the file or the plan still
//!   existing — so the human-readable line is stored, not derived.

use crate::commands::{new_id, now_ts};
use crate::error::AppResult;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::SqlitePool;

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct SessionEvent {
    pub id: String,
    pub chat_id: String,
    pub turn_id: Option<String>,
    pub zone_id: Option<String>,
    pub kind: String,
    pub label: String,
    /// JSON blob, or `None`.
    pub detail: Option<String>,
    pub created_at: i64,
}

pub const EVENT_COLS: &str = "id, chat_id, turn_id, zone_id, kind, label, detail, created_at";

/// Append one event. Best-effort: a failure is logged and swallowed.
pub async fn record(
    db: impl sqlx::SqliteExecutor<'_>,
    chat_id: &str,
    turn_id: Option<&str>,
    zone_id: Option<&str>,
    kind: &str,
    label: impl Into<String>,
    detail: Option<Value>,
) {
    let mut label = label.into();
    let mut detail = detail.map(|d| d.to_string());
    // A guest's own key a provider's error quoted never reaches the database (live sharing phase 3).
    crate::remote::share::scrub_key(chat_id, &mut label);
    if let Some(d) = detail.as_mut() {
        crate::remote::share::scrub_key(chat_id, d);
    }
    if let Err(e) = sqlx::query(
        "INSERT INTO session_events (id, chat_id, turn_id, zone_id, kind, label, detail, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )
    .bind(new_id())
    .bind(chat_id)
    .bind(turn_id)
    .bind(zone_id)
    .bind(kind)
    .bind(&label)
    .bind(detail)
    .bind(now_ts())
    .execute(db)
    .await
    {
        tracing::warn!("session event ({kind}) not recorded: {e}");
    }
}

/// For the detail of a `cancelled`: where Stop stands among the chat's messages when their times run ahead of this device's
/// clock (`message_time`). None, as nearly always: the event's own time says it.
pub async fn stopped_at(db: &SqlitePool, chat_id: &str) -> Option<Value> {
    let now = now_ts();
    let next = crate::commands::message_time(db, chat_id, now).await.ok()?;
    (next > now).then(|| serde_json::json!({ "at": next - 1 }))
}

/// A chat's log, oldest first. `limit` caps it from the *end* — a replay of a
/// long session wants the whole thing, but a preview wants the tail. `kind` keeps only that kind.
pub async fn list(db: &SqlitePool, chat_id: &str, limit: Option<i64>, kind: Option<&str>) -> AppResult<Vec<SessionEvent>> {
    let rows = match limit {
        Some(n) => {
            let mut rows = sqlx::query_as::<_, SessionEvent>(&format!(
                "SELECT {EVENT_COLS} FROM session_events WHERE chat_id = ?1 AND (?3 IS NULL OR kind = ?3)
                 ORDER BY created_at DESC, rowid DESC LIMIT ?2"
            ))
            .bind(chat_id)
            .bind(n)
            .bind(kind)
            .fetch_all(db)
            .await?;
            rows.reverse();
            rows
        }
        None => {
            sqlx::query_as::<_, SessionEvent>(&format!(
                "SELECT {EVENT_COLS} FROM session_events WHERE chat_id = ?1 AND (?2 IS NULL OR kind = ?2)
                 ORDER BY created_at ASC, rowid ASC"
            ))
            .bind(chat_id)
            .bind(kind)
            .fetch_all(db)
            .await?
        }
    };
    Ok(rows)
}

/// Why the chat's own turn failed at or after `since`, if it did. A failed turn
/// is reported as a stream event, not returned, so a caller that waited for the
/// turn reads it back from here (perspective zones' failures are left out).
pub async fn turn_error_since(db: &SqlitePool, chat_id: &str, since: i64) -> AppResult<Option<String>> {
    let detail: Option<Option<String>> = sqlx::query_scalar(
        "SELECT detail FROM session_events
         WHERE chat_id = ?1 AND kind = 'turn_error' AND zone_id IS NULL AND created_at >= ?2
         ORDER BY created_at DESC, rowid DESC LIMIT 1",
    )
    .bind(chat_id)
    .bind(since)
    .fetch_optional(db)
    .await?;
    Ok(detail.map(|d| {
        d.and_then(|d| serde_json::from_str::<Value>(&d).ok())
            .and_then(|v| v["error"].as_str().map(str::to_string))
            .unwrap_or_else(|| "the turn failed".into())
    }))
}

/// Did the user stop the chat's own turn at or after `since`?
pub async fn cancelled_since(db: &SqlitePool, chat_id: &str, since: i64) -> AppResult<bool> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM session_events WHERE chat_id = ?1 AND kind = 'cancelled' AND zone_id IS NULL AND created_at >= ?2")
        .bind(chat_id)
        .bind(since)
        .fetch_one(db)
        .await?;
    Ok(n > 0)
}

/// The tools whose calls count as a change to the user's machine, so the log can
/// say "this turn wrote three files" without the reader having to know which
/// tool names mean writing. Deliberately its own list rather than "not
/// read-only": plan mode's allowlist answers a different question (may this run
/// at all), and conflating the two would make one of them wrong the next time a
/// tool is added.
pub fn is_file_mutation(name: &str) -> bool {
    matches!(
        name,
        "write" | "edit" | "delete_file" | "move_file" | "copy_file" | "create_folder"
    )
}

/// A short, safe summary of a tool call's arguments for the log's detail blob.
/// Long arguments — a whole file's contents — are truncated, because the log is
/// a record of what happened and not a second copy of everything that happened.
pub fn summarize_args(args: &str) -> Value {
    const MAX: usize = 400;
    match serde_json::from_str::<Value>(args) {
        Ok(Value::Object(map)) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                let short = match &v {
                    Value::String(s) if s.chars().count() > MAX => {
                        let head: String = s.chars().take(MAX).collect();
                        Value::String(format!("{head}… ({} characters)", s.chars().count()))
                    }
                    other => other.clone(),
                };
                out.insert(k, short);
            }
            Value::Object(out)
        }
        Ok(other) => other,
        Err(_) => Value::String(args.chars().take(MAX).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn a_waiting_caller_reads_back_why_the_turn_failed() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 1, 1)").execute(&db).await.unwrap();
        let since = now_ts();
        assert_eq!(turn_error_since(&db, "c", since).await.unwrap(), None);
        record(&db, "c", Some("t1"), Some("persp"), "turn_error", "x", Some(json!({ "error": "perspective failed" }))).await;
        assert_eq!(turn_error_since(&db, "c", since).await.unwrap(), None, "a perspective's failure isn't the turn's");
        record(&db, "c", Some("t1"), None, "turn_error", "x", Some(json!({ "error": "provider error: 401" }))).await;
        assert_eq!(turn_error_since(&db, "c", since).await.unwrap().as_deref(), Some("provider error: 401"));
        assert_eq!(turn_error_since(&db, "c", now_ts() + 1000).await.unwrap(), None, "an older failure isn't this turn's");
    }

    #[tokio::test]
    async fn the_log_can_be_read_for_one_kind() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 1, 1)").execute(&db).await.unwrap();
        for k in ["cancelled", "turn_end", "cancelled", "turn_end"] {
            record(&db, "c", Some("t"), None, k, k, None).await;
        }
        let kinds = |l: Vec<SessionEvent>| l.into_iter().map(|e| e.kind).collect::<Vec<_>>();
        assert_eq!(kinds(list(&db, "c", None, Some("cancelled")).await.unwrap()), ["cancelled", "cancelled"]);
        assert_eq!(kinds(list(&db, "c", Some(1), Some("cancelled")).await.unwrap()), ["cancelled"], "the limit counts the kind asked for");
        assert_eq!(list(&db, "c", None, None).await.unwrap().len(), 4);
    }

    #[test]
    fn long_arguments_are_truncated_not_copied() {
        let big = "x".repeat(5_000);
        let args = json!({ "path": "notes.md", "content": big }).to_string();
        let summary = summarize_args(&args);
        let content = summary["content"].as_str().unwrap();
        assert!(content.len() < 600, "content was copied whole into the log");
        assert!(content.contains("5000 characters"));
        // Short fields survive untouched — the point is to stay readable.
        assert_eq!(summary["path"], json!("notes.md"));
    }

    #[test]
    fn unparseable_arguments_still_summarize() {
        let summary = summarize_args("not json at all");
        assert_eq!(summary, json!("not json at all"));
    }

    #[test]
    fn file_mutations_are_named_explicitly() {
        assert!(is_file_mutation("edit"));
        assert!(is_file_mutation("delete_file"));
        assert!(!is_file_mutation("read"));
        assert!(!is_file_mutation("bash"));
    }
}
