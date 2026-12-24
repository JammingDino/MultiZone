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
use crate::schedule::at_local;
use crate::state::AppState;
use chrono::{DateTime, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime};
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
    /// Where it was sent on: `{kind: "schedule" | "automation", targetId, name, at}`, oldest first.
    #[sqlx(skip)]
    pub links: Vec<Value>,
}

const SELECT: &str = "SELECT r.id, r.title, r.body, r.due_at, r.done, r.board_id, r.notebook_id, f.fired_at, r.created_at, r.updated_at \
                      FROM reminders r LEFT JOIN reminders_fired f ON f.reminder_id = r.id";

/// The hour an undated to-do, or a dated one with no time, reminds at.
const MORNING: u32 = 9;

/// When a to-do with this `due` reminds: its date and time; a date alone at 9:00; nothing
/// (or something unreadable, or a time already past) at the next 9:00.
pub fn reminder_time(due: Option<&str>, now: DateTime<Local>) -> i64 {
    let at9 = |d: NaiveDate| at_local(d.and_time(NaiveTime::from_hms_opt(MORNING, 0, 0).unwrap()));
    let next_morning = || {
        let today = at9(now.date_naive()).filter(|t| *t > now);
        today.or_else(|| at9(now.date_naive() + Duration::days(1))).map_or(now.timestamp_millis() + 86_400_000, |t| t.timestamp_millis())
    };
    let Some(d) = due.map(str::trim).filter(|d| !d.is_empty()) else { return next_morning() };
    let t = DateTime::parse_from_rfc3339(d)
        .map(|t| t.with_timezone(&Local))
        .ok()
        .or_else(|| ["%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M:%S"].iter().find_map(|f| NaiveDateTime::parse_from_str(d, f).ok()).and_then(at_local))
        .or_else(|| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok().and_then(at9));
    match t {
        Some(t) if t > now => t.timestamp_millis(),
        _ => next_morning(),
    }
}

pub async fn list(db: &SqlitePool, notebook_id: Option<&str>, pending: bool) -> AppResult<Vec<Reminder>> {
    let mut rs: Vec<Reminder> = sqlx::query_as(&format!("{SELECT} WHERE (?1 IS NULL OR r.notebook_id = ?1) AND (?2 = 0 OR r.done = 0) ORDER BY r.due_at"))
        .bind(notebook_id)
        .bind(pending)
        .fetch_all(db)
        .await?;
    let links: Vec<(String, String, String, String, i64)> = sqlx::query_as("SELECT reminder_id, kind, target_id, target_name, created_at FROM todo_links ORDER BY created_at").fetch_all(db).await?;
    for r in &mut rs {
        r.links = links.iter().filter(|l| l.0 == r.id).map(|l| json!({ "kind": l.1, "targetId": l.2, "name": l.3, "at": l.4 })).collect();
    }
    Ok(rs)
}

pub async fn get(db: &SqlitePool, id: &str) -> AppResult<Reminder> {
    let mut r: Reminder = sqlx::query_as(&format!("{SELECT} WHERE r.id = ?1")).bind(id).fetch_optional(db).await?.ok_or_else(|| AppError::NotFound(format!("reminder {id}")))?;
    let links: Vec<(String, String, String, i64)> = sqlx::query_as("SELECT kind, target_id, target_name, created_at FROM todo_links WHERE reminder_id = ? ORDER BY created_at").bind(id).fetch_all(db).await?;
    r.links = links.into_iter().map(|l| json!({ "kind": l.0, "targetId": l.1, "name": l.2, "at": l.3 })).collect();
    Ok(r)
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
    sqlx::query("DELETE FROM todo_links WHERE reminder_id = ?").bind(id).execute(db).await?;
    Ok(())
}

// ─── A to-do sent on: to a schedule or to an automation ──────────────────────

/// The scheduled run for a to-do: its text is the prompt. `v` is any of `{zoneId, projectId, name, repeat (once by
/// default), runAt (ms; the to-do's time by default), intervalMinutes, timeOfDay, weekdays}`.
pub fn schedule_for(r: &Reminder, v: &Value) -> AppResult<crate::schedule::ScheduleInput> {
    let mut o = serde_json::Map::new();
    o.insert("name".into(), json!(v["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).map_or_else(|| format!("To-do: {}", r.title.chars().take(60).collect::<String>()), str::to_string)));
    o.insert("prompt".into(), json!(r.title));
    for k in ["zoneId", "projectId", "intervalMinutes", "timeOfDay", "weekdays"] { if !v[k].is_null() { o.insert(k.into(), v[k].clone()); } }
    let repeat = v["repeat"].as_str().unwrap_or("once");
    o.insert("repeat".into(), json!(repeat));
    // A one-time run (and an interval's first firing) is at the to-do's time unless the caller says.
    if matches!(repeat, "once" | "interval") { o.insert("runAt".into(), v.get("runAt").filter(|x| !x.is_null()).cloned().unwrap_or(json!(r.due_at))); }
    serde_json::from_value(Value::Object(o)).map_err(|e| AppError::Invalid(format!("not a schedule: {e}")))
}

/// What an automation's run is told about the to-do: its prompt template can use `{{todo}}`, `{{body}}`, `{{due}}`.
pub fn automation_event(r: &Reminder) -> Value {
    let due = chrono::DateTime::from_timestamp_millis(r.due_at).map(|t| t.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default();
    json!({ "todo": r.title, "text": r.title, "body": r.body, "due": due, "dueAt": r.due_at, "done": r.done, "reminderId": r.id, "boardId": r.board_id, "notebookId": r.notebook_id })
}

async fn link(db: &SqlitePool, reminder_id: &str, kind: &str, target_id: &str, name: &str) -> AppResult<()> {
    sqlx::query("INSERT INTO todo_links (id, reminder_id, kind, target_id, target_name, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")
        .bind(new_id()).bind(reminder_id).bind(kind).bind(target_id).bind(name).bind(now_ts()).execute(db).await?;
    Ok(())
}

/// "Make this a schedule": a scheduled run in a zone with the to-do as its prompt → `{schedule, reminder}`.
pub async fn make_schedule(app: &AppHandle, id: &str, v: &Value, from_agent: Option<&crate::api::FromAgent>) -> AppResult<Value> {
    let db = &app.state::<AppState>().db;
    let r = get(db, id).await?;
    let mut run = schedule_for(&r, v)?;
    if let Some(from) = from_agent {
        run.created_by_chat_id = Some(from.chat.clone());
        crate::api::credentials::run_filed(db, from, &run).await?;
    }
    let run = crate::schedule::upsert(db, run).await?;
    link(db, id, "schedule", &run.id, &run.name).await?;
    let _ = app.emit("schedules-changed", json!({}));
    let _ = app.emit("reminders-changed", json!({ "id": id }));
    Ok(json!({ "schedule": run.presented(), "reminder": get(db, id).await? }))
}

/// "Run an automation": fire the picked one now (`{automationId, event?}`), the to-do's fields (and `event`'s) in
/// its event → `{runId, reminder}`.
pub async fn run_automation(app: &AppHandle, id: &str, v: &Value) -> AppResult<Value> {
    let db = &app.state::<AppState>().db;
    let r = get(db, id).await?;
    let tid = v["automationId"].as_str().filter(|t| !t.is_empty()).ok_or_else(|| AppError::Invalid("pick the automation to run: {automationId}".into()))?;
    let t = crate::triggers::get(db, tid).await?.ok_or_else(|| AppError::NotFound(format!("automation {tid}")))?;
    let mut event = automation_event(&r);
    if let (Some(e), Some(x)) = (event.as_object_mut(), v["event"].as_object()) { for (k, val) in x { e.insert(k.clone(), val.clone()); } }
    let run_id = crate::triggers::fire(app, tid, "a to-do".into(), event, true).await?;
    link(db, id, "automation", tid, &t.name).await?;
    let _ = app.emit("reminders-changed", json!({ "id": id }));
    Ok(json!({ "runId": run_id, "reminder": get(db, id).await? }))
}

/// A to-do as the notebook keeps it: `{text, who?, due?}`.
pub fn todo_reminder(todo: &Value, from: &str, now: DateTime<Local>) -> Option<Value> {
    let text = todo["text"].as_str().map(str::trim).filter(|t| !t.is_empty())?;
    let who = todo["who"].as_str().map(str::trim).filter(|w| !w.is_empty());
    let body = match who { Some(w) => format!("{w} · {from}"), None => from.to_string() };
    Some(json!({ "title": text, "body": body, "dueAt": reminder_time(todo["due"].as_str(), now) }))
}

/// A notebook written up again: one reminder per to-do. One it has already with the same words stays as it is (its time,
/// ticked or not, where it was sent on), as do ticked ones and those sent on; the other open ones go. How many are new.
pub async fn from_todos(db: &SqlitePool, notebook_id: &str, board_id: &str, from: &str, todos: &[Value]) -> AppResult<usize> {
    let now = Local::now();
    let mut new: Vec<Value> = todos.iter().filter_map(|t| todo_reminder(t, from, now)).collect();
    for old in list(db, Some(notebook_id), false).await? {
        let had = new.len();
        new.retain(|r| title_of(r).ok().flatten().as_deref() != Some(old.title.as_str()));
        if new.len() == had && !old.done && old.links.is_empty() { delete(db, &old.id).await?; }
    }
    for r in &mut new {
        r["notebookId"] = json!(notebook_id);
        r["boardId"] = json!(board_id);
        create(db, r).await?;
    }
    Ok(new.len())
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
        // The page shows it, and only hears of what fires once it has loaded.
        // shortcut: a page slower than this misses it; have the page ask for what fired if that happens.
        #[cfg(desktop)]
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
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
    use chrono::TimeZone;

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
    fn a_time_in_the_hour_the_clocks_skip_reminds_an_hour_later_that_day() {
        let hours = |n: i64| NaiveDate::from_ymd_opt(2026, 1, 1).unwrap().and_hms_opt(0, 30, 0).unwrap() + Duration::hours(n);
        // A zone without daylight saving has none.
        let Some(skipped) = (0..365 * 24).map(hours).find(|n| Local.from_local_datetime(n).earliest().is_none()) else { return };
        let now = Local.from_local_datetime(&(skipped - Duration::days(2))).unwrap();
        let due = skipped.format("%Y-%m-%dT%H:%M").to_string();
        let want = Local.from_local_datetime(&(skipped + Duration::hours(1))).unwrap().timestamp_millis();
        assert_eq!(reminder_time(Some(&due), now), want);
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

    fn todo(due_at: i64) -> Reminder {
        Reminder { id: "r1".into(), title: "Order the pump seals".into(), body: "Ana · Pump meeting".into(), due_at, done: false, board_id: Some("b".into()), notebook_id: Some("nb".into()), fired_at: None, created_at: 0, updated_at: 0, links: vec![] }
    }

    #[test]
    fn a_todo_becomes_a_scheduled_run_with_its_text_as_the_prompt() {
        let run = schedule_for(&todo(1_800_000_000_000), &json!({"zoneId": "z1"})).unwrap();
        assert_eq!((run.prompt.as_str(), run.name.as_str(), run.zone_id.as_deref(), run.repeat.as_deref(), run.run_at), ("Order the pump seals", "To-do: Order the pump seals", Some("z1"), Some("once"), Some(1_800_000_000_000)));
        // The caller's own time, name and repeat win; a daily run has no runAt.
        let run = schedule_for(&todo(5), &json!({"name": "Seals", "repeat": "daily", "timeOfDay": "08:30", "runAt": 9})).unwrap();
        assert_eq!((run.name.as_str(), run.repeat.as_deref(), run.time_of_day.as_deref(), run.run_at), ("Seals", Some("daily"), Some("08:30"), None));
        assert_eq!(schedule_for(&todo(5), &json!({"repeat": "weekly", "weekdays": [1, 3]})).unwrap().weekdays, Some(vec![1, 3]));
        assert!(schedule_for(&todo(5), &json!({"weekdays": "mon"})).is_err());
    }

    #[test]
    fn an_automation_is_told_the_todo() {
        let e = automation_event(&todo(1_800_000_000_000));
        assert_eq!((e["todo"].as_str(), e["body"].as_str(), e["reminderId"].as_str(), e["notebookId"].as_str()), (Some("Order the pump seals"), Some("Ana · Pump meeting"), Some("r1"), Some("nb")));
        assert_eq!(crate::triggers::render("Do: {{todo}} ({{body}})", &e), "Do: Order the pump seals (Ana · Pump meeting)");
    }

    #[tokio::test]
    async fn a_todo_remembers_where_it_was_sent_and_forgets_when_deleted() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let r = create(&db, &json!({"title": "Call", "dueAt": 5})).await.unwrap();
        link(&db, &r.id, "schedule", "s1", "To-do: Call").await.unwrap();
        link(&db, &r.id, "automation", "t1", "Mail it").await.unwrap();
        let got = get(&db, &r.id).await.unwrap();
        assert_eq!(got.links.iter().map(|l| l["kind"].as_str().unwrap()).collect::<Vec<_>>(), ["schedule", "automation"]);
        assert_eq!(list(&db, None, false).await.unwrap()[0].links.len(), 2);
        delete(&db, &r.id).await.unwrap();
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM todo_links").fetch_one(&db).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn todos_written_again_keep_what_was_set_on_them_and_fire_once() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let todos = vec![json!({"text": "A"}), json!({"text": "B", "who": "Ana"})];
        assert_eq!(from_todos(&db, "nb", "b", "Meeting", &todos).await.unwrap(), 2);
        let first = list(&db, Some("nb"), false).await.unwrap();
        let by = |l: &[Reminder], t: &str| l.iter().find(|r| r.title == t).cloned().unwrap();
        update(&db, &by(&first, "A").id, &json!({"done": true})).await.unwrap();
        update(&db, &by(&first, "B").id, &json!({"dueAt": 77})).await.unwrap();
        let again = [&todos[..], &[json!({"text": "C"})]].concat();
        assert_eq!(from_todos(&db, "nb", "b", "Meeting", &again).await.unwrap(), 1, "only C is new");
        let all = list(&db, Some("nb"), false).await.unwrap();
        assert_eq!((all.len(), by(&all, "A").done, by(&all, "B").due_at), (3, true, 77), "ticked stays ticked, a time set stays");
        assert_eq!(from_todos(&db, "nb", "b", "Meeting", &todos).await.unwrap(), 0);
        let all = list(&db, Some("nb"), false).await.unwrap();
        assert_eq!(all.len(), 2, "an open one no longer said goes");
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
