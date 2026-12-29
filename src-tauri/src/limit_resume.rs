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

use crate::commands::messages::{run_send_entry, stopped_since, stops_so_far, EngineCtx, InputPart, StreamSink, TurnOverride};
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

/// The floor under a reset the provider states in words or `Retry-After`: nothing it says brings a try sooner.
pub const MIN_STATED_MS: i64 = 5 * 60_000;
const MAX_STATED_MS: i64 = 8 * 24 * 3_600_000;

/// What the app sends into the chat. It says nothing about the limit: nobody knows it has lifted.
pub const CONTINUE_TEXT: &str = "Continue from where you stopped.";
/// What it sent until 0.23.15, which may still be queued.
const OLD_CONTINUE_TEXT: &str = "Continue from where you stopped — the usage limit has reset.";

pub fn is_continue(text: &str) -> bool {
    text == CONTINUE_TEXT || text == OLD_CONTINUE_TEXT
}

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
    /// The refused turn was asked for by an agent, so Stop of a chat above ends the wait.
    #[serde(skip)]
    pub for_lead: bool,
    /// The automation run it worked for.
    #[serde(skip)]
    pub run_id: Option<String>,
}

const COLS: &str = "chat_id, zone_id, resets_at, attempts, created_at, for_lead, run_id";

/// When the limit that refused a turn resets (ms), or `None` when the failure
/// was not a usage limit. `info` is the CLI's latest `rate_limit_info` (with
/// `seenAt`), if the turn ran on one: a recent `rejected` there is the limit,
/// with its reset. Otherwise the error's own words, as a fallback: one that
/// mentions a limit and a reset (or a wait of more than [`MIN_STATED_MS`]) is a
/// limit, lifting when [`stated_reset`] reads it, else try in 30 min.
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
        return Some(
            i["resetsAt"]
                .as_i64()
                .or(window)
                .map(|s| s * 1000)
                .unwrap_or_else(|| stated_reset(&error.to_lowercase(), now).unwrap_or(now + UNKNOWN_RESET_MS)),
        );
    }
    let m = error.to_lowercase();
    if !m.contains("limit") {
        return None;
    }
    let stated = stated_reset(&m, now);
    (m.contains("reset") || stated.is_some_and(|t| t - now > MIN_STATED_MS)).then(|| stated.unwrap_or(now + UNKNOWN_RESET_MS))
}

/// When the provider's own words (lowercased) say the limit lifts (ms): "try again in 2h13m", "resets at 5pm", an
/// RFC 3339 time. A time without a zone is this computer's. `None`: not said, in a zone not read here, past, or
/// more than 8 days off. Never sooner than [`MIN_STATED_MS`] from now.
fn stated_reset(m: &str, now: i64) -> Option<i64> {
    let after = |leads: &[&str], read: &dyn Fn(&str) -> Option<i64>| leads.iter().find_map(|l| m.match_indices(l).find_map(|(i, _)| read(m[i + l.len()..].trim_start())));
    let t = after(&["try again in", "retry in", "retry after", "resets in", "reset in"], &|r| stated_length(r).map(|d| now.saturating_add(d)))
        .or_else(|| after(&["resets at", "reset at", "try again at", "resets", "reset"], &|r| stated_time(r, now)))?;
    (t >= now && t - now <= MAX_STATED_MS).then(|| t.max(now + MIN_STATED_MS))
}

/// "2h13m", "2 hours and 5 minutes", "90s", in ms. A number with no unit is not a length.
pub(crate) fn stated_length(mut r: &str) -> Option<i64> {
    let mut total = None;
    loop {
        let digits = r.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(r.len());
        let Ok(n) = r[..digits].parse::<f64>() else { break };
        let rest = r[digits..].trim_start();
        let word = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len());
        let unit = match &rest[..word] {
            "d" | "day" | "days" => 86_400_000.0,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3_600_000.0,
            "m" | "min" | "mins" | "minute" | "minutes" => 60_000.0,
            "s" | "sec" | "secs" | "second" | "seconds" => 1000.0,
            "ms" => 1.0,
            _ => break,
        };
        total = Some(total.unwrap_or(0i64).saturating_add((n * unit) as i64));
        r = rest[word..].trim_start_matches([' ', ',']);
        r = r.strip_prefix("and ").unwrap_or(r);
    }
    total
}

/// "5pm", "5:30 p.m.", "17:00 utc" (the next one there is), or an RFC 3339 time, in ms.
fn stated_time(r: &str, now: i64) -> Option<i64> {
    use chrono::{DateTime, Local, TimeZone, Utc};
    let token = r.split_whitespace().next()?.trim_end_matches(['.', ',', ';', ')', '"', '}']);
    if let Ok(t) = DateTime::parse_from_rfc3339(token) {
        return Some(t.timestamp_millis());
    }
    let digits = |s: &str| s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    let n = digits(r);
    let mut hour: u32 = r.get(..n).filter(|h| h.len() <= 2)?.parse().ok()?;
    let (mut rest, mut minute, mut colon) = (&r[n..], 0u32, false);
    if let Some(mm) = rest.strip_prefix(':') {
        minute = mm.get(..2).filter(|_| digits(mm) == 2)?.parse().ok()?;
        (rest, colon) = (&mm[2..], true);
    }
    rest = rest.trim_start();
    let half = [("a.m.", 0), ("p.m.", 12), ("am", 0), ("pm", 12)].iter().find_map(|(w, add)| Some((rest.strip_prefix(w)?, *add)));
    match half {
        Some((after, add)) if (1..=12).contains(&hour) => (rest, hour) = (after.trim_start(), hour % 12 + add),
        None if colon => {}
        _ => return None,
    }
    let word = rest.split(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or_default();
    let utc = matches!(word, "utc" | "gmt" | "z") && !rest[word.len()..].starts_with(['+', '-']);
    // Another zone's clock can't be read without its rules, so it is left to the guess.
    const ZONES: [&str; 20] = ["aest", "aedt", "awst", "sgt", "pt", "pst", "pdt", "et", "est", "edt", "ct", "cst", "cdt", "bst", "cet", "cest", "ist", "jst", "nzst", "nzdt"];
    if !utc && (rest.starts_with(['(', '+', '-']) || rest[word.len()..].starts_with(['/', '_']) || ZONES.contains(&word) || matches!(word, "utc" | "gmt")) {
        return None;
    }
    fn next<Z: TimeZone>(zone: Z, now: i64, hour: u32, minute: u32) -> Option<i64> {
        let day = zone.timestamp_millis_opt(now).single()?.date_naive();
        let on = |d: chrono::NaiveDate| Some(zone.from_local_datetime(&d.and_hms_opt(hour, minute, 0)?).earliest()?.timestamp_millis());
        let today = on(day)?;
        // Just gone by is the reset that has happened, not tomorrow's.
        match today {
            t if t > now => Some(t),
            t if now - t < 10 * 60_000 => None,
            _ => on(day.succ_opt()?),
        }
    }
    if utc { next(Utc, now, hour, minute) } else { next(Local, now, hour, minute) }
}

/// When to carry on a chat whose fallback was refused too: at the first of the two resets, so whichever zone is free
/// first takes it (the main one's probe, due at its own, brings it back). `own`: what the main zone alone would say; its plan
/// being used up doesn't make another failure of the fallback a limit.
/// `last`: this is the last try, which a `guess` at the fallback's reset may not use up while the main zone's is known.
fn soonest(fallback: Option<i64>, main: Option<i64>, own: Option<i64>, guess: i64, last: bool) -> Option<i64> {
    let main = main.or(own.filter(|t| *t != guess));
    fallback.map(|t| main.map_or(t, |m| if last && t == guess { m } else { m.min(t) }))
}

/// Until when a zone that failed over on a usage limit stands down (ms), its fallback answering meanwhile; `None` for any
/// other failure. A provider answers its probe while the plan still refuses, and a CLI's reads only the plan report: asked
/// at once, the zone went straight back into the limit and its fallback never had a turn.
pub fn stand_down(base_url: &str, error: &str, now: i64) -> Option<i64> {
    let info = crate::llm::cli::Cli::from_base_url(base_url).and_then(crate::llm::cli::plan_usage_of);
    reset_of(error, info.as_ref(), now)
}

/// When a CLI's plan limit lifts (ms), if its latest report says it is
/// refusing now: the fallback probe's answer for a CLI zone. Unlike
/// [`reset_of`] a report of any age counts, since a zone standing down sends
/// no turns to refresh it; the reset passing is what ends it.
pub fn limited_until(info: Option<&Value>, now: i64) -> Option<i64> {
    let i = info.filter(|i| i["status"] == "rejected")?;
    let windows = i["unifiedWindows"]
        .as_object()
        .into_iter()
        .flat_map(|w| w.values());
    let reset = windows
        .filter(|w| w["status"] == "rejected")
        .filter_map(|w| w["resetsAt"].as_i64())
        .chain(i["resetsAt"].as_i64())
        .max()?
        * 1000;
    (reset > now).then_some(reset)
}

/// The zone and the fallback that should take over a turn the zone's usage
/// limit refused, if it names one that loads and is not already standing in
/// for it (then the fallback is what was refused, and the chat waits).
async fn fallback_for(
    db: &SqlitePool,
    zone_id: &str,
) -> Option<(crate::db::models::Zone, crate::db::models::Zone)> {
    if crate::fallback::standing_in(zone_id).is_some() {
        return None;
    }
    let (zone, _) = crate::commands::messages::load_zone_and_provider(db, zone_id)
        .await
        .ok()?;
    let fid = zone.fallback_zone_id.clone().filter(|f| f != zone_id)?;
    let (fz, _) = crate::commands::messages::load_zone_and_provider(db, &fid)
        .await
        .ok()?;
    Some((zone, fz))
}

pub(crate) async fn app_setting(db: &SqlitePool, key: &str) -> Value {
    let raw: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
            .fetch_optional(db)
            .await
            .ok()
            .flatten()
            .flatten();
    raw.and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .map(|v| v[key].clone())
        .unwrap_or(Value::Null)
}

/// The window re-reads the chat's turn state (`chat_turn_state`) on this.
pub fn changed(app: &AppHandle, chat_id: &str) {
    let _ = app.emit("turn-state-changed", json!({ "chatId": chat_id }));
}

pub async fn get(db: &SqlitePool, chat_id: &str) -> AppResult<Option<LimitResume>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {COLS} FROM limit_resumes WHERE chat_id = ?1"
    ))
    .bind(chat_id)
    .fetch_optional(db)
    .await?)
}

pub async fn list(db: &SqlitePool) -> AppResult<Vec<LimitResume>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {COLS} FROM limit_resumes ORDER BY resets_at"
    ))
    .fetch_all(db)
    .await?)
}

/// The chat's continue is being sent: one at a time. The clock and Run now, or Run now on two devices, each sent one, and
/// the chat answered both.
struct Firing(String);

static FIRING: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

impl Firing {
    fn start(chat_id: &str) -> Option<Self> {
        let mut now = FIRING.lock().unwrap();
        if now.iter().any(|c| c == chat_id) {
            return None;
        }
        now.push(chat_id.into());
        Some(Self(chat_id.into()))
    }
}

impl Drop for Firing {
    fn drop(&mut self) {
        FIRING.lock().unwrap().retain(|c| *c != self.0);
    }
}

/// Claim a continue about to be sent and put the wait's next try half an hour off, so nothing else sends one meanwhile
/// (the user's own press leaves a reset still to come as it is: that is when to try again if it can't be sent).
/// The wait itself stays until the message is saved (`sent`): a quit or an error before then loses nothing. The clock's
/// send counts as a try; the user's own press (`by_user`) does not. `None`: no wait, or all its tries are used.
async fn claim(db: &SqlitePool, chat_id: &str, now: i64, by_user: bool) -> AppResult<Option<LimitResume>> {
    Ok(sqlx::query_as(&format!(
        "UPDATE limit_resumes SET attempts = attempts + 1 - ?4, resets_at = CASE WHEN ?4 AND resets_at > ?5 THEN resets_at ELSE ?2 END
          WHERE chat_id = ?1 AND (?4 OR attempts < ?3) RETURNING {COLS}"
    ))
    .bind(chat_id)
    .bind(now + UNKNOWN_RESET_MS)
    .bind(MAX_ATTEMPTS)
    .bind(by_user)
    .bind(now)
    .fetch_optional(db)
    .await?)
}

/// The continue message is saved (or queued): its wait is over.
pub async fn sent(db: &mut sqlx::SqliteConnection, chat_id: &str) -> AppResult<()> {
    sqlx::query("DELETE FROM limit_resumes WHERE chat_id = ?1").bind(chat_id).execute(db).await?;
    Ok(())
}

/// Remove the chat's wait, returning it.
async fn take(db: &SqlitePool, chat_id: &str) -> AppResult<Option<LimitResume>> {
    Ok(sqlx::query_as(&format!(
        "DELETE FROM limit_resumes WHERE chat_id = ?1 RETURNING {COLS}"
    ))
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

/// Stop of a chat ends the waits of the helpers working for it, at every depth, and returns their ids. One whose wait is
/// for a turn of the user's own (`for_lead` 0) keeps it.
pub async fn end_helpers_waits(db: &SqlitePool, chat_id: &str) -> AppResult<Vec<String>> {
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE d(id) AS (
            SELECT ?1
            UNION
            SELECT c.id FROM chats c JOIN d ON c.parent_chat_id = d.id WHERE c.initiated_by_zone_id IS NOT NULL
         ) DELETE FROM limit_resumes WHERE for_lead AND chat_id != ?1 AND chat_id IN (SELECT id FROM d) RETURNING chat_id",
    )
    .bind(chat_id)
    .fetch_all(db)
    .await?)
}

/// Store the wait after the `attempt`-th continue was refused (0 = the user's
/// own turn), or `None` once [`MAX_ATTEMPTS`] continues have been refused.
pub async fn record(
    db: &SqlitePool,
    chat_id: &str,
    zone_id: Option<&str>,
    resets_at: i64,
    attempt: i64,
    for_lead: bool,
) -> AppResult<Option<LimitResume>> {
    if attempt >= MAX_ATTEMPTS {
        take(db, chat_id).await?;
        return Ok(None);
    }
    sqlx::query(
        "INSERT INTO limit_resumes (chat_id, zone_id, resets_at, attempts, created_at, for_lead, run_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(chat_id) DO UPDATE SET zone_id = ?2, resets_at = ?3, attempts = ?4, for_lead = ?6, run_id = ?7",
    )
    .bind(chat_id)
    .bind(zone_id)
    .bind(resets_at)
    .bind(attempt)
    .bind(now_ts())
    .bind(for_lead)
    .bind(crate::triggers::run_spending_in(db, chat_id).await)
    .execute(db)
    .await?;
    get(db, chat_id).await
}

/// A primary turn failed: if on a usage limit, wait for the reset (setting
/// `autoResumeOnLimit`, on by default). `attempt` is the continue this turn
/// was (0 for any other turn). `(zone_id, base_url)`: the chat's zone and its provider; `by`: the ones that refused, which
/// are its fallback's when that was answering. `for_lead`: an agent asked for it. `goal_turn`: one a goal runs, which waits and goes on by itself (`goal_wait`).
pub async fn on_turn_error(
    ctx: &EngineCtx,
    sink: &StreamSink,
    chat_id: &str,
    (zone_id, base_url): (&str, &str),
    by: (&str, &str),
    error: &str,
    attempt: i64,
    goal_turn: bool,
    for_lead: bool,
) {
    let stops = stops_so_far();
    let now = now_ts();
    let info = |url: &str| crate::llm::cli::Cli::from_base_url(url).and_then(crate::llm::cli::plan_usage_of);
    let own = reset_of(error, info(base_url).as_ref(), now);
    // Already on its fallback: that one refused, so its reset counts, or the chat's own zone's if that comes first.
    let main_refused = by.0 == zone_id;
    let refused = if main_refused {
        own
    } else {
        let (_, first) = crate::fallback::answering(zone_id, now);
        soonest(reset_of(error, info(by.1).as_ref(), now), first, own, now + UNKNOWN_RESET_MS, attempt + 1 >= MAX_ATTEMPTS)
    };
    let Some(resets_at) = refused else {
        return;
    };
    // A compete candidate's turn is part of its run, which goes on without it: continued later, it would work, and
    // spend, for a run that is over.
    let candidate = crate::compete::run::copy_of(&ctx.db, chat_id).await.is_some();
    // A fallback zone takes over now: the main zone stands down until its
    // probe finds the limit lifted, and the fallback carries on from the
    // partial answer (0.23.0). It counts as a try: a provider that answers the
    // probe and still refuses the turn was asked over and over, without end.
    if let Some((zone, fz)) = fallback_for(&ctx.db, zone_id).await.filter(|_| main_refused && attempt < MAX_ATTEMPTS) {
        crate::fallback::mark_down(
            sink.app(),
            &ctx.db,
            &ctx.http,
            (&zone.id, &zone.name),
            (&fz.id, &fz.name),
            error,
            stand_down(base_url, error, now_ts()),
        );
        crate::events::record(
            &ctx.db,
            chat_id,
            None,
            None,
            "zone_fallback",
            format!(
                "{} reached its usage limit — {} is taking over",
                zone.name, fz.name
            ),
            Some(json!({ "from": zone.name, "to": fz.name, "error": error, "limit": true })),
        )
        .await;
        if candidate || goal_turn {
            return;
        }
        let (app, chat_id) = (sink.app().clone(), chat_id.to_string());
        let streams = ctx.active_streams.clone();
        let run = crate::triggers::run_spending_in(&ctx.db, &chat_id).await;
        // Carried: as whoever ran this turn, so a locked chat a phone has open is still open to it.
        tauri::async_runtime::spawn(crate::chat_lock::carry(async move {
            // Sent once this turn has ended, so it is a turn of its own rather
            // than a message queued behind this one.
            for _ in 0..600 {
                if !streams.read().await.contains_key(&chat_id) {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            if let Err(e) = send_continue(&app, &chat_id, attempt + 1, stops, for_lead, run).await {
                tracing::warn!("continue on the fallback zone failed for {chat_id}: {e}");
                gave_up(&app, &chat_id, format!("The other zone could not carry on after the usage limit, so MultiZone stopped: {e}. {CARRY_ON}")).await;
            }
        }));
        return;
    }
    if candidate || goal_turn || app_setting(&ctx.db, "autoResumeOnLimit").await.as_bool() == Some(false) {
        return;
    }
    let zone = (!zone_id.is_empty()).then_some(zone_id);
    match record(&ctx.db, chat_id, zone, resets_at, attempt, for_lead).await {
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
                "Still at the usage limit after {MAX_ATTEMPTS} continue messages, so MultiZone stopped waiting. {CARRY_ON}"
            );
            gave_up(sink.app(), chat_id, msg).await;
        }
        Err(e) => tracing::warn!("could not store the usage-limit wait for {chat_id}: {e}"),
    }
    changed(sink.app(), chat_id);
}

/// The chat goes on no further by itself: said in the chat, and kept in its log.
async fn gave_up(app: &AppHandle, chat_id: &str, msg: String) {
    crate::events::record(&app.state::<AppState>().db, chat_id, None, None, "limit_gave_up", msg.clone(), None).await;
    StreamSink::tauri(app.clone()).emit(chat_id, crate::commands::messages::StreamPayload::Error { message: msg });
}

/// Send the continue message now (the clock, or Run now). One that could not be sent is tried again ([`claim`] says when),
/// and the chat says so once the tries are used up.
async fn fire(app: &AppHandle, firing: Firing, by_user: bool) -> AppResult<()> {
    let (chat_id, stops) = (firing.0.as_str(), stops_so_far());
    let db = app.state::<AppState>().db.clone();
    let now = now_ts();
    let Some(row) = claim(&db, chat_id, now, by_user).await? else {
        // The app was closed during the last try.
        take(&db, chat_id).await?.ok_or_else(|| AppError::NotFound("no usage-limit wait for this chat".into()))?;
        gave_up(app, chat_id, unsent("")).await;
        changed(app, chat_id);
        return Ok(());
    };
    let attempt = row.attempts;
    let label = if by_user {
        "Sending a continue message now, as you asked".to_string()
    } else {
        format!("Sending a continue message after the usage limit (try {attempt} of {MAX_ATTEMPTS})")
    };
    crate::events::record(&db, chat_id, None, None, "limit_resume", label, None).await;
    let sent = send_continue(app, chat_id, attempt, stops, row.for_lead, row.run_id).await;
    if let Err(e) = &sent {
        if let Some(over) = not_sent(&db, chat_id, attempt).await? {
            if over {
                gave_up(app, chat_id, unsent(&format!(" ({e})"))).await;
            } else {
                let when = if row.resets_at == now + UNKNOWN_RESET_MS { "in half an hour" } else { "when the limit resets" };
                let label = format!("The continue message could not be sent; MultiZone tries again {when} ({e})");
                crate::events::record(&db, chat_id, None, None, "limit_wait", label, None).await;
            }
            changed(app, chat_id);
        }
    }
    sent
}

/// The end of every "stopped waiting" line: what the user does now.
const CARRY_ON: &str = "Send a message to carry on, or press Try again.";

fn unsent(why: &str) -> String {
    format!("MultiZone could not send its continue message after the usage limit{why}, so it stopped waiting. {CARRY_ON}")
}

/// After the `attempt`-th continue failed: is that the last try (the wait is then dropped)? `None` when the message was
/// saved after all, or the wait was cancelled or replaced meanwhile.
async fn not_sent(db: &SqlitePool, chat_id: &str, attempt: i64) -> AppResult<Option<bool>> {
    if get(db, chat_id).await?.is_none_or(|w| w.attempts != attempt) {
        return Ok(None);
    }
    if attempt >= MAX_ATTEMPTS {
        take(db, chat_id).await?;
    }
    Ok(Some(attempt >= MAX_ATTEMPTS))
}

/// Send the continue message into the chat; `attempt` counts towards the cap
/// if the limit refuses it again. `stops`: [`stops_so_far`] when it was decided; a Stop since then is for it. `run`: the automation
/// run the chat worked for, which pays for this too.
/// Boxed: a refused continue comes back through `on_turn_error`, which may send
/// another, and the recursive future needs a known size.
fn send_continue<'a>(
    app: &'a AppHandle,
    chat_id: &'a str,
    attempt: i64,
    stops: u64,
    for_lead: bool,
    run: Option<String>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<()>> + Send + 'a>> {
    Box::pin(async move {
        if stopped_since(chat_id, stops) {
            return Ok(());
        }
        let state = app.state::<AppState>();
        let ctx = EngineCtx::from_state(&state);
        let parts = vec![
        InputPart::HiddenText {
            text: "This message was sent by MultiZone, not typed by the user: your previous answer stopped at \
                   the plan's usage limit. Carry on from where you stopped; do not redo steps that already succeeded."
                .into(),
        },
        InputPart::Text { text: CONTINUE_TEXT.into() },
    ];
        let sink = StreamSink::tauri(app.clone());
        // Nobody may be at the window at the reset: approvals keep their limit.
        let ov = TurnOverride {
            unattended: true,
            limit_attempt: attempt,
            for_lead,
            continues: true,
            stops_before: Some(stops),
            // The continue keeps the stopped turn's sandbox.
            sandbox: crate::sandbox::last_for(chat_id),
            ..Default::default()
        };
        let turn = run_send_entry(&ctx, &sink, chat_id, parts, ov);
        match run {
            Some(run) => crate::triggers::goes_on_for(app, chat_id, &run, turn).await,
            None => turn.await,
        }
    })
}

/// The waits due now. A chat under a lock nobody has open is left waiting:
/// the continue would be refused, and firing uses up a try.
async fn due(db: &SqlitePool, now: i64) -> AppResult<Vec<String>> {
    let ids: Vec<String> = sqlx::query_scalar("SELECT chat_id FROM limit_resumes WHERE resets_at + ?1 <= ?2")
        .bind(AFTER_RESET_MS)
        .bind(now)
        .fetch_all(db)
        .await?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        if crate::chat_lock::ensure_open(db, &id).await.is_ok() {
            out.push(id);
        }
    }
    Ok(out)
}

/// Start the clock. One task for the life of the app; a wait set before a
/// restart fires after it (at once, if its time has passed).
pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            let db = app.state::<AppState>().db.clone();
            for chat_id in due(&db, now_ts()).await.unwrap_or_default() {
                let Some(firing) = Firing::start(&chat_id) else { continue };
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = fire(&app, firing, false).await {
                        tracing::warn!("continue after the usage limit failed for {chat_id}: {e}");
                    }
                });
            }
            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
        }
    });
}

/// Why a scheduled run should wait now, if it should: the CLI plan this run
/// uses has weekly usage at or above `planUsagePauseAt` (percent, off when
/// unset). Runs on other plans or HTTP/local providers are not paused.
pub async fn plan_pause(
    db: &SqlitePool,
    zone_id: Option<&str>,
    chat_id: Option<&str>,
    project_id: Option<&str>,
) -> Option<String> {
    plan_pause_with(db, zone_id, chat_id, project_id, &crate::llm::cli::plan_usage(), now_ts()).await
}

async fn plan_pause_with(
    db: &SqlitePool,
    zone_id: Option<&str>,
    chat_id: Option<&str>,
    project_id: Option<&str>,
    usage: &Value,
    now: i64,
) -> Option<String> {
    let at = app_setting(db, "planUsagePauseAt").await.as_f64()?;
    let program = plan_program(db, zone_id, chat_id, project_id).await?;
    pause_reason(at, usage, program, now)
}

async fn plan_program(
    db: &SqlitePool,
    zone_id: Option<&str>,
    chat_id: Option<&str>,
    project_id: Option<&str>,
) -> Option<&'static str> {
    let base_url: Option<String> = if let Some(zid) = zone_id {
        sqlx::query_scalar("SELECT p.base_url FROM zones z JOIN providers p ON p.id = z.provider_id WHERE z.id = ?1")
            .bind(zid)
            .fetch_optional(db)
            .await
            .ok()
            .flatten()
    } else if let Some(cid) = chat_id.filter(|s| !s.is_empty()) {
        crate::commands::messages::effective_zone_and_provider(db, cid)
            .await
            .ok()
            .map(|(_, p)| p.base_url)
    } else if let Some(pid) = project_id {
        let zid: Option<String> = sqlx::query_scalar("SELECT default_zone_id FROM projects WHERE id = ?1")
            .bind(pid)
            .fetch_optional(db)
            .await
            .ok()
            .flatten()
            .flatten();
        match zid {
            Some(zid) => sqlx::query_scalar("SELECT p.base_url FROM zones z JOIN providers p ON p.id = z.provider_id WHERE z.id = ?1")
                .bind(zid)
                .fetch_optional(db)
                .await
                .ok()
                .flatten(),
            None => crate::commands::messages::base_zone_and_provider(db).await.ok().map(|(_, p)| p.base_url),
        }
    } else {
        crate::commands::messages::base_zone_and_provider(db).await.ok().map(|(_, p)| p.base_url)
    };
    let cli = crate::llm::cli::Cli::from_base_url(base_url.as_deref()?)?;
    Some(match cli {
        crate::llm::cli::Cli::Claude => "claude",
        crate::llm::cli::Cli::Codex => "codex",
    })
}

/// How the reason begins: by it a schedule's notice is known for this one.
pub const WAITING: &str = "Waiting:";

fn pause_reason(at: f64, usage: &Value, program: &str, now: i64) -> Option<String> {
    let w = &usage[program]["unifiedWindows"]["seven_day"];
    if !w["resetsAt"].as_i64().is_some_and(|r| r * 1000 > now) {
        return None;
    }
    let pct = w["utilization"].as_f64()? * 100.0;
    (pct >= at).then(|| format!("{WAITING} the plan's weekly use is {pct:.0}%, at or above the {at:.0}% set to pause at."))
}

// ---- Window and API ----

#[tauri::command(root = "crate")]
pub async fn get_limit_resume(
    state: State<'_, AppState>,
    chat_id: String,
) -> AppResult<Option<LimitResume>> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    get(&state.db, &chat_id).await
}

#[tauri::command(root = "crate")]
pub async fn list_limit_resumes(state: State<'_, AppState>) -> AppResult<Vec<LimitResume>> {
    list(&state.db).await
}

#[tauri::command(root = "crate")]
pub async fn cancel_limit_resume(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    if !cancel(&state.db, &app, &chat_id).await {
        return Err(crate::error::AppError::NotFound(format!("limit resume for chat {chat_id}")));
    }
    Ok(())
}

/// Send the continue now instead of at the reset. Returns once it has started.
#[tauri::command(root = "crate")]
pub async fn run_limit_resume_now(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
) -> AppResult<()> {
    get(&state.db, &chat_id)
        .await?
        .ok_or_else(|| AppError::NotFound("no usage-limit wait for this chat".into()))?;
    // Refused here rather than as one of the wait's tries.
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let firing = Firing::start(&chat_id).ok_or_else(|| AppError::Conflict("The continue message is already being sent.".into()))?;
    // Carried: the caller (a phone, a browser tab) is who has the chat open.
    tauri::async_runtime::spawn(crate::chat_lock::carry(async move {
        if let Err(e) = fire(&app, firing, true).await {
            tracing::warn!("continue after the usage limit failed for {chat_id}: {e}");
        }
    }));
    Ok(())
}

/// The latest plan usage each CLI reported: `{claude: rate_limit_info + seenAt}`.
#[tauri::command(root = "crate")]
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
        assert_eq!(
            reset_of("anything", Some(&info), NOW),
            Some(1_796_183_400_000)
        );
        // Missing top-level reset: the rejected window's.
        let info = json!({"status":"rejected","seenAt":NOW,"unifiedWindows":{
            "five_hour":{"status":"allowed","resetsAt":1},"seven_day":{"status":"rejected","resetsAt":1796324400}}});
        assert_eq!(reset_of("x", Some(&info), NOW), Some(1_796_324_400_000));
        // No reset anywhere: still a limit, try in 30 minutes.
        let info = json!({"status":"rejected","seenAt":NOW});
        assert_eq!(
            reset_of("x", Some(&info), NOW),
            Some(NOW + UNKNOWN_RESET_MS)
        );
    }

    #[test]
    fn allowed_or_stale_events_are_not_a_limit() {
        for status in ["allowed", "allowed_warning"] {
            let info = json!({"status":status,"resetsAt":1796183400,"seenAt":NOW});
            assert_eq!(
                reset_of("Not logged in", Some(&info), NOW),
                None,
                "{status}"
            );
        }
        let old = json!({"status":"rejected","resetsAt":1796183400,"seenAt":NOW - 3_600_000});
        assert_eq!(reset_of("Not logged in", Some(&old), NOW), None);
        assert_eq!(reset_of("Not logged in", None, NOW), None);
    }

    #[test]
    fn the_words_are_the_fallback() {
        let e = "The connection to Claude dropped part-way through its answer (You've hit your limit · resets 9pm).";
        assert_eq!(reset_of("You've hit your limit and it will reset later.", None, NOW), Some(NOW + UNKNOWN_RESET_MS));
        assert!(reset_of(e, None, NOW).is_some());
        assert_eq!(
            reset_of(
                "chat/completions 429 Too Many Requests: rate limit",
                None,
                NOW
            ),
            None
        );
    }

    #[test]
    fn a_chat_on_its_fallback_waits_for_whichever_resets_first() {
        let when = |fallback, main, last| soonest(fallback, main, None, NOW + 4, last);
        assert_eq!(when(Some(NOW + 9), Some(NOW + 5), false), Some(NOW + 5), "the main zone's");
        assert_eq!(when(Some(NOW + 3), Some(NOW + 5), false), Some(NOW + 3), "the fallback's");
        assert_eq!(when(Some(NOW + 3), None, false), Some(NOW + 3), "the main zone is down for another reason");
        assert_eq!(when(None, Some(NOW + 5), false), None, "the fallback did not refuse for a limit");
        assert_eq!(soonest(None, None, Some(NOW + 5), NOW + 4, false), None, "nor does the main zone's plan, used up a moment ago, make it one");
        assert_eq!(soonest(Some(NOW + 9), None, Some(NOW + 5), NOW + 4, false), Some(NOW + 5), "but it is when to go on, once the fallback did");
        // Its reset only guessed: tried, but not to the last try, or the chat gives up before the main zone is back.
        assert_eq!(when(Some(NOW + 4), Some(NOW + 9), false), Some(NOW + 4));
        assert_eq!(when(Some(NOW + 4), Some(NOW + 9), true), Some(NOW + 9));
    }

    // T327: a zone with a key too. Its provider answers "are you back?" while the plan still refuses.
    #[test]
    fn any_zone_stands_down_for_a_limit_and_for_nothing_else() {
        let on = |e| stand_down("https://api.example.com/v1", e, NOW);
        assert_eq!(on("429: You've hit your usage limit. It resets soon."), Some(NOW + UNKNOWN_RESET_MS));
        for other in ["429 Too Many Requests", "connection refused"] {
            assert_eq!(on(other), None);
        }
    }

    #[test]
    fn a_reset_the_provider_states_is_used_when_it_can_be_read() {
        use chrono::{Local, TimeZone};
        let at = |words: &str| stated_reset(&words.to_lowercase(), NOW);
        let min = 60_000;
        assert_eq!(at("Try again in 2h13m."), Some(NOW + 133 * min));
        assert_eq!(at("try again in 1 hour and 5 minutes"), Some(NOW + 65 * min));
        assert_eq!(at("try again in 8.6s"), Some(NOW + MIN_STATED_MS), "never sooner than the app's own floor");
        for absurd in ["try again in 9 days", "try again in 5", "resets at 2001-01-01T00:00:00Z", "resets at 9pm (Europe/Paris)", "resets at 9pm PST", "resets at 9pm America/New_York", "resets at 25:00", "resets soon"] {
            assert_eq!(at(absurd), None, "{absurd}");
        }
        assert_eq!(at("resets at 2026-12-03T00:00:00Z"), Some(chrono::DateTime::parse_from_rfc3339("2026-12-03T00:00:00Z").unwrap().timestamp_millis()).filter(|t| *t >= NOW && t - NOW <= MAX_STATED_MS));
        // A clock time without a zone is this computer's: the next one there is.
        for (words, hour) in [("resets at 5pm", 17), ("limit · resets 5:00 a.m.", 5), ("reset at 17:00.", 17)] {
            let t = Local.timestamp_millis_opt(at(words).unwrap()).unwrap();
            assert_eq!(t.format("%H:%M").to_string(), format!("{hour:02}:00"), "{words}");
            assert!(t.timestamp_millis() > NOW && t.timestamp_millis() - NOW <= 25 * 3_600_000, "{words}");
        }
        let utc = at("resets at 9pm UTC").unwrap();
        assert_eq!(utc % 86_400_000, 21 * 3_600_000);
        // A long wait is a usage limit without the word "reset"; a short one is only a busy provider.
        assert_eq!(reset_of("429 rate limit: try again in 2h13m", None, NOW), Some(NOW + 133 * min));
        assert_eq!(reset_of("429 rate limit: try again in 20s", None, NOW), None);
    }

    #[tokio::test]
    async fn the_users_own_run_now_uses_up_no_try() {
        let db = db().await;
        record(&db, "c", None, 1, 0, false).await.unwrap();
        for _ in 0..5 {
            assert_eq!(claim(&db, "c", NOW, true).await.unwrap().unwrap().attempts, 0);
        }
        assert_eq!(claim(&db, "c", NOW, false).await.unwrap().unwrap().attempts, 1);
    }

    /// Pressed two hours early and not sent: the next try was half an hour later, and used up.
    #[tokio::test]
    async fn run_now_keeps_a_reset_still_to_come() {
        let db = db().await;
        let reset = NOW + 2 * 3_600_000;
        record(&db, "c", None, reset, 0, false).await.unwrap();
        assert_eq!(claim(&db, "c", NOW, true).await.unwrap().unwrap().resets_at, reset);
        assert_eq!(claim(&db, "c", reset + 1, true).await.unwrap().unwrap().resets_at, reset + 1 + UNKNOWN_RESET_MS, "gone by");
        assert_eq!(claim(&db, "c", NOW, false).await.unwrap().unwrap().resets_at, NOW + UNKNOWN_RESET_MS, "the clock's own");
    }

    #[test]
    fn weekly_use_pauses_scheduled_runs_until_its_week_resets() {
        let week = |u: f64, r: i64| json!({"claude":{"unifiedWindows":{"seven_day":{"utilization":u,"resetsAt":r}}}});
        let later = NOW / 1000 + 3600;
        assert!(pause_reason(90.0, &week(0.93, later), "claude", NOW)
            .unwrap()
            .contains("93%"));
        assert_eq!(pause_reason(90.0, &week(0.93, later), "codex", NOW), None, "claude's limit does not pause codex");
        assert_eq!(pause_reason(90.0, &week(0.5, later), "claude", NOW), None);
        assert_eq!(
            pause_reason(90.0, &week(0.93, NOW / 1000 - 1), "claude", NOW),
            None,
            "that week is over"
        );
        assert_eq!(pause_reason(90.0, &json!({}), "claude", NOW), None);
    }

    #[tokio::test]
    async fn plan_pause_only_pauses_zones_on_the_limited_plan() {
        let db = db().await;
        sqlx::query("INSERT OR REPLACE INTO settings (key, value) VALUES ('app_settings', '{\"planUsagePauseAt\":80}')")
            .execute(&db).await.unwrap();
        for (id, url) in [("p_claude", "cli://claude"), ("p_codex", "cli://codex"), ("p_local", "http://127.0.0.1:11434/v1")] {
            sqlx::query("INSERT INTO providers (id, name, base_url, created_at) VALUES (?1, ?1, ?2, 0)")
                .bind(id).bind(url).execute(&db).await.unwrap();
        }
        for (zid, pid) in [("z_claude", "p_claude"), ("z_codex", "p_codex"), ("z_local", "p_local")] {
            sqlx::query("INSERT INTO zones (id, name, provider_id, model, created_at, updated_at) VALUES (?1, ?1, ?2, 'm', 0, 0)")
                .bind(zid).bind(pid).execute(&db).await.unwrap();
        }
        let future = NOW / 1000 + 86_400;
        let usage = json!({
            "claude": {"unifiedWindows":{"seven_day":{"utilization":0.95,"resetsAt":future}}},
            "codex": {"unifiedWindows":{"seven_day":{"utilization":0.10,"resetsAt":future}}}
        });

        assert!(plan_pause_with(&db, Some("z_claude"), None, None, &usage, NOW).await.is_some());
        assert!(plan_pause_with(&db, Some("z_codex"), None, None, &usage, NOW).await.is_none());
        assert!(plan_pause_with(&db, Some("z_local"), None, None, &usage, NOW).await.is_none());
    }

    async fn db() -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::query("PRAGMA foreign_keys = ON")
            .execute(&db)
            .await
            .unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query(
            "INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)",
        )
        .execute(&db)
        .await
        .unwrap();
        db
    }

    #[test]
    fn one_continue_at_a_time() {
        let first = Firing::start("fire-once").unwrap();
        assert!(Firing::start("fire-once").is_none(), "Run now while the clock sends it");
        assert!(Firing::start("fire-other").is_some());
        drop(first);
        assert!(Firing::start("fire-once").is_some(), "the next try");
    }

    #[tokio::test]
    async fn a_wait_is_kept_rescheduled_and_capped() {
        let db = db().await;
        let w = record(&db, "c", Some("z"), NOW, 0, false).await.unwrap().unwrap();
        assert_eq!(
            (w.resets_at, w.attempts, w.zone_id.as_deref()),
            (NOW, 0, Some("z"))
        );
        assert!(
            due(&db, NOW).await.unwrap().is_empty(),
            "not before the minute after the reset"
        );
        assert_eq!(
            due(&db, NOW + AFTER_RESET_MS).await.unwrap(),
            vec!["c".to_string()]
        );
        // Fired and sent, refused again: waits for the new reset.
        assert_eq!(claim(&db, "c", NOW + AFTER_RESET_MS, false).await.unwrap().unwrap().attempts, 1);
        assert!(due(&db, NOW + AFTER_RESET_MS + 15_000).await.unwrap().is_empty(), "fires once");
        sent(&mut db.acquire().await.unwrap(), "c").await.unwrap();
        assert!(get(&db, "c").await.unwrap().is_none());
        let w = record(&db, "c", Some("z"), NOW + 5, 1, false)
            .await
            .unwrap()
            .unwrap();
        assert_eq!((w.resets_at, w.attempts), (NOW + 5, 1));
        record(&db, "c", Some("z"), NOW + 6, 2, false)
            .await
            .unwrap()
            .unwrap();
        // The third continue refused: give up, nothing left waiting.
        assert_eq!(
            record(&db, "c", Some("z"), NOW + 7, MAX_ATTEMPTS, false)
                .await
                .unwrap(),
            None
        );
        assert!(list(&db).await.unwrap().is_empty());
    }

    /// The wait went before its message was saved: a quit in between, or a send that failed, and the chat never went on.
    #[tokio::test]
    async fn a_continue_that_could_not_be_sent_is_tried_again_then_said() {
        let db = db().await;
        record(&db, "c", None, NOW, 0, false).await.unwrap();
        let mut now = NOW + AFTER_RESET_MS;
        for attempt in 1..=MAX_ATTEMPTS {
            assert_eq!(due(&db, now).await.unwrap(), ["c"], "try {attempt}");
            assert_eq!(claim(&db, "c", now, false).await.unwrap().unwrap().attempts, attempt);
            // A quit here leaves the wait, due again later.
            assert!(get(&db, "c").await.unwrap().is_some());
            now += UNKNOWN_RESET_MS + AFTER_RESET_MS;
            if attempt == MAX_ATTEMPTS {
                assert!(claim(&db, "c", now, false).await.unwrap().is_none(), "no fourth try");
            }
            assert_eq!(not_sent(&db, "c", attempt).await.unwrap(), Some(attempt == MAX_ATTEMPTS));
        }
        assert!(get(&db, "c").await.unwrap().is_none(), "given up");
        // Cancelled, or saved after all, while it was being sent: nothing to say.
        assert_eq!(not_sent(&db, "c", 1).await.unwrap(), None);
    }

    /// A locked chat nobody has open can't take the continue (`run_send_entry`
    /// refuses it), so its wait is not due until it is opened — firing it
    /// anyway used up the wait and lost it.
    #[tokio::test]
    async fn a_wait_in_a_closed_locked_chat_waits_for_it_to_open() {
        let db = db().await;
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at, lock_kind) VALUES ('lr-locked', 't', 0, 0, 'app')")
            .execute(&db)
            .await
            .unwrap();
        record(&db, "lr-locked", None, NOW, 0, false).await.unwrap();
        record(&db, "c", None, NOW, 0, false).await.unwrap();
        let later = NOW + AFTER_RESET_MS;
        assert_eq!(due(&db, later).await.unwrap(), vec!["c".to_string()]);
        crate::chat_lock::tests_support::open_session("lr-locked");
        let mut both = due(&db, later).await.unwrap();
        both.sort();
        assert_eq!(both, vec!["c".to_string(), "lr-locked".to_string()]);
    }

    /// Stop of the lead left a helper's wait: it went on, and spent, after the reset.
    #[tokio::test]
    async fn stop_ends_the_waits_of_the_helpers_working_for_the_chat() {
        let db = db().await;
        for q in ["INSERT INTO providers (id, name, base_url, default_model, created_at) VALUES ('p', 'p', 'u', 'm', 0)", "INSERT INTO zones (id, name, provider_id, model, created_at, updated_at) VALUES ('z', 'z', 'p', 'm', 0, 0)"] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        for (id, parent, helper) in [("h", "c", true), ("deep", "h", true), ("yours", "c", true), ("branch", "c", false), ("other", "branch", true)] {
            sqlx::query("INSERT INTO chats (id, title, parent_chat_id, initiated_by_zone_id, created_at, updated_at) VALUES (?1, 't', ?2, ?3, 0, 0)")
                .bind(id).bind(parent).bind(helper.then_some("z")).execute(&db).await.unwrap();
        }
        for id in ["h", "deep", "yours", "branch", "other"] {
            // `yours`: the user wrote to that helper, and their own turn met the limit.
            record(&db, id, None, NOW, 0, id != "yours").await.unwrap();
        }
        let mut ended = end_helpers_waits(&db, "c").await.unwrap();
        ended.sort();
        assert_eq!(ended, ["deep", "h"]);
        let mut left: Vec<String> = list(&db).await.unwrap().into_iter().map(|w| w.chat_id).collect();
        left.sort();
        assert_eq!(left, ["branch", "other", "yours"]);
    }

    #[tokio::test]
    async fn deleting_the_chat_drops_its_wait() {
        let db = db().await;
        record(&db, "c", None, NOW, 0, false).await.unwrap();
        sqlx::query("PRAGMA trusted_schema=ON")
            .execute(&db)
            .await
            .unwrap();
        sqlx::query("DELETE FROM chats WHERE id = 'c'")
            .execute(&db)
            .await
            .unwrap();
        assert!(get(&db, "c").await.unwrap().is_none());
    }

    #[test]
    fn a_limited_cli_stays_down_until_its_reset() {
        let info = json!({"status":"rejected","resetsAt":1796183400,"seenAt":0,"unifiedWindows":{
            "five_hour":{"status":"rejected","resetsAt":1796183400},"seven_day":{"status":"rejected","resetsAt":1796324400}}});
        // However old the report: a zone standing down sends nothing to refresh it.
        assert_eq!(limited_until(Some(&info), NOW), Some(1_796_324_400_000), "the later of the refused windows");
        assert_eq!(limited_until(Some(&info), 1_796_324_400_000), None, "back once the reset has passed");
        let allowed = json!({"status":"allowed","resetsAt":1796183400});
        assert_eq!(limited_until(Some(&allowed), NOW), None);
        assert_eq!(limited_until(None, NOW), None, "never reported: nothing says it is down");
        assert_eq!(limited_until(Some(&json!({"status":"rejected"})), NOW), None, "no reset to wait for");
    }

    #[tokio::test]
    async fn a_limited_zone_hands_off_only_to_a_fallback_that_loads() {
        let db = db().await;
        sqlx::query("INSERT INTO providers (id, name, base_url, default_model, created_at) VALUES ('p', 'p', 'cli://claude', 'm', 0)")
            .execute(&db).await.unwrap();
        for (id, fb) in [("fb", None), ("alone", None), ("main", Some("fb"))] {
            sqlx::query("INSERT INTO zones (id, name, provider_id, model, fallback_zone_id, created_at, updated_at) VALUES (?1, ?1, 'p', 'm', ?2, 0, 0)")
                .bind(id).bind(fb).execute(&db).await.unwrap();
        }
        let (zone, fz) = fallback_for(&db, "main").await.unwrap();
        assert_eq!((zone.id.as_str(), fz.id.as_str()), ("main", "fb"));
        assert!(fallback_for(&db, "alone").await.is_none(), "no fallback: wait for the reset");
        // Deleting the fallback clears the link, so the zone waits again.
        sqlx::query("DELETE FROM zones WHERE id = 'fb'").execute(&db).await.unwrap();
        assert!(fallback_for(&db, "main").await.is_none(), "its fallback is gone: wait");
    }
}
