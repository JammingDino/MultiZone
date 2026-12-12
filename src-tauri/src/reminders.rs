//! Reminders (notebook phase 1, docs/NOTEBOOK.md): a to-do that tells you at a time.
//!
//! A notebook's to-dos become reminders on their own (`from_todos`); the API makes and
//! changes them too. The table syncs to the phone (migration 120), and each device
//! fires its own: the computer's window shows it (`reminder-fired`, picked up by the
//! page's notifications), and a phone's backend notifies itself, as `phone_notify` does,
//! since a paused phone page cannot. Which reminders this device has shown is kept in
//! `reminders_fired`, which does not sync, so the phone's still fires after the computer's.

use crate::commands::{new_id, now_ts};
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use chrono::{DateTime, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Reminder {
    pub id: String,
    pub title: String,
    pub body: String,
    pub due_at: i64,
    pub done: bool,
    pub board_id: Option<String>,
    pub notebook_id: Option<String>,
    /// When this device showed it; none yet.
    pub fired_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

const SELECT: &str = "SELECT r.id, r.title, r.body, r.due_at, r.done, r.board_id, r.notebook_id, f.fired_at, r.created_at, r.updated_at \
                      FROM reminders r LEFT JOIN reminders_fired f ON f.reminder_id = r.id";

/// The hour an undated to-do, or a dated one with no time, reminds at.
const MORNING: u32 = 9;

/// When a to-do with this `due` reminds: its date and time; a date alone at 9:00; nothing
/// (or something unreadable, or a time already past) at the next 9:00.
pub fn reminder_time(due: Option<&str>, now: DateTime<Local>) -> i64 {
    let at9 = |d: NaiveDate| Local.from_local_datetime(&d.and_time(NaiveTime::from_hms_opt(MORNING, 0, 0).unwrap())).earliest();
    let next_morning = || {
        let today = at9(now.date_naive()).filter(|t| *t > now);
        today.or_else(|| at9(now.date_naive() + Duration::days(1))).map_or(now.timestamp_millis() + 86_400_000, |t| t.timestamp_millis())
    };
    let Some(d) = due.map(str::trim).filter(|d| !d.is_empty()) else { return next_morning() };
    let t = DateTime::parse_from_rfc3339(d)
        .map(|t| t.with_timezone(&Local))
        .ok()
        .or_else(|| ["%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M:%S"].iter().find_map(|f| NaiveDateTime::parse_from_str(d, f).ok()).and_then(|n| Local.from_local_datetime(&n).earliest()))
        .or_else(|| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok().and_then(at9));
    match t {
        Some(t) if t > now => t.timestamp_millis(),
        _ => next_morning(),
    }
}

pub async fn list(db: &SqlitePool, notebook_id: Option<&str>, pending: bool) -> AppResult<Vec<Reminder>> {
    Ok(sqlx::query_as(&format!("{SELECT} WHERE (?1 IS NULL OR r.notebook_id = ?1) AND (?2 = 0 OR r.done = 0) ORDER BY r.due_at"))
        .bind(notebook_id)
        .bind(pending)
        .fetch_all(db)
        .await?)
}

pub async fn get(db: &SqlitePool, id: &str) -> AppResult<Reminder> {
    sqlx::query_as(&format!("{SELECT} WHERE r.id = ?1")).bind(id).fetch_optional(db).await?.ok_or_else(|| AppError::NotFound(format!("reminder {id}")))
}

fn title_of(v: &Value) -> AppResult<Option<String>> {
    match v.get("title").and_then(Value::as_str) {
        None => Ok(None),
        Some(t) if t.trim().is_empty() => Err(AppError::Invalid("a reminder needs a title".into())),
        Some(t) => Ok(Some(t.trim().chars().take(300).collect())),
    }
}

fn due_of(v: &Value) -> AppResult<Option<i64>> {
    match v.get("dueAt").filter(|d| !d.is_null()) {
        None => Ok(None),
        Some(d) => d.as_i64().filter(|d| *d > 0).map(Some).ok_or_else(|| AppError::Invalid("dueAt must be a time in milliseconds".into())),
    }
}

/// `{title, body?, dueAt (ms), boardId?, notebookId?}`.
pub async fn create(db: &SqlitePool, v: &Value) -> AppResult<Reminder> {
    let title = title_of(v)?.ok_or_else(|| AppError::Invalid("a reminder needs a title".into()))?;
    let due = due_of(v)?.ok_or_else(|| AppError::Invalid("a reminder needs dueAt (ms)".into()))?;
    let (id, now) = (new_id(), now_ts());
    let s = |k: &str| v.get(k).and_then(Value::as_str).filter(|x| !x.is_empty()).map(str::to_string);
    sqlx::query("INSERT INTO reminders (id, title, body, due_at, board_id, notebook_id, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)")
        .bind(&id).bind(&title).bind(s("body").unwrap_or_default().chars().take(1000).collect::<String>()).bind(due).bind(s("boardId")).bind(s("notebookId")).bind(now)
        .execute(db).await?;
    get(db, &id).await
}

/// Any of `{title, body, dueAt, done}`. A new time lets it fire again.
pub async fn update(db: &SqlitePool, id: &str, v: &Value) -> AppResult<Reminder> {
    get(db, id).await?;
    let due = due_of(v)?;
    sqlx::query("UPDATE reminders SET title = COALESCE(?1, title), body = COALESCE(?2, body), due_at = COALESCE(?3, due_at), done = COALESCE(?4, done), updated_at = ?5 WHERE id = ?6")
        .bind(title_of(v)?).bind(v.get("body").and_then(Value::as_str)).bind(due).bind(v.get("done").and_then(Value::as_bool)).bind(now_ts()).bind(id)
        .execute(db).await?;
    if due.is_some() {
        sqlx::query("DELETE FROM reminders_fired WHERE reminder_id = ?").bind(id).execute(db).await?;
    }
    get(db, id).await
}

pub async fn delete(db: &SqlitePool, id: &str) -> AppResult<()> {
    if sqlx::query("DELETE FROM reminders WHERE id = ?").bind(id).execute(db).await?.rows_affected() == 0 {
        return Err(AppError::NotFound(format!("reminder {id}")));
    }
    sqlx::query("DELETE FROM reminders_fired WHERE reminder_id = ?").bind(id).execute(db).await?;
    Ok(())
}

/// A to-do as the notebook keeps it: `{text, who?, due?}`.
pub fn todo_reminder(todo: &Value, from: &str, now: DateTime<Local>) -> Option<Value> {
    let text = todo["text"].as_str().map(str::trim).filter(|t| !t.is_empty())?;
    let who = todo["who"].as_str().map(str::trim).filter(|w| !w.is_empty());
    let body = match who { Some(w) => format!("{w} · {from}"), None => from.to_string() };
    Some(json!({ "title": text, "body": body, "dueAt": reminder_time(todo["due"].as_str(), now) }))
}

/// Replace a notebook's reminders that are not done with one per to-do. Done ones stay.
pub async fn from_todos(db: &SqlitePool, notebook_id: &str, board_id: &str, from: &str, todos: &[Value]) -> AppResult<usize> {
    sqlx::query("DELETE FROM reminders WHERE notebook_id = ?1 AND done = 0").bind(notebook_id).execute(db).await?;
    let now = Local::now();
    let mut n = 0;
    for t in todos {
        if let Some(mut r) = todo_reminder(t, from, now) {
            r["notebookId"] = json!(notebook_id);
            r["boardId"] = json!(board_id);
            create(db, &r).await?;
            n += 1;
        }
    }
    Ok(n)
}

/// Due, not done, and not yet shown on this device.
async fn due(db: &SqlitePool, now: i64) -> AppResult<Vec<Reminder>> {
    Ok(sqlx::query_as(&format!("{SELECT} WHERE r.done = 0 AND r.due_at <= ?1 AND f.fired_at IS NULL")).bind(now).fetch_all(db).await?)
}

async fn fire(app: &AppHandle, db: &SqlitePool, r: &Reminder) -> AppResult<()> {
    sqlx::query("INSERT OR IGNORE INTO reminders_fired (reminder_id, fired_at) VALUES (?, ?)").bind(&r.id).bind(now_ts()).execute(db).await?;
    tracing::info!("reminder due: {}", r.title);
    let _ = app.emit("reminder-fired", json!({ "id": r.id, "title": r.title, "body": r.body, "boardId": r.board_id, "notebookId": r.notebook_id }));
    #[cfg(mobile)]
    {
        use tauri_plugin_notification::NotificationExt;
        let _ = app.notification().builder().title(&r.title).body(&r.body).show();
    }
    Ok(())
}

/// Checks every 20 seconds. A reminder that came due while the app was closed fires at the next start.
pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            let db = app.state::<AppState>().db.clone();
            for r in due(&db, now_ts()).await.unwrap_or_default() {
                if let Err(e) = fire(&app, &db, &r).await {
                    tracing::warn!("reminder {} failed: {e}", r.id);
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(20)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Local> {
        Local.from_local_datetime(&NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()).unwrap()
    }
    fn ms(s: &str) -> i64 { at(s).timestamp_millis() }

    #[test]
    fn a_date_reminds_that_morning_and_a_time_at_that_time() {
        let now = at("2026-12-12 15:00");
        assert_eq!(reminder_time(Some("2026-12-18"), now), ms("2026-12-18 09:00"));
        assert_eq!(reminder_time(Some("2026-12-14T16:30"), now), ms("2026-12-14 16:30"));
        assert_eq!(reminder_time(Some("2026-12-14 16:30"), now), ms("2026-12-14 16:30"));
    }

    #[test]
    fn no_date_or_a_past_or_unreadable_one_reminds_next_morning() {
        let afternoon = at("2026-12-12 15:00");
        let tomorrow9 = ms("2026-12-13 09:00");
        assert_eq!(reminder_time(None, afternoon), tomorrow9);
        assert_eq!(reminder_time(Some("  "), afternoon), tomorrow9);
        assert_eq!(reminder_time(Some("next week sometime"), afternoon), tomorrow9);
        assert_eq!(reminder_time(Some("2026-12-01"), afternoon), tomorrow9);
        // Before nine, the next morning is today's.
        assert_eq!(reminder_time(None, at("2026-12-12 07:30")), ms("2026-12-12 09:00"));
    }

    #[test]
    fn a_todo_becomes_a_reminder_with_who_and_where_from() {
        let now = at("2026-12-12 15:00");
        let r = todo_reminder(&json!({"text": " Send the quote ", "who": "Ana", "due": "2026-12-15"}), "Pump meeting", now).unwrap();
        assert_eq!(r, json!({"title": "Send the quote", "body": "Ana · Pump meeting", "dueAt": ms("2026-12-15 09:00")}));
        let r = todo_reminder(&json!({"text": "Book the room"}), "Pump meeting", now).unwrap();
        assert_eq!(r["body"], "Pump meeting");
        assert!(todo_reminder(&json!({"text": "  "}), "x", now).is_none());
    }

    #[tokio::test]
    async fn todos_replace_open_reminders_keep_done_ones_and_fire_once() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let todos = vec![json!({"text": "A"}), json!({"text": "B", "who": "Ana"})];
        assert_eq!(from_todos(&db, "nb", "b", "Meeting", &todos).await.unwrap(), 2);
        let first = list(&db, Some("nb"), false).await.unwrap();
        update(&db, &first[0].id, &json!({"done": true})).await.unwrap();
        assert_eq!(from_todos(&db, "nb", "b", "Meeting", &todos).await.unwrap(), 2);
        let all = list(&db, Some("nb"), false).await.unwrap();
        assert_eq!(all.len(), 3, "the done one stays, the open one is replaced");
        assert_eq!(all.iter().filter(|r| r.done).count(), 1);
        // Due now: listed once, then not again once marked shown.
        let open = all.iter().find(|r| !r.done).unwrap().id.clone();
        update(&db, &open, &json!({"dueAt": 1})).await.unwrap();
        assert_eq!(due(&db, now_ts()).await.unwrap().len(), 1);
        sqlx::query("INSERT INTO reminders_fired VALUES (?, 1)").bind(&open).execute(&db).await.unwrap();
        assert!(due(&db, now_ts()).await.unwrap().is_empty());
        // A new time fires again.
        update(&db, &open, &json!({"dueAt": 2})).await.unwrap();
        assert_eq!(due(&db, now_ts()).await.unwrap().len(), 1);
    }
}
