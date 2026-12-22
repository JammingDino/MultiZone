//! Scheduled runs (0.18) — prompts sent on a clock.
//!
//! Schema and the reasoning behind its columns are in migration 048. A run
//! fires through `run_send_entry`, the same path a message typed in the window
//! takes, so everything a turn does — tools, approvals, sub-agents, the stop
//! button — works the same for it. With close-to-tray (see `tray`) the app is
//! usually still running when the clock comes round, window or no window.
//!
//! A run that came due while the app was closed fires once at the next start,
//! not once per missed occurrence: an inbox sweep that missed three noons
//! wants one sweep, not three.

use crate::commands::messages::{run_send_entry, EngineCtx, InputPart, StreamSink, TurnOverride};
use crate::commands::now_ts;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledRun {
    pub id: String,
    pub name: String,
    pub prompt: String,
    /// `new_chat` or `chat`.
    pub target: String,
    pub chat_id: Option<String>,
    pub zone_id: Option<String>,
    pub project_id: Option<String>,
    pub watch_chat_id: Option<String>,
    /// `once`, `interval`, `daily` or `weekly`.
    pub repeat: String,
    pub interval_minutes: Option<i64>,
    pub time_of_day: Option<String>,
    /// JSON array of weekdays, 0 = Sunday.
    pub weekdays: Option<String>,
    pub next_run_at: Option<i64>,
    /// A one-time run's time, as given. Its own field because a switched-off run
    /// answers `nextRunAt: null` (it won't run) but the editor still needs the time.
    #[sqlx(default)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_at: Option<i64>,
    pub enabled: bool,
    pub last_run_at: Option<i64>,
    pub last_chat_id: Option<String>,
    pub last_error: Option<String>,
    /// Shown on the run, not an error: a skipped firing, or a deleted zone it now runs without.
    pub notice: Option<String>,
    pub created_by_chat_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

const COLS: &str = "id, name, prompt, target, chat_id, zone_id, project_id, watch_chat_id, repeat, \
                    interval_minutes, time_of_day, weekdays, next_run_at, enabled, last_run_at, \
                    last_chat_id, last_error, notice, created_by_chat_id, created_at, updated_at";

/// What a caller — the settings tab, the API, the `schedule_run` tool — asks
/// for. `run_at` is the first (or only) firing for `once` and `interval`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleInput {
    pub id: Option<String>,
    pub name: String,
    pub prompt: String,
    #[serde(default)]
    pub target: Option<String>,
    pub chat_id: Option<String>,
    pub zone_id: Option<String>,
    pub project_id: Option<String>,
    pub watch_chat_id: Option<String>,
    #[serde(default)]
    pub repeat: Option<String>,
    pub interval_minutes: Option<i64>,
    pub time_of_day: Option<String>,
    pub weekdays: Option<Vec<u32>>,
    pub run_at: Option<i64>,
    pub enabled: Option<bool>,
    pub created_by_chat_id: Option<String>,
}

fn parse_time(s: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(s.trim(), "%H:%M").ok()
}

fn at_local(date: NaiveDate, time: NaiveTime) -> Option<DateTime<Local>> {
    // `earliest` resolves the hour a DST change repeats; a time in the hour it
    // skips runs an hour later, as a clock on the wall would have it, not a day later.
    let at = date.and_time(time);
    Local.from_local_datetime(&at).earliest().or_else(|| Local.from_local_datetime(&(at + Duration::hours(1))).earliest())
}

/// The next firing strictly after `after`, or `None` when the schedule has no
/// more (a `once`, or a malformed row). Pure apart from the local timezone.
pub fn next_after(
    repeat: &str,
    interval_minutes: Option<i64>,
    time_of_day: Option<&str>,
    weekdays: &[u32],
    after: DateTime<Local>,
) -> Option<i64> {
    match repeat {
        "interval" => {
            let m = interval_minutes.filter(|m| *m > 0)?;
            // Checked: a huge interval from the API or a model is "no next run", not a panic.
            Some(after.checked_add_signed(Duration::try_minutes(m)?)?.timestamp_millis())
        }
        "daily" | "weekly" => {
            let time = parse_time(time_of_day?)?;
            (0..=8).find_map(|d| {
                let date = after.date_naive() + Duration::days(d);
                let day_ok = repeat == "daily"
                    || weekdays.contains(&date.weekday().num_days_from_sunday());
                at_local(date, time).filter(|t| day_ok && *t > after).map(|t| t.timestamp_millis())
            })
        }
        _ => None,
    }
}

fn weekdays_of(json: Option<&str>) -> Vec<u32> {
    json.and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default()
}

/// Validate a request and write it. Returns the stored row.
pub async fn upsert(db: &SqlitePool, input: ScheduleInput) -> AppResult<ScheduledRun> {
    let bad = |m: &str| AppError::Invalid(m.to_string());
    let name = input.name.trim().to_string();
    let prompt = input.prompt.trim().to_string();
    if prompt.is_empty() {
        return Err(bad("A scheduled run needs a prompt."));
    }
    let target = input.target.clone().unwrap_or_else(|| "new_chat".into());
    if !matches!(target.as_str(), "new_chat" | "chat") {
        return Err(bad("target must be new_chat or chat"));
    }
    if target == "chat" && input.chat_id.is_none() {
        return Err(bad("A run that appends to a chat needs the chat."));
    }
    let repeat = input.repeat.clone().unwrap_or_else(|| "once".into());
    let weekdays: Vec<u32> = input.weekdays.clone().unwrap_or_default().into_iter().filter(|d| *d < 7).collect();
    let now = Local::now();
    let next = match repeat.as_str() {
        "once" => {
            let at = input.run_at.ok_or_else(|| bad("A one-time run needs a time."))?;
            // A time already gone fired at the next tick, unannounced: most often a time a model worked out wrong.
            if input.enabled != Some(false) && at < now.timestamp_millis() - 60_000 {
                let when = Local.timestamp_millis_opt(at).single().map(|t| t.format("%Y-%m-%d %H:%M").to_string());
                return Err(bad(&format!(
                    "That time ({}) has already passed. Pick a later one, or use Run now.",
                    when.unwrap_or_default()
                )));
            }
            Some(at)
        }
        "interval" => {
            let m = input.interval_minutes.filter(|m| *m > 0).ok_or_else(|| bad("Repeat every how many minutes?"))?;
            // ten years: further out is a typo, and a date nothing can show
            let first = next_after("interval", Some(m), None, &[], now).filter(|_| m <= 5_256_000).ok_or_else(|| bad("That interval is too long."))?;
            Some(input.run_at.unwrap_or(first))
        }
        "daily" | "weekly" => {
            let t = input.time_of_day.as_deref().filter(|t| parse_time(t).is_some());
            let t = t.ok_or_else(|| bad("A daily or weekly run needs a time as HH:MM."))?;
            if repeat == "weekly" && weekdays.is_empty() {
                return Err(bad("A weekly run needs at least one day."));
            }
            next_after(&repeat, None, Some(t), &weekdays, now)
        }
        _ => return Err(bad("repeat must be once, interval, daily or weekly")),
    };
    // Named rather than left to the foreign keys, which answered a raw 500 (sweep 24).
    for (id, table, what) in [
        (&input.chat_id, "chats", "chat"),
        (&input.watch_chat_id, "chats", "chat to report on"),
        (&input.zone_id, "zones", "zone"),
        (&input.project_id, "projects", "project"),
    ] {
        let Some(id) = id else { continue };
        let found: Option<i64> = sqlx::query_scalar(&format!("SELECT 1 FROM {table} WHERE id = ?1"))
            .bind(id)
            .fetch_optional(db)
            .await?;
        if found.is_none() {
            return Err(bad(&format!("There is no {what} {id}.")));
        }
    }
    // A run into a chat is answered by that chat, whatever zone it names.
    crate::commands::zones::none_of_a_chat(db, input.zone_id.as_deref().filter(|_| target == "new_chat").as_slice()).await?;
    let name = if name.is_empty() { prompt.chars().take(40).collect() } else { name };
    let id = crate::commands::id_or_new(input.id.clone());
    let ts = now_ts();
    sqlx::query(
        "INSERT INTO scheduled_runs (id, name, prompt, target, chat_id, zone_id, project_id, watch_chat_id,
            repeat, interval_minutes, time_of_day, weekdays, next_run_at, enabled, created_by_chat_id,
            created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?16)
         ON CONFLICT(id) DO UPDATE SET
            name = excluded.name, prompt = excluded.prompt, target = excluded.target,
            chat_id = excluded.chat_id, zone_id = excluded.zone_id, project_id = excluded.project_id,
            watch_chat_id = excluded.watch_chat_id, repeat = excluded.repeat,
            interval_minutes = excluded.interval_minutes, time_of_day = excluded.time_of_day,
            weekdays = excluded.weekdays, next_run_at = excluded.next_run_at,
            enabled = excluded.enabled, notice = NULL, updated_at = excluded.updated_at",
    )
    .bind(&id)
    .bind(&name)
    .bind(&prompt)
    .bind(&target)
    .bind(if target == "chat" { input.chat_id.clone() } else { None })
    .bind(&input.zone_id)
    .bind(&input.project_id)
    .bind(&input.watch_chat_id)
    .bind(&repeat)
    .bind(input.interval_minutes)
    .bind(&input.time_of_day)
    .bind((!weekdays.is_empty()).then(|| serde_json::to_string(&weekdays).unwrap_or_default()))
    .bind(next)
    .bind(input.enabled.unwrap_or(true))
    .bind(&input.created_by_chat_id)
    .bind(ts)
    .execute(db)
    .await?;
    get(db, &id).await?.ok_or_else(|| AppError::NotFound(format!("scheduled run {id}")))
}

pub async fn get(db: &SqlitePool, id: &str) -> AppResult<Option<ScheduledRun>> {
    Ok(sqlx::query_as(&format!("SELECT {COLS} FROM scheduled_runs WHERE id = ?1"))
        .bind(id)
        .fetch_optional(db)
        .await?)
}

pub async fn list(db: &SqlitePool) -> AppResult<Vec<ScheduledRun>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {COLS} FROM scheduled_runs ORDER BY enabled DESC, next_run_at IS NULL, next_run_at, name"
    ))
    .fetch_all(db)
    .await?)
}

impl ScheduledRun {
    /// As callers see it: a switched-off run has no next run (sweep 15 call).
    pub fn presented(mut self) -> Self {
        if self.repeat == "once" {
            self.run_at = self.next_run_at;
        }
        if !self.enabled {
            self.next_run_at = None;
        }
        self
    }
}

pub async fn delete(db: &SqlitePool, id: &str) -> AppResult<bool> {
    let r = sqlx::query("DELETE FROM scheduled_runs WHERE id = ?1").bind(id).execute(db).await?;
    Ok(r.rows_affected() > 0)
}

/// Start the clock. One task for the life of the app.
pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        crate::usage_history::restore(&app.state::<AppState>().db).await;
        if let Err(e) = note_cut_off(&app.state::<AppState>().db).await {
            tracing::warn!("naming the scheduled runs cut off by the last close: {e}");
        }
        loop {
            crate::usage_history::sample(&app.state::<AppState>().db).await;
            if let Err(e) = tick(&app).await {
                tracing::warn!("scheduler tick failed: {e}");
            }
            tokio::time::sleep(std::time::Duration::from_secs(20)).await;
        }
    });
}

/// A run the app closed in the middle of says so, as a failed one does; its chat still offers to carry on.
async fn note_cut_off(db: &SqlitePool) -> AppResult<()> {
    let rows: Vec<(String, String, Option<i64>)> =
        sqlx::query_as("SELECT id, last_chat_id, last_run_at FROM scheduled_runs WHERE target != 'chat' AND last_chat_id IS NOT NULL").fetch_all(db).await?;
    for (id, chat, last) in rows {
        if let Some(i) = crate::commands::messages::resume::interrupted_turn(db, &chat).await.filter(|i| i.reason == "crash" && i.at > last.unwrap_or(0)) {
            sqlx::query("UPDATE scheduled_runs SET last_run_at = ?1, last_error = 'The app closed during this run. Open its chat to carry on.' WHERE id = ?2").bind(i.at).bind(&id).execute(db).await?;
        }
    }
    Ok(())
}

async fn tick(app: &AppHandle) -> AppResult<()> {
    let db = app.state::<AppState>().db.clone();
    realign(&db).await?;
    let due: Vec<ScheduledRun> = sqlx::query_as(&format!(
        "SELECT {COLS} FROM scheduled_runs WHERE enabled = 1 AND next_run_at IS NOT NULL AND next_run_at <= ?1"
    ))
    .bind(now_ts())
    .fetch_all(&db)
    .await?;
    // Over the weekly plan use set to pause at (0.23.0): due runs stay due,
    // and fire once the use drops or the week resets.
    if !due.is_empty() {
        if let Some(why) = crate::limit_resume::plan_pause(&db).await {
            let mut changed = false;
            for run in &due {
                changed |= set_notice(&db, &run.id, Some(&why)).await;
            }
            if changed {
                let _ = app.emit("schedules-changed", serde_json::json!({}));
            }
            return Ok(());
        }
    }
    for run in due {
        // Rescheduled before it fires: a crash mid-run must not fire it again.
        let next = next_after(
            &run.repeat,
            run.interval_minutes,
            run.time_of_day.as_deref(),
            &weekdays_of(run.weekdays.as_deref()),
            Local::now(),
        );
        sqlx::query("UPDATE scheduled_runs SET next_run_at = ?1, enabled = ?2 WHERE id = ?3")
            .bind(next)
            .bind(next.is_some())
            .bind(&run.id)
            .execute(&db)
            .await?;
        // A run still going from its last firing is not started again beside
        // itself: an interval shorter than the run would stack turns without end.
        if in_flight().lock().map(|f| f.contains(&run.id)).unwrap_or(false) {
            note_skip(&db, &run.id, &Local::now().format("%H:%M").to_string()).await;
            let _ = app.emit("schedules-changed", serde_json::json!({ "id": run.id }));
            continue;
        }
        note_skip(&db, &run.id, "").await;
        let app = app.clone();
        tauri::async_runtime::spawn(async move { fire(&app, run).await });
    }
    Ok(())
}

const SKIPPED: &str = "Skipped at ";

/// Say on the run that a firing was skipped (`at` is the time), or with `at`
/// empty clear that, as a firing that goes ahead does. A notice that isn't a
/// skip (a deleted zone) is never overwritten or cleared here.
async fn note_skip(db: &SqlitePool, id: &str, at: &str) {
    let note = (!at.is_empty()).then(|| format!("{SKIPPED}{at}: the previous run was still going."));
    set_notice(db, id, note.as_deref()).await;
}

/// Set or clear a passing notice (a skip, a wait for plan use), never one
/// that isn't (a deleted zone). True when it changed.
async fn set_notice(db: &SqlitePool, id: &str, note: Option<&str>) -> bool {
    sqlx::query(
        "UPDATE scheduled_runs SET notice = ?1 WHERE id = ?2 AND notice IS NOT ?1
            AND (notice IS NULL OR substr(notice, 1, length(?3)) = ?3 OR substr(notice, 1, 8) = 'Waiting:')",
    )
    .bind(note)
    .bind(id)
    .bind(SKIPPED)
    .execute(db)
    .await
    .is_ok_and(|r| r.rows_affected() > 0)
}

/// Move daily and weekly runs not yet due to their time in the current time
/// zone. `next_run_at` is an instant worked out in the zone of the day it was
/// set, so after travel (or a changed system zone) "09:00" fired at the old
/// zone's nine; the next firing after now is what it would be if set today.
async fn realign(db: &SqlitePool) -> AppResult<()> {
    let rows: Vec<(String, String, Option<String>, Option<String>, i64)> = sqlx::query_as(
        "SELECT id, repeat, time_of_day, weekdays, next_run_at FROM scheduled_runs
          WHERE enabled = 1 AND repeat IN ('daily', 'weekly') AND next_run_at > ?1",
    )
    .bind(now_ts())
    .fetch_all(db)
    .await?;
    for (id, repeat, time, days, stored) in rows {
        let next = next_after(&repeat, None, time.as_deref(), &weekdays_of(days.as_deref()), Local::now());
        if next.is_some_and(|n| n != stored) {
            sqlx::query("UPDATE scheduled_runs SET next_run_at = ?1 WHERE id = ?2").bind(next).bind(&id).execute(db).await?;
        }
    }
    Ok(())
}

/// Ids of the runs firing right now.
fn in_flight() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static SET: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::OnceLock::new();
    SET.get_or_init(Default::default)
}

/// Fire a run now, whatever its schedule says. Also what "Run now" does.
pub async fn fire(app: &AppHandle, run: ScheduledRun) {
    let state = app.state::<AppState>();
    let db = state.db.clone();
    let _ = in_flight().lock().map(|mut f| f.insert(run.id.clone()));
    let result = futures_util::FutureExt::catch_unwind(std::panic::AssertUnwindSafe(fire_inner(app, &run)))
        .await
        .unwrap_or_else(|_| Err(AppError::Other("the run stopped unexpectedly (a bug in MultiZone). Run it again".into())));
    let _ = in_flight().lock().map(|mut f| f.remove(&run.id));
    let (chat_id, error) = match result {
        Ok((chat_id, failed)) => (Some(chat_id).filter(|c| !c.is_empty()), failed),
        Err(e) => {
            tracing::warn!("scheduled run {} failed: {e}", run.name);
            (None, Some(e.to_string()))
        }
    };
    let _ = sqlx::query(
        "UPDATE scheduled_runs SET last_run_at = ?1, last_chat_id = COALESCE(?2, last_chat_id), last_error = ?3
          WHERE id = ?4",
    )
    .bind(now_ts())
    .bind(&chat_id)
    .bind(&error)
    .bind(&run.id)
    .execute(&db)
    .await;
    let _ = app.emit("schedules-changed", serde_json::json!({ "id": run.id }));
}

/// The chat the run went to, and the turn's error if it failed there.
async fn fire_inner(app: &AppHandle, run: &ScheduledRun) -> AppResult<(String, Option<String>)> {
    let state = app.state::<AppState>();
    // The Monday goals notice rides this clock too: numbers only, no chat.
    if run.id == crate::goal_week::SCHEDULE_ID {
        crate::goal_week::weekly(app, &state.db).await?;
        return Ok((String::new(), None));
    }
    // A goal's check-in clock: the goal engine reads the board to its lead (docs/GOALS.md).
    if let Some(goal) = crate::goals::for_schedule(&state.db, &run.id).await {
        return crate::goals::check_in(app, &goal).await;
    }
    let start = now_ts();
    let chat_id = if run.target == "chat" {
        let id = run.chat_id.clone().ok_or_else(|| AppError::Invalid("this run has no chat to add to. Edit it and pick one".into()))?;
        let exists: Option<String> = sqlx::query_scalar("SELECT id FROM chats WHERE id = ?1")
            .bind(&id)
            .fetch_optional(&state.db)
            .await?;
        exists.ok_or_else(|| AppError::NotFound("the chat this run adds to was deleted. Edit the run and pick another.".into()))?
    } else {
        let chat = crate::commands::chats::create_chat(
            app.state::<AppState>(),
            run.zone_id.clone(),
            run.project_id.clone(),
        )
        .await?;
        let title = format!("{} · {}", run.name, Local::now().format("%b %-d %H:%M"));
        sqlx::query("UPDATE chats SET title = ?1 WHERE id = ?2")
            .bind(&title)
            .bind(&chat.id)
            .execute(&state.db)
            .await?;
        chat.id
    };
    sqlx::query("UPDATE scheduled_runs SET last_chat_id = ?1 WHERE id = ?2")
        .bind(&chat_id)
        .bind(&run.id)
        .execute(&state.db)
        .await?;
    let _ = app.emit("chats-changed", serde_json::json!({}));

    let mut note = format!(
        "This message was sent by the scheduled run \"{}\" at {}, not typed by the user just now — \
         they may not be watching. Do the task and report what you found or did.",
        run.name,
        Local::now().format("%Y-%m-%d %H:%M"),
    );
    if let Some(watch) = &run.watch_chat_id {
        // Unattended, so a locked chat is never read into this run (0.20).
        crate::chat_lock::ensure_reachable(&state.db, None, watch).await?;
        let transcript = crate::tools::subchat::transcript(&state.db, watch).await.unwrap_or_default();
        // The tail: a progress report is about where the work is now.
        let skip = transcript.chars().count().saturating_sub(16_000);
        let tail: String = transcript.chars().skip(skip).collect();
        let title: Option<String> = sqlx::query_scalar("SELECT title FROM chats WHERE id = ?1")
            .bind(watch)
            .fetch_optional(&state.db)
            .await?;
        note.push_str(&format!(
            "\n\nThe latest of the chat \"{}\" you are reporting on{}:\n\n{tail}",
            title.unwrap_or_default(),
            if skip > 0 { " (its earlier part is cut)" } else { "" },
        ));
    }
    let parts = vec![
        InputPart::HiddenText { text: note },
        InputPart::Text { text: run.prompt.clone() },
    ];
    let ctx = EngineCtx::from_state(&state);
    let sink = StreamSink::tauri(app.clone());
    // Nobody is at the window for a scheduled run: approvals keep their limit.
    run_send_entry(&ctx, &sink, &chat_id, parts, TurnOverride { unattended: true, autonomous: true, ..Default::default() }).await?;
    // A turn that failed is a stream event, not an Err: read it back as a
    // `?wait=true` send does, or the run reads as fine (sweep 24).
    let failed = crate::events::turn_error_since(&state.db, &chat_id, start).await?;
    Ok((chat_id, failed))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cut off, carried on since, and finished: only the first is news, and only once.
    #[tokio::test]
    async fn a_run_the_app_closed_on_says_so() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for (id, ended) in [("cut", false), ("fine", true)] {
            sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES (?1, 't', 0, 0)").bind(id).execute(&db).await.unwrap();
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, ?1, 'user', 'go', 5)").bind(id).execute(&db).await.unwrap();
            crate::events::record(&db, id, Some(id), None, "turn_start", "", None).await;
            if ended {
                crate::events::record(&db, id, Some(id), None, "turn_end", "", None).await;
            }
            let run = upsert(&db, ScheduleInput { name: id.into(), prompt: "p".into(), repeat: Some("interval".into()), interval_minutes: Some(60), ..Default::default() }).await.unwrap();
            sqlx::query("UPDATE scheduled_runs SET id = ?1, last_chat_id = ?1, last_run_at = 5 WHERE id = ?2").bind(id).bind(&run.id).execute(&db).await.unwrap();
        }
        note_cut_off(&db).await.unwrap();
        let err = |id: &'static str| { let db = db.clone(); async move { get(&db, id).await.unwrap().unwrap().last_error } };
        assert!(err("cut").await.unwrap().contains("app closed"));
        assert_eq!(err("fine").await, None);
        sqlx::query("UPDATE scheduled_runs SET last_error = NULL").execute(&db).await.unwrap();
        note_cut_off(&db).await.unwrap();
        assert_eq!(err("cut").await, None, "said once");
    }

    #[tokio::test]
    async fn a_switched_off_run_has_no_next_run_but_keeps_its_one_time() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO scheduled_runs (id, name, prompt, target, repeat, time_of_day, next_run_at, enabled, created_at, updated_at)
                     VALUES ('d', 'd', 'p', 'new_chat', 'daily', '09:00', 500, 0, 1, 1), ('o', 'o', 'p', 'new_chat', 'once', NULL, 700, 0, 1, 1),
                            ('on', 'on', 'p', 'new_chat', 'daily', '09:00', 900, 1, 1, 1)")
            .execute(&db).await.unwrap();
        let got = |id: &str| { let id = id.to_string(); let db = db.clone(); async move { get(&db, &id).await.unwrap().unwrap().presented() } };
        let d = got("d").await;
        assert_eq!((d.next_run_at, d.run_at), (None, None));
        let o = got("o").await;
        assert_eq!((o.next_run_at, o.run_at), (None, Some(700)));
        assert_eq!(got("on").await.next_run_at, Some(900));
    }

    fn local(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(y, mo, d, h, mi, 0).earliest().unwrap()
    }

    #[tokio::test]
    async fn an_interval_of_thousands_of_years_is_refused() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let mk = |m| ScheduleInput { name: "n".into(), prompt: "p".into(), repeat: Some("interval".into()), interval_minutes: Some(m), ..Default::default() };
        assert!(upsert(&db, mk(99_999_999_999)).await.is_err());
        assert!(upsert(&db, mk(60)).await.is_ok());
    }

    #[test]
    fn daily_fires_later_today_or_tomorrow() {
        let morning = local(2026, 9, 28, 9, 0);
        let noon = next_after("daily", None, Some("12:00"), &[], morning).unwrap();
        assert_eq!(noon, local(2026, 9, 28, 12, 0).timestamp_millis());
        let evening = local(2026, 9, 28, 13, 0);
        let next = next_after("daily", None, Some("12:00"), &[], evening).unwrap();
        assert_eq!(next, local(2026, 9, 29, 12, 0).timestamp_millis());
    }

    #[test]
    fn weekly_skips_to_the_next_listed_day() {
        // 2026-09-28 is a Monday. Fridays only.
        let monday = local(2026, 9, 28, 9, 0);
        let next = next_after("weekly", None, Some("08:30"), &[5], monday).unwrap();
        assert_eq!(next, local(2026, 10, 2, 8, 30).timestamp_millis());
    }

    /// A run set in one zone is moved to its time in the zone now in force, and
    /// one already right is left alone.
    #[tokio::test]
    async fn a_daily_run_follows_the_current_time_zone() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let right = next_after("daily", None, Some("09:00"), &[], Local::now()).unwrap();
        for (id, at) in [("stale", right + 5 * 3_600_000), ("right", right)] {
            sqlx::query("INSERT INTO scheduled_runs (id, name, prompt, target, repeat, time_of_day, next_run_at, enabled, created_at, updated_at)
                         VALUES (?1, 'n', 'p', 'new_chat', 'daily', '09:00', ?2, 1, 0, 0)")
                .bind(id).bind(at).execute(&db).await.unwrap();
        }
        realign(&db).await.unwrap();
        for id in ["stale", "right"] {
            assert_eq!(get(&db, id).await.unwrap().unwrap().next_run_at, Some(right), "{id}");
        }
    }

    /// A chat, zone or project that isn't there is named, not a foreign-key 500.
    #[tokio::test]
    async fn a_missing_chat_zone_or_project_is_named() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let input = |extra: serde_json::Value| {
            let mut v = serde_json::json!({ "name": "n", "prompt": "p", "repeat": "daily", "timeOfDay": "09:00" });
            v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            serde_json::from_value::<ScheduleInput>(v).unwrap()
        };
        for (v, what) in [
            (serde_json::json!({ "target": "chat", "chatId": "gone" }), "no chat gone"),
            (serde_json::json!({ "zoneId": "gone" }), "no zone gone"),
            (serde_json::json!({ "projectId": "gone" }), "no project gone"),
            (serde_json::json!({ "watchChatId": "gone" }), "no chat to report on gone"),
        ] {
            let e = upsert(&db, input(v)).await.unwrap_err();
            assert!(matches!(&e, AppError::Invalid(m) if m.contains(what)), "{e}");
        }
        assert!(upsert(&db, input(serde_json::json!({}))).await.is_ok());
    }

    /// Deleting a run's zone leaves it running on the default zone, and says so
    /// on the run until it is edited.
    #[tokio::test]
    async fn a_run_whose_zone_is_deleted_says_so() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Night shift', 'm', 0, 0)").execute(&db).await.unwrap();
        let input = ScheduleInput { id: Some("r".into()), name: "n".into(), prompt: "p".into(), zone_id: Some("z".into()), repeat: Some("interval".into()), interval_minutes: Some(5), ..Default::default() };
        upsert(&db, input.clone()).await.unwrap();
        sqlx::query("DELETE FROM zones WHERE id = 'z'").execute(&db).await.unwrap();
        let run = get(&db, "r").await.unwrap().unwrap();
        assert_eq!(run.zone_id, None);
        assert_eq!(run.notice.as_deref(), Some("Its zone \"Night shift\" was deleted, so it runs on the default zone."));
        upsert(&db, ScheduleInput { zone_id: None, ..input }).await.unwrap();
        assert_eq!(get(&db, "r").await.unwrap().unwrap().notice, None);
    }

    /// A model asked side by side has a zone that goes with its chat: no run that starts chats of its own may use it.
    #[tokio::test]
    async fn a_run_on_a_zone_that_goes_with_its_chat_is_refused() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, chat_id, created_at, updated_at) VALUES ('its', 'qwen', 'm', 'c', 0, 0)").execute(&db).await.unwrap();
        let input = ScheduleInput { prompt: "p".into(), zone_id: Some("its".into()), repeat: Some("interval".into()), interval_minutes: Some(5), ..Default::default() };
        let e = upsert(&db, input.clone()).await.unwrap_err();
        assert!(matches!(&e, AppError::Invalid(m) if m.contains("\"qwen\" belongs to one")), "{e}");
        upsert(&db, ScheduleInput { target: Some("chat".into()), chat_id: Some("c".into()), ..input }).await.expect("the chat answers it itself");
    }

    /// A skip is a notice, gone at the next firing, and never replaces a
    /// deleted zone's notice.
    #[tokio::test]
    async fn a_skip_is_a_notice_until_the_next_firing() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let input = ScheduleInput { id: Some("r".into()), name: "n".into(), prompt: "p".into(), repeat: Some("interval".into()), interval_minutes: Some(1), ..Default::default() };
        upsert(&db, input).await.unwrap();
        let notice = |db: SqlitePool| async move { get(&db, "r").await.unwrap().unwrap() };
        note_skip(&db, "r", "21:48").await;
        let run = notice(db.clone()).await;
        assert_eq!(run.notice.as_deref(), Some("Skipped at 21:48: the previous run was still going."));
        assert_eq!(run.last_error, None);
        note_skip(&db, "r", "").await;
        assert_eq!(notice(db.clone()).await.notice, None);
        // A wait for plan use is passing too, and set only once.
        assert!(set_notice(&db, "r", Some("Waiting: weekly use 93%")).await);
        assert!(!set_notice(&db, "r", Some("Waiting: weekly use 93%")).await, "unchanged");
        note_skip(&db, "r", "").await;
        assert_eq!(notice(db.clone()).await.notice, None);
        sqlx::query("UPDATE scheduled_runs SET notice = 'Its zone \"z\" was deleted, so it runs on the default zone.' WHERE id = 'r'").execute(&db).await.unwrap();
        note_skip(&db, "r", "22:00").await;
        note_skip(&db, "r", "").await;
        assert!(notice(db).await.notice.unwrap().starts_with("Its zone"));
    }

    #[tokio::test]
    async fn a_one_time_run_in_the_past_is_refused_not_fired() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let at = |ms: i64| ScheduleInput { prompt: "p".into(), repeat: Some("once".into()), run_at: Some(Local::now().timestamp_millis() + ms), ..Default::default() };
        let e = upsert(&db, at(-3_600_000)).await.unwrap_err().to_string();
        assert!(e.contains("already passed"), "{e}");
        upsert(&db, at(600_000)).await.unwrap();
        upsert(&db, at(-10_000)).await.expect("a minute's slack for 'now'");
        upsert(&db, ScheduleInput { enabled: Some(false), ..at(-3_600_000) }).await.expect("a switched-off one keeps its time");
    }

    #[test]
    fn interval_and_once() {
        let t = local(2026, 9, 28, 9, 0);
        assert_eq!(
            next_after("interval", Some(30), None, &[], t),
            Some(local(2026, 9, 28, 9, 30).timestamp_millis())
        );
        assert_eq!(next_after("once", None, None, &[], t), None);
        assert_eq!(next_after("daily", None, Some("nonsense"), &[], t), None);
        assert_eq!(next_after("interval", Some(1_000_000_000_000), None, &[], t), None);
        assert_eq!(next_after("interval", Some(i64::MAX), None, &[], t), None);
    }

    /// In a zone with daylight saving, the day it starts has no 02:30 (or whenever it is): that day's run still comes.
    #[test]
    fn a_time_the_clocks_skip_still_runs_that_day() {
        let start = Local.with_ymd_and_hms(2026, 1, 1, 12, 0, 0).unwrap();
        for half_hours in 0..48 {
            let hhmm = format!("{:02}:{:02}", half_hours / 2, half_hours % 2 * 30);
            let (mut at, mut days) = (start, 0);
            while days < 366 {
                let next = Local.timestamp_millis_opt(next_after("daily", None, Some(&hhmm), &[], at).unwrap()).unwrap();
                assert!(next > at && (next - at) < Duration::hours(26), "{hhmm}: {at} then {next}");
                (at, days) = (next, days + 1);
            }
        }
    }
}
