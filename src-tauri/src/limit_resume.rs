//! A usage limit is a pause, not an end (0.23.0).
//!
//! When a chat's turn is refused because the plan's usage limit was reached,
//! the chat waits for the reset and then the app sends a short continue
//! message into it, so the model carries on from the work already in the chat
//! (the partial answer and tool results are kept by the turn loop) instead of
//! starting the turn again. The wait is a row in `limit_resumes` (migration
//! 067), so it survives a restart; this module's clock fires it.
//!
//! Cancelled by a new message in the chat (`run_send_entry`), Stop
//! (`cancel_chat`), deleting the chat (the foreign key) or the card's Cancel.
//! A continue that is refused again waits for the new reset, three times at
//! most.

use crate::commands::messages::{run_send_entry, EngineCtx, InputPart, StreamSink, TurnOverride};
use crate::commands::now_ts;
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Manager, State};

/// Continue messages sent for one wait before the app gives up.
pub const MAX_ATTEMPTS: i64 = 3;
/// Fired this long after the reset, so the provider has certainly let go.
const AFTER_RESET_MS: i64 = 60_000;
/// When the reset time is unknown (the limit was read from the error's words).
const UNKNOWN_RESET_MS: i64 = 30 * 60_000;

pub const CONTINUE_TEXT: &str = "Continue from where you stopped — the usage limit has reset.";

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct LimitResume {
    pub chat_id: String,
    pub zone_id: Option<String>,
    /// When the limit resets (ms). The continue goes out a minute later.
    pub resets_at: i64,
    /// Continue messages already sent for this wait.
    pub attempts: i64,
    pub created_at: i64,
}

const COLS: &str = "chat_id, zone_id, resets_at, attempts, created_at";

/// When the limit that refused a turn resets (ms), or `None` when the failure
/// was not a usage limit. `info` is the CLI's latest `rate_limit_info` (with
/// `seenAt`), if the turn ran on one: a recent `rejected` there is the limit,
/// with its reset. Otherwise the error's own words, as a fallback: one that
/// mentions a limit and a reset is a limit, reset unknown, so try in 30 min.
pub fn reset_of(error: &str, info: Option<&Value>, now: i64) -> Option<i64> {
    let fresh = |i: &&Value| i["seenAt"].as_i64().is_some_and(|t| now - t < 10 * 60_000);
    if let Some(i) = info.filter(fresh).filter(|i| i["status"] == "rejected") {
        let window = i["unifiedWindows"]
            .as_object()
            .into_iter()
            .flat_map(|w| w.values())
            .filter(|w| w["status"] == "rejected")
            .filter_map(|w| w["resetsAt"].as_i64())
            .max();
        return Some(i["resetsAt"].as_i64().or(window).map(|s| s * 1000).unwrap_or(now + UNKNOWN_RESET_MS));
    }
    let m = error.to_lowercase();
    (m.contains("limit") && m.contains("reset")).then_some(now + UNKNOWN_RESET_MS)
}

async fn app_setting(db: &SqlitePool, key: &str) -> Value {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .flatten();
    raw.and_then(|s| serde_json::from_str::<Value>(&s).ok()).map(|v| v[key].clone()).unwrap_or(Value::Null)
}

fn changed(app: &AppHandle, chat_id: &str) {
    let _ = app.emit("limit-resume-changed", json!({ "chatId": chat_id }));
}

pub async fn get(db: &SqlitePool, chat_id: &str) -> AppResult<Option<LimitResume>> {
    Ok(sqlx::query_as(&format!("SELECT {COLS} FROM limit_resumes WHERE chat_id = ?1"))
        .bind(chat_id)
        .fetch_optional(db)
        .await?)
}

pub async fn list(db: &SqlitePool) -> AppResult<Vec<LimitResume>> {
    Ok(sqlx::query_as(&format!("SELECT {COLS} FROM limit_resumes ORDER BY resets_at")).fetch_all(db).await?)
}

/// Remove the chat's wait, returning it: claimed by whoever removed it, so a
/// wait fires at most once.
async fn take(db: &SqlitePool, chat_id: &str) -> AppResult<Option<LimitResume>> {
    Ok(sqlx::query_as(&format!("DELETE FROM limit_resumes WHERE chat_id = ?1 RETURNING {COLS}"))
        .bind(chat_id)
        .fetch_optional(db)
        .await?)
}

/// Cancel the chat's wait, if it has one (a new message, Stop, the card's Cancel).
pub async fn cancel(db: &SqlitePool, app: &AppHandle, chat_id: &str) -> bool {
    let gone = take(db, chat_id).await.ok().flatten().is_some();
    if gone {
        changed(app, chat_id);
    }
    gone
}

/// Store the wait after the `attempt`-th continue was refused (0 = the user's
/// own turn), or `None` once [`MAX_ATTEMPTS`] continues have been refused.
pub async fn record(
    db: &SqlitePool,
    chat_id: &str,
    zone_id: Option<&str>,
    resets_at: i64,
    attempt: i64,
) -> AppResult<Option<LimitResume>> {
    if attempt >= MAX_ATTEMPTS {
        take(db, chat_id).await?;
        return Ok(None);
    }
    sqlx::query(
        "INSERT INTO limit_resumes (chat_id, zone_id, resets_at, attempts, created_at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(chat_id) DO UPDATE SET zone_id = ?2, resets_at = ?3, attempts = ?4",
    )
    .bind(chat_id)
    .bind(zone_id)
    .bind(resets_at)
    .bind(attempt)
    .bind(now_ts())
    .execute(db)
    .await?;
    get(db, chat_id).await
}

/// A primary turn failed: if on a usage limit, wait for the reset (setting
/// `autoResumeOnLimit`, on by default). `attempt` is the continue this turn
/// was (0 for any other turn).
pub async fn on_turn_error(
    ctx: &EngineCtx,
    sink: &StreamSink,
    chat_id: &str,
    zone_id: &str,
    base_url: &str,
    error: &str,
    attempt: i64,
) {
    let info = crate::llm::cli::Cli::from_base_url(base_url).and_then(crate::llm::cli::plan_usage_of);
    let Some(resets_at) = reset_of(error, info.as_ref(), now_ts()) else { return };
    if app_setting(&ctx.db, "autoResumeOnLimit").await.as_bool() == Some(false) {
        return;
    }
    let zone = (!zone_id.is_empty()).then_some(zone_id);
    match record(&ctx.db, chat_id, zone, resets_at, attempt).await {
        Ok(Some(_)) => {
            crate::events::record(
                &ctx.db,
                chat_id,
                None,
                None,
                "limit_wait",
                "Usage limit reached: the chat continues when it resets",
                Some(json!({ "resetsAt": resets_at, "attempt": attempt, "error": error })),
            )
            .await;
        }
        Ok(None) => {
            let msg = format!(
                "Still at the usage limit after {MAX_ATTEMPTS} continue messages, so MultiZone stopped waiting. Send a message to carry on."
            );
            crate::events::record(&ctx.db, chat_id, None, None, "limit_gave_up", msg.clone(), None).await;
            sink.emit(chat_id, crate::commands::messages::StreamPayload::Error { message: msg });
        }
        Err(e) => tracing::warn!("could not store the usage-limit wait for {chat_id}: {e}"),
    }
    changed(sink.app(), chat_id);
}

/// Send the continue message now (the clock, or Run now).
pub async fn fire(app: &AppHandle, chat_id: &str) -> AppResult<()> {
    let state = app.state::<AppState>();
    let ctx = EngineCtx::from_state(&state);
    let row = take(&ctx.db, chat_id).await?.ok_or_else(|| AppError::NotFound("no usage-limit wait for this chat".into()))?;
    changed(app, chat_id);
    let attempt = row.attempts + 1;
    crate::events::record(
        &ctx.db,
        chat_id,
        None,
        None,
        "limit_resume",
        format!("Sent a continue message after the usage limit (try {attempt} of {MAX_ATTEMPTS})"),
        None,
    )
    .await;
    let parts = vec![
        InputPart::HiddenText {
            text: "This message was sent by MultiZone, not typed by the user: your previous answer stopped at \
                   the plan's usage limit, which has now reset. Carry on from where you stopped; do not redo \
                   steps that already succeeded."
                .into(),
        },
        InputPart::Text { text: CONTINUE_TEXT.into() },
    ];
    let sink = StreamSink::tauri(app.clone());
    // Nobody may be at the window at the reset: approvals keep their limit.
    let ov = TurnOverride { unattended: true, limit_attempt: attempt, ..Default::default() };
    run_send_entry(&ctx, &sink, chat_id, parts, ov).await
}

/// The waits due now.
async fn due(db: &SqlitePool, now: i64) -> AppResult<Vec<String>> {
    Ok(sqlx::query_scalar("SELECT chat_id FROM limit_resumes WHERE resets_at + ?1 <= ?2")
        .bind(AFTER_RESET_MS)
        .bind(now)
        .fetch_all(db)
        .await?)
}

/// Start the clock. One task for the life of the app; a wait set before a
/// restart fires after it (at once, if its time has passed).
pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            let db = app.state::<AppState>().db.clone();
            for chat_id in due(&db, now_ts()).await.unwrap_or_default() {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = fire(&app, &chat_id).await {
                        tracing::warn!("continue after the usage limit failed for {chat_id}: {e}");
                    }
                });
            }
            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
        }
    });
}

/// Why scheduled runs should wait now, if they should: the weekly plan use is
/// at or above `planUsagePauseAt` (percent, off when unset). A report whose
/// week has since reset no longer counts.
pub async fn plan_pause(db: &SqlitePool) -> Option<String> {
    let at = app_setting(db, "planUsagePauseAt").await.as_f64()?;
    pause_reason(at, &crate::llm::cli::plan_usage(), now_ts())
}

fn pause_reason(at: f64, usage: &Value, now: i64) -> Option<String> {
    // shortcut: any CLI's weekly use pauses every scheduled run, whatever its zone; fine while Claude Code is the only plan reporting.
    let pct = usage
        .as_object()?
        .values()
        .map(|i| &i["unifiedWindows"]["seven_day"])
        .filter(|w| w["resetsAt"].as_i64().is_some_and(|r| r * 1000 > now))
        .filter_map(|w| w["utilization"].as_f64())
        .map(|u| u * 100.0)
        .fold(None, |a: Option<f64>, u| Some(a.map_or(u, |a| a.max(u))))?;
    (pct >= at).then(|| format!("Waiting: the plan's weekly use is {pct:.0}%, at or above the {at:.0}% set to pause at."))
}

// ---- Window and API ----

#[tauri::command]
pub async fn get_limit_resume(state: State<'_, AppState>, chat_id: String) -> AppResult<Option<LimitResume>> {
    get(&state.db, &chat_id).await
}

#[tauri::command]
pub async fn list_limit_resumes(state: State<'_, AppState>) -> AppResult<Vec<LimitResume>> {
    list(&state.db).await
}

#[tauri::command]
pub async fn cancel_limit_resume(app: AppHandle, state: State<'_, AppState>, chat_id: String) -> AppResult<()> {
    cancel(&state.db, &app, &chat_id).await;
    Ok(())
}

/// Send the continue now instead of at the reset. Returns once it has started.
#[tauri::command]
pub async fn run_limit_resume_now(app: AppHandle, state: State<'_, AppState>, chat_id: String) -> AppResult<()> {
    get(&state.db, &chat_id).await?.ok_or_else(|| AppError::NotFound("no usage-limit wait for this chat".into()))?;
    tauri::async_runtime::spawn(async move {
        if let Err(e) = fire(&app, &chat_id).await {
            tracing::warn!("continue after the usage limit failed for {chat_id}: {e}");
        }
    });
    Ok(())
}

/// The latest plan usage each CLI reported: `{claude: rate_limit_info + seenAt}`.
#[tauri::command]
pub fn plan_usage() -> Value {
    crate::llm::cli::plan_usage()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_796_180_000_000;

    #[test]
    fn a_rejected_event_is_the_limit_with_its_reset() {
        let info = json!({"status":"rejected","resetsAt":1796183400,"seenAt":NOW - 1000});
        assert_eq!(reset_of("anything", Some(&info), NOW), Some(1_796_183_400_000));
        // Missing top-level reset: the rejected window's.
        let info = json!({"status":"rejected","seenAt":NOW,"unifiedWindows":{
            "five_hour":{"status":"allowed","resetsAt":1},"seven_day":{"status":"rejected","resetsAt":1796324400}}});
        assert_eq!(reset_of("x", Some(&info), NOW), Some(1_796_324_400_000));
        // No reset anywhere: still a limit, try in 30 minutes.
        let info = json!({"status":"rejected","seenAt":NOW});
        assert_eq!(reset_of("x", Some(&info), NOW), Some(NOW + UNKNOWN_RESET_MS));
    }

    #[test]
    fn allowed_or_stale_events_are_not_a_limit() {
        for status in ["allowed", "allowed_warning"] {
            let info = json!({"status":status,"resetsAt":1796183400,"seenAt":NOW});
            assert_eq!(reset_of("Not logged in", Some(&info), NOW), None, "{status}");
        }
        let old = json!({"status":"rejected","resetsAt":1796183400,"seenAt":NOW - 3_600_000});
        assert_eq!(reset_of("Not logged in", Some(&old), NOW), None);
        assert_eq!(reset_of("Not logged in", None, NOW), None);
    }

    #[test]
    fn the_words_are_the_fallback() {
        let e = "The connection to Claude dropped part-way through its answer (You've hit your limit · resets 9pm).";
        assert_eq!(reset_of(e, None, NOW), Some(NOW + UNKNOWN_RESET_MS));
        assert_eq!(reset_of("chat/completions 429 Too Many Requests: rate limit", None, NOW), None);
    }

    #[test]
    fn weekly_use_pauses_scheduled_runs_until_its_week_resets() {
        let week = |u: f64, r: i64| json!({"claude":{"unifiedWindows":{"seven_day":{"utilization":u,"resetsAt":r}}}});
        let later = NOW / 1000 + 3600;
        assert!(pause_reason(90.0, &week(0.93, later), NOW).unwrap().contains("93%"));
        assert_eq!(pause_reason(90.0, &week(0.5, later), NOW), None);
        assert_eq!(pause_reason(90.0, &week(0.93, NOW / 1000 - 1), NOW), None, "that week is over");
        assert_eq!(pause_reason(90.0, &json!({}), NOW), None);
    }

    async fn db() -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::query("PRAGMA foreign_keys = ON").execute(&db).await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        db
    }

    #[tokio::test]
    async fn a_wait_is_kept_rescheduled_and_capped() {
        let db = db().await;
        let w = record(&db, "c", Some("z"), NOW, 0).await.unwrap().unwrap();
        assert_eq!((w.resets_at, w.attempts, w.zone_id.as_deref()), (NOW, 0, Some("z")));
        assert!(due(&db, NOW).await.unwrap().is_empty(), "not before the minute after the reset");
        assert_eq!(due(&db, NOW + AFTER_RESET_MS).await.unwrap(), vec!["c".to_string()]);
        // Fired (taken), refused again: waits for the new reset.
        assert!(take(&db, "c").await.unwrap().is_some());
        assert!(take(&db, "c").await.unwrap().is_none(), "fires once");
        let w = record(&db, "c", Some("z"), NOW + 5, 1).await.unwrap().unwrap();
        assert_eq!((w.resets_at, w.attempts), (NOW + 5, 1));
        record(&db, "c", Some("z"), NOW + 6, 2).await.unwrap().unwrap();
        // The third continue refused: give up, nothing left waiting.
        assert_eq!(record(&db, "c", Some("z"), NOW + 7, MAX_ATTEMPTS).await.unwrap(), None);
        assert!(list(&db).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn deleting_the_chat_drops_its_wait() {
        let db = db().await;
        record(&db, "c", None, NOW, 0).await.unwrap();
        sqlx::query("PRAGMA trusted_schema=ON").execute(&db).await.unwrap();
        sqlx::query("DELETE FROM chats WHERE id = 'c'").execute(&db).await.unwrap();
        assert!(get(&db, "c").await.unwrap().is_none());
    }
}
