//! Scheduled runs (0.18): prompts sent on a clock.
//!
//! Since migration 550 a schedule is an automation (`crate::triggers`, kind `schedule`) with `as_schedule` set, which that
//! module's clock fires: docs/designs/one-automations.md. This is what is a schedule's own: its shape for /api/schedules,
//! the `schedule_run` tool and the settings page, read through the view `scheduled_runs`, and the arithmetic of the clock.
//!
//! A run that came due while the app was closed fires once at the next start,
//! not once per missed occurrence: an inbox sweep that missed three noons
//! wants one sweep, not three.

use crate::commands::now_ts;
use crate::error::{AppError, AppResult};
use chrono::{DateTime, Datelike, Duration, Local, NaiveDateTime, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::SqlitePool;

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
    /// The automation whose daily cap what it spends counts towards: {id, name, dailyCapUsd, spentTodayUsd, unpriced}.
    #[sqlx(skip)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counts_towards: Option<serde_json::Value>,
    pub created_at: i64,
    pub updated_at: i64,
}

pub(crate) const COLS: &str = "id, name, prompt, target, chat_id, zone_id, project_id, watch_chat_id, repeat, \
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
    /// The chat of the agent that makes it; a new one is then held to the daily cap of the automation that chat works for.
    pub created_by_chat_id: Option<String>,
}

fn parse_time(s: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(s.trim(), "%H:%M").ok()
}

/// A wall-clock time on this computer. None only for one no calendar has.
pub(crate) fn at_local(at: NaiveDateTime) -> Option<DateTime<Local>> {
    at_in(&Local, at)
}

fn at_in<Z: TimeZone>(zone: &Z, at: NaiveDateTime) -> Option<DateTime<Z>> {
    // `earliest` resolves the hour a DST change repeats; a time in the hour it
    // skips runs an hour later, as a clock on the wall would have it, not a day later.
    zone.from_local_datetime(&at).earliest().or_else(|| zone.from_local_datetime(&(at + Duration::hours(1))).earliest())
}

/// The next firing strictly after `after`, or `None` when the schedule has no
/// more (a `once`, or a malformed row). Pure apart from the local timezone.
pub fn next_after<Z: TimeZone>(
    repeat: &str,
    interval_minutes: Option<i64>,
    time_of_day: Option<&str>,
    weekdays: &[u32],
    after: DateTime<Z>,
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
                at_in(&after.timezone(), date.and_time(time)).filter(|t| day_ok && *t > after).map(|t| t.timestamp_millis())
            })
        }
        _ => None,
    }
}

/// Validate a request and write it. Returns the stored row.
pub async fn upsert(db: &SqlitePool, input: ScheduleInput) -> AppResult<ScheduledRun> {
    // A run into a chat is answered by that chat, whatever zone it names.
    crate::commands::zones::none_of_a_chat(db, input.zone_id.as_deref().filter(|_| input.target.as_deref() != Some("chat")).as_slice()).await?;
    let made_by = match &input.created_by_chat_id {
        Some(chat) => crate::triggers::works_for(db, chat).await?,
        None => None,
    };
    let id = upsert_in(&mut *db.acquire().await?, input, made_by).await?;
    get(db, &id).await?.ok_or_else(|| AppError::NotFound(format!("scheduled run {id}")))
}

/// [`upsert`]'s write, for a caller saving it with other rows in one transaction; its id. A caller naming a zone or a
/// creating chat goes through [`upsert`], which checks them.
pub async fn upsert_in(db: &mut sqlx::SqliteConnection, input: ScheduleInput, made_by: Option<String>) -> AppResult<String> {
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
                return Err(bad(&crate::triggers::passed_words(at)));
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
            .fetch_optional(&mut *db)
            .await?;
        if found.is_none() {
            return Err(bad(&format!("There is no {what} {id}.")));
        }
    }
    let name = if name.is_empty() { crate::util::names::cut(&prompt, 40).to_string() } else { name };
    let id = crate::commands::id_or_new(input.id.clone());
    let run_at = input.run_at.filter(|_| matches!(repeat.as_str(), "once" | "interval"));
    // A null takes the key out: what else its settings hold (`waitForPlan`) stays.
    let clock = json!({ "repeat": repeat, "intervalMinutes": input.interval_minutes, "timeOfDay": input.time_of_day, "weekdays": Some(&weekdays).filter(|w| !w.is_empty()), "runAt": run_at });
    // Only what a schedule has: steps, a cap or retries it was given as an automation stay.
    let saved = sqlx::query(
        "INSERT INTO triggers (id, name, kind, prompt, chat_id, zone_id, project_id, watch_chat_id, config, state, enabled, created_by_chat_id,
            created_at, updated_at, max_per_hour, as_schedule, made_by)
         VALUES (?1, ?2, 'schedule', ?3, ?4, ?5, ?6, ?7, json_patch('{\"waitForPlan\":true}', ?8), json_object('nextRunAt', ?9), ?10, ?11, ?12, ?12, 1000, 1, ?13)
         ON CONFLICT(id) DO UPDATE SET
            name = excluded.name, prompt = excluded.prompt, chat_id = excluded.chat_id, zone_id = excluded.zone_id,
            project_id = excluded.project_id, watch_chat_id = excluded.watch_chat_id, config = json_patch(triggers.config, ?8),
            state = json_set(triggers.state, '$.nextRunAt', ?9), enabled = excluded.enabled, notice = NULL, last_error = NULL,
            updated_at = MAX(excluded.updated_at, triggers.updated_at + 1)
            WHERE triggers.as_schedule = 1",
    )
    .bind(&id)
    .bind(&name)
    .bind(&prompt)
    .bind(if target == "chat" { input.chat_id.clone() } else { None })
    .bind(&input.zone_id)
    .bind(&input.project_id)
    .bind(&input.watch_chat_id)
    .bind(clock.to_string())
    .bind(next)
    .bind(input.enabled.unwrap_or(true))
    .bind(&input.created_by_chat_id)
    .bind(now_ts())
    .bind(made_by)
    .execute(db)
    .await?;
    if saved.rows_affected() == 0 {
        return Err(AppError::Conflict(format!("{id} is an automation, not a scheduled run. Nothing was saved.")));
    }
    Ok(id)
}

pub async fn get(db: &SqlitePool, id: &str) -> AppResult<Option<ScheduledRun>> {
    let mut run: Option<ScheduledRun> = sqlx::query_as(&format!("SELECT {COLS} FROM scheduled_runs WHERE id = ?1")).bind(id).fetch_optional(db).await?;
    if let Some(r) = &mut run {
        r.counts_towards = crate::triggers::counts_towards(db, id).await;
        r.last_error = crate::chat_lock::results::shown(db, r.last_chat_id.as_deref(), r.last_error.take()).await;
    }
    Ok(run)
}

pub async fn list(db: &SqlitePool) -> AppResult<Vec<ScheduledRun>> {
    let mut runs: Vec<ScheduledRun> = sqlx::query_as(&format!(
        "SELECT {COLS} FROM scheduled_runs ORDER BY enabled DESC, next_run_at IS NULL, next_run_at, name"
    ))
    .fetch_all(db)
    .await?;
    for r in &mut runs {
        r.counts_towards = crate::triggers::counts_towards(db, &r.id).await;
        r.last_error = crate::chat_lock::results::shown(db, r.last_chat_id.as_deref(), r.last_error.take()).await;
    }
    Ok(runs)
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
    // Its history goes with it. A run of it that is going ends as it would have: it may be the one that asked for this.
    crate::triggers::book_all(db, id).await?;
    let r = sqlx::query("DELETE FROM triggers WHERE id = ?1 AND as_schedule = 1").bind(id).execute(db).await?;
    Ok(r.rows_affected() > 0)
}

/// Turn a run on, to fire first at `next`, or off: a goal's check-ins, as it goes on and pauses.
pub async fn set_clock(db: &SqlitePool, id: &str, next: Option<i64>) -> AppResult<()> {
    sqlx::query("UPDATE triggers SET enabled = ?2 IS NOT NULL, state = json_set(state, '$.nextRunAt', ?2) WHERE id = ?1 AND as_schedule = 1").bind(id).bind(next).execute(db).await?;
    Ok(())
}

/// A run that was going when the app closed for the update that brought migration 550 says so, as a failed one does. One cut
/// off since is a run of its own (`triggers::close_cut_off`).
pub async fn note_cut_off(db: &SqlitePool) -> AppResult<()> {
    let rows: Vec<(String, String, Option<i64>)> = sqlx::query_as(
        "SELECT r.id, r.chat_id, r.finished_at FROM trigger_runs r JOIN triggers t ON t.id = r.trigger_id
          WHERE r.source = 'it was its last run before schedules became automations' AND r.chat_id IS NOT NULL AND t.chat_id IS NULL
            AND NOT EXISTS (SELECT 1 FROM trigger_runs n WHERE n.trigger_id = t.id AND n.fired_at > r.fired_at)",
    )
    .fetch_all(db)
    .await?;
    for (id, chat, last) in rows {
        if let Some(i) = crate::commands::messages::resume::interrupted_turn(db, &chat).await.filter(|i| i.reason == "crash" && i.at > last.unwrap_or(0)) {
            sqlx::query("UPDATE trigger_runs SET finished_at = ?1, status = 'failed', error = ?2, steps_log = json_set(steps_log, '$[0].status', 'failed', '$[0].error', ?2) WHERE id = ?3")
                .bind(i.at).bind(crate::triggers::CUT_OFF).bind(&id).execute(db).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_switched_off_run_has_no_next_run_but_keeps_its_one_time() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for (id, repeat, at, on) in [("d", "daily", 500, false), ("o", "once", 700, false), ("on", "daily", 900, true)] {
            let run = ScheduleInput { id: Some(id.into()), prompt: "p".into(), repeat: Some(repeat.into()), run_at: Some(700), time_of_day: Some("09:00".into()), enabled: Some(false), ..Default::default() };
            upsert(&db, run).await.unwrap();
            sqlx::query("UPDATE triggers SET enabled = ?1, state = json_object('nextRunAt', ?2) WHERE id = ?3").bind(on).bind(at).bind(id).execute(&db).await.unwrap();
        }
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

    /// A year of a daily run in each zone: one a day, on the nights 02:30 doesn't exist or comes twice too.
    #[test]
    fn a_daily_run_comes_once_a_day_through_every_clock_change() {
        use chrono_tz::{America, Asia, Europe, Pacific};
        // The clocks change on a Sunday: a weekly run on Sundays, one a week. 2028-01-02 is one.
        for zone in [Pacific::Auckland, Europe::London] {
            for hhmm in ["01:30", "02:30"] {
                let mut at = zone.with_ymd_and_hms(2028, 1, 1, 12, 0, 0).unwrap();
                for sunday in chrono::NaiveDate::from_ymd_opt(2028, 1, 2).unwrap().iter_weeks().take(53) {
                    at = zone.timestamp_millis_opt(next_after("weekly", None, Some(hhmm), &[0], at).unwrap()).unwrap();
                    assert_eq!(at.date_naive(), sunday, "{zone} {hhmm}");
                }
            }
        }
        for zone in [Pacific::Auckland, America::New_York, Asia::Kolkata, Pacific::Apia, chrono_tz::UTC, America::Santiago] {
            for hhmm in ["00:00", "00:30", "02:30", "23:30"] {
                let mut at = zone.with_ymd_and_hms(2027, 12, 31, 23, 59, 0).unwrap();
                // 2028 is a leap year: 29 February is one of its 366 days.
                for day in chrono::NaiveDate::from_ymd_opt(2028, 1, 1).unwrap().iter_days().take(366) {
                    let ms = next_after("daily", None, Some(hhmm), &[], at).unwrap();
                    at = zone.timestamp_millis_opt(ms).unwrap();
                    assert_eq!(at.date_naive(), day, "{zone} {hhmm}");
                }
            }
        }
        // Forward: 02:30 isn't there, so 03:30. Back: the first 02:30, and not the second.
        let z = Pacific::Auckland;
        let next = |y, m, d, h| z.timestamp_millis_opt(next_after("daily", None, Some("02:30"), &[], z.with_ymd_and_hms(y, m, d, h, 0, 0).unwrap()).unwrap()).unwrap().naive_local().to_string();
        assert_eq!(next(2026, 9, 27, 0), "2026-09-27 03:30:00");
        let first = next_after("daily", None, Some("02:30"), &[], z.with_ymd_and_hms(2026, 4, 5, 0, 0, 0).unwrap()).unwrap();
        let again = next_after("daily", None, Some("02:30"), &[], z.timestamp_millis_opt(first + 1).unwrap()).unwrap();
        assert_eq!(again - first, 25 * 3_600_000);
    }

}
