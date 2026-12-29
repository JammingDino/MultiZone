//! Usage history (0.23.3, BL3 phase A): the plan's state over time and tokens
//! per day, for the Usage page and `/api/usage/history` and `/trends`.
//!
//! Passive: samples are read off the reports the CLIs already send on every
//! turn (`cli::plan_usage`), at the scheduler's tick; the app never probes the
//! plan, which would spend it. Setting `usageHistory: false` stops both
//! writes; `usageRetentionDays` (90) bounds what is kept. What each chat used
//! of each model stays, without its days: its cost is worked out from that.

use crate::commands::now_ts;
use crate::error::AppResult;
use crate::state::AppState;
use chrono::{Datelike, Local, NaiveDate, TimeZone, Timelike};
use serde::Serialize;
use serde_json::{json, Map, Value};
use sqlx::SqlitePool;
use tauri::State;

const WINDOWS: [&str; 2] = ["five_hour", "seven_day"];
const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 24 * HOUR_MS;
const WEEK_MS: i64 = 7 * DAY_MS;
/// How far each finished day moves the daily average: the last week or so counts most.
const DAILY_ALPHA: f64 = 0.3;
const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

async fn enabled(db: &SqlitePool) -> bool {
    crate::limit_resume::app_setting(db, "usageHistory").await.as_bool() != Some(false)
}

async fn retention_days(db: &SqlitePool) -> i64 {
    crate::limit_resume::app_setting(db, "usageRetentionDays").await.as_i64().filter(|d| *d > 0).unwrap_or(90)
}

pub(crate) fn local_day(ms: i64) -> String {
    Local.timestamp_millis_opt(ms).single().unwrap_or_else(Local::now).format("%Y-%m-%d").to_string()
}

/// The day `back` days before the one `ms` falls in. By the calendar: a day with a clock change isn't 24 hours.
fn day_before<Tz: TimeZone>(tz: &Tz, ms: i64, back: i64) -> String {
    let day = tz.timestamp_millis_opt(ms).single().map_or_else(|| Local::now().date_naive(), |t| t.date_naive());
    (day - chrono::Duration::days(back)).format("%Y-%m-%d").to_string()
}

/// Add one request to today's row for its provider, its zone (`zone_id`, else
/// the chat's) and the model. Best-effort, like the `chat_usage` write beside it.
#[allow(clippy::too_many_arguments)]
pub async fn record_daily(
    db: &SqlitePool,
    chat_id: &str,
    zone_id: Option<&str>,
    provider_id: &str,
    model: &str,
    input: i64,
    cached: i64,
    // Cache writes, and of them the ones kept for an hour.
    (writes, writes_1h): (i64, i64),
    output: i64,
    cost: Option<f64>,
) {
    if !enabled(db).await {
        return;
    }
    // `WHERE true`: SQLite needs it to read ON CONFLICT after INSERT … SELECT.
    let res = sqlx::query(
        "INSERT INTO usage_daily (day, provider_id, zone_id, model, requests, input_tokens, cached_input_tokens, output_tokens, reported_cost_micros,
                                  cache_write_tokens, cache_write_1h_tokens)
         SELECT ?1, ?2, COALESCE(?9, (SELECT zone_id FROM chats WHERE id = ?3), ''), ?4, 1, ?5, ?6, ?7, ?8, ?10, ?11 WHERE true
         ON CONFLICT(day, provider_id, zone_id, model) DO UPDATE SET
           requests = requests + 1,
           input_tokens = input_tokens + excluded.input_tokens,
           cached_input_tokens = cached_input_tokens + excluded.cached_input_tokens,
           cache_write_tokens = cache_write_tokens + excluded.cache_write_tokens,
           cache_write_1h_tokens = cache_write_1h_tokens + excluded.cache_write_1h_tokens,
           output_tokens = output_tokens + excluded.output_tokens,
           reported_cost_micros = CASE WHEN excluded.reported_cost_micros IS NULL THEN reported_cost_micros
                                       ELSE COALESCE(reported_cost_micros, 0) + excluded.reported_cost_micros END",
    )
    .bind(local_day(now_ts()))
    .bind(provider_id)
    .bind(chat_id)
    .bind(model)
    .bind(input)
    .bind(cached)
    .bind(output)
    .bind(cost.map(|c| (c * 1e6).round() as i64))
    .bind(zone_id)
    .bind(writes)
    .bind(writes_1h)
    .execute(db)
    .await;
    if let Err(e) = res {
        tracing::debug!("usage history: failed to record a request for {chat_id}: {e}");
    }
}

/// The day a request is kept under per chat: none ('') with the history off.
pub(crate) async fn day_kept(db: &SqlitePool) -> String {
    if enabled(db).await { local_day(now_ts()) } else { String::new() }
}

/// The same request for its chat, in the transaction that adds it to `chat_usage`: `cost_of` takes the one from the other.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn record_by_chat(
    conn: &mut sqlx::SqliteConnection,
    day: &str,
    chat_id: &str,
    provider_id: &str,
    model: &str,
    input: i64,
    cached: i64,
    (writes, writes_1h): (i64, i64),
    output: i64,
    cost: Option<f64>,
) -> Result<(), sqlx::Error> {
    sqlx::query(&format!(
        "INSERT INTO usage_daily_chat ({BY_CHAT_COLS}) VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?7, ?8, ?9, ?10, ?11) {ADD_BY_CHAT}"
    ))
    .bind(chat_id)
    .bind(day)
    .bind(provider_id)
    .bind(model)
    .bind(cost.is_some())
    .bind(input)
    .bind(cached)
    .bind(output)
    .bind(writes)
    .bind(writes_1h)
    .bind(cost.map(|c| (c * 1e6).round() as i64))
    .execute(conn)
    .await?;
    Ok(())
}

const BY_CHAT_COLS: &str = "chat_id, day, provider_id, model, reported, requests, input_tokens, cached_input_tokens, output_tokens,
    cache_write_tokens, cache_write_1h_tokens, reported_cost_micros";
const ADD_BY_CHAT: &str = "ON CONFLICT(chat_id, provider_id, model, reported, day) DO UPDATE SET
    requests = requests + excluded.requests,
    input_tokens = input_tokens + excluded.input_tokens,
    cached_input_tokens = cached_input_tokens + excluded.cached_input_tokens,
    output_tokens = output_tokens + excluded.output_tokens,
    cache_write_tokens = cache_write_tokens + excluded.cache_write_tokens,
    cache_write_1h_tokens = cache_write_1h_tokens + excluded.cache_write_1h_tokens,
    reported_cost_micros = reported_cost_micros + excluded.reported_cost_micros";

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectUsage {
    /// Null: chats in no project, and deleted chats.
    pub project_id: Option<String>,
    pub name: Option<String>,
    pub tokens: i64,
    /// Dollars, or null when nothing says what any of it cost.
    pub cost: Option<f64>,
    /// Some of it has no cost, so `cost` is a floor.
    pub unpriced: bool,
}

#[derive(sqlx::FromRow)]
struct ProjectRow {
    project_id: Option<String>,
    name: Option<String>,
    model: String,
    base_url: Option<String>,
    input_tokens: i64,
    cached_input_tokens: i64,
    output_tokens: i64,
    cache_write_tokens: i64,
    cache_write_1h_tokens: i64,
    reported_cost_micros: Option<i64>,
}

/// Tokens and cost by project over the last `days` days (1: today), or over all time. Costs as `history` prices them.
/// All time has what each chat used before it was kept by model too: of that, only what the provider reported is a cost.
/// Highest cost first, then most tokens; chats in no project last.
pub async fn by_project(db: &SqlitePool, days: Option<i64>) -> AppResult<Value> {
    let from = days.map(|days| day_before(&Local, now_ts(), days.clamp(1, 366) - 1));
    // Reported and unreported rows apart: a reported sum stands for its own requests only.
    let rows: Vec<ProjectRow> = sqlx::query_as(
        "WITH kept AS (
           SELECT chat_id, provider_id, model, SUM(input_tokens) AS input_tokens, SUM(cached_input_tokens) AS cached_input_tokens, SUM(output_tokens) AS output_tokens,
                  SUM(cache_write_tokens) AS cache_write_tokens, SUM(cache_write_1h_tokens) AS cache_write_1h_tokens, SUM(reported_cost_micros) AS reported_cost_micros
             FROM usage_daily_chat WHERE ?1 IS NULL OR day >= ?1
            GROUP BY chat_id, provider_id, model, reported),
         used AS (
           SELECT * FROM kept
           UNION ALL
           SELECT t.chat_id, '', '', MAX(t.input_tokens - COALESCE(k.input, 0), 0), 0, MAX(t.output_tokens - COALESCE(k.output, 0), 0), 0, 0,
                  CASE WHEN k.reported IS NULL OR t.reported_cost_micros > k.reported THEN t.reported_cost_micros - COALESCE(k.reported, 0) END
             FROM chat_usage t
             LEFT JOIN (SELECT chat_id, SUM(input_tokens) AS input, SUM(output_tokens) AS output, SUM(reported_cost_micros) AS reported FROM kept GROUP BY chat_id) k ON k.chat_id = t.chat_id
            WHERE ?1 IS NULL AND (t.input_tokens > COALESCE(k.input, 0) OR t.output_tokens > COALESCE(k.output, 0) OR t.reported_cost_micros > COALESCE(k.reported, 0)))
         SELECT p.id AS project_id, p.name, u.model, v.base_url, SUM(u.input_tokens) AS input_tokens,
                SUM(u.cached_input_tokens) AS cached_input_tokens, SUM(u.output_tokens) AS output_tokens,
                SUM(u.cache_write_tokens) AS cache_write_tokens, SUM(u.cache_write_1h_tokens) AS cache_write_1h_tokens,
                SUM(u.reported_cost_micros) AS reported_cost_micros
           FROM used u
           LEFT JOIN chats c ON c.id = u.chat_id
           LEFT JOIN projects p ON p.id = c.project_id
           LEFT JOIN providers v ON v.id = u.provider_id
          GROUP BY p.id, u.provider_id, u.model, u.reported_cost_micros IS NULL",
    )
    .bind(from)
    .fetch_all(db)
    .await?;
    let prices = crate::limit_resume::app_setting(db, "modelPrices").await;
    let mut by: std::collections::HashMap<Option<String>, ProjectUsage> = Default::default();
    for r in rows {
        let row = DailyRow {
            model: r.model,
            base_url: r.base_url,
            input_tokens: r.input_tokens,
            cached_input_tokens: r.cached_input_tokens,
            output_tokens: r.output_tokens,
            cache_write_tokens: r.cache_write_tokens,
            cache_write_1h_tokens: r.cache_write_1h_tokens,
            reported_cost_micros: r.reported_cost_micros,
            ..Default::default()
        };
        let p = by.entry(r.project_id.clone()).or_insert_with(|| ProjectUsage { project_id: r.project_id, name: r.name, ..Default::default() });
        p.tokens += row.input_tokens + row.output_tokens;
        match priced(&row, &prices).0 {
            Some(c) => p.cost = Some(p.cost.unwrap_or(0.0) + c),
            None => p.unpriced = true,
        }
    }
    let mut projects: Vec<ProjectUsage> = by.into_values().collect();
    // Free, and more that isn't known: not known, as `Cost::known` has it.
    projects.iter_mut().filter(|p| p.unpriced && p.cost == Some(0.0)).for_each(|p| p.cost = None);
    projects.sort_by(|a, b| {
        a.project_id.is_none().cmp(&b.project_id.is_none())
            .then_with(|| b.cost.unwrap_or(0.0).total_cmp(&a.cost.unwrap_or(0.0)))
            .then_with(|| b.tokens.cmp(&a.tokens))
            .then_with(|| a.name.cmp(&b.name))
    });
    let since: Option<String> = sqlx::query_scalar("SELECT MIN(day) FROM usage_daily_chat WHERE day <> ''").fetch_one(db).await?;
    Ok(json!({ "since": since, "projects": projects }))
}

#[tauri::command(root = "crate")]
pub async fn usage_by_project(state: State<'_, AppState>, days: Option<i64>) -> AppResult<Value> {
    by_project(&state.db, days).await
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    pub cli: String,
    pub window: String,
    pub utilization: f64,
    /// Unix seconds; identifies the window.
    pub resets_at: i64,
    pub status: String,
    /// Unix ms, when the CLI reported it.
    pub seen_at: i64,
}

/// Two resets this close (seconds) are one window's; the shortest window is 5 hours.
const SAME_WINDOW_S: i64 = 300;

const SAMPLE_COLS: &str = "cli, window, utilization, resets_at, status, seen_at";

/// The samples in one `plan_usage` map (`{claude: rate_limit_info + seenAt}`).
fn samples_of(usage: &Value) -> Vec<Sample> {
    let mut out = vec![];
    for (cli, info) in usage.as_object().into_iter().flatten() {
        let Some(seen_at) = info["seenAt"].as_i64() else { continue };
        for window in WINDOWS {
            let w = &info["unifiedWindows"][window];
            let (Some(utilization), Some(resets_at)) = (w["utilization"].as_f64(), w["resetsAt"].as_i64()) else { continue };
            let status = w["status"].as_str().unwrap_or("allowed").to_string();
            out.push(Sample { cli: cli.clone(), window: window.into(), utilization, resets_at, status, seen_at });
        }
    }
    out
}

/// Store each window whose use, status or reset differs from its last row,
/// and prune past the retention once an hour. Called from the scheduler's tick.
pub async fn sample(db: &SqlitePool) {
    static PRUNED: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
    let now = now_ts();
    let mut done = sample_from(db, &crate::llm::cli::plan_usage()).await;
    if (now - PRUNED.load(std::sync::atomic::Ordering::Relaxed)).abs() >= HOUR_MS {
        PRUNED.store(now, std::sync::atomic::Ordering::Relaxed);
        done = done.and(prune(db, now).await);
    }
    if let Err(e) = done {
        tracing::debug!("usage history: sampling failed: {e}");
    }
}

async fn sample_from(db: &SqlitePool, usage: &Value) -> AppResult<()> {
    let found = samples_of(usage);
    if found.is_empty() || !enabled(db).await {
        return Ok(());
    }
    for mut s in found {
        let last: Option<(f64, i64, String)> = sqlx::query_as(
            "SELECT utilization, resets_at, status FROM plan_usage_samples
              WHERE cli = ?1 AND window = ?2 ORDER BY seen_at DESC LIMIT 1",
        )
        .bind(&s.cli)
        .bind(&s.window)
        .fetch_optional(db)
        .await?;
        // A reset told as "in so many seconds" comes out a little different each time: still the same window.
        if let Some((_, r, _)) = last.as_ref().filter(|(_, r, _)| (r - s.resets_at).abs() <= SAME_WINDOW_S) {
            s.resets_at = *r;
        }
        if last.is_some_and(|(u, r, st)| u == s.utilization && r == s.resets_at && st == s.status) {
            continue;
        }
        sqlx::query(&format!("INSERT OR IGNORE INTO plan_usage_samples ({SAMPLE_COLS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6)"))
            .bind(&s.cli)
            .bind(&s.window)
            .bind(s.utilization)
            .bind(s.resets_at)
            .bind(&s.status)
            .bind(s.seen_at)
            .execute(db)
            .await?;
    }
    Ok(())
}

/// Also with recording off: what was kept still ages out.
async fn prune(db: &SqlitePool, now: i64) -> AppResult<()> {
    let keep_ms = retention_days(db).await * 24 * HOUR_MS;
    sqlx::query("DELETE FROM plan_usage_samples WHERE seen_at < ?1").bind(now - keep_ms).execute(db).await?;
    sqlx::query("DELETE FROM usage_daily WHERE day < ?1").bind(local_day(now - keep_ms)).execute(db).await?;
    // A chat's cost must not fall as its days go: they are added up into one row without a day.
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    sqlx::query(&format!(
        "INSERT INTO usage_daily_chat ({BY_CHAT_COLS})
         SELECT chat_id, '', provider_id, model, reported, SUM(requests), SUM(input_tokens), SUM(cached_input_tokens), SUM(output_tokens),
                SUM(cache_write_tokens), SUM(cache_write_1h_tokens), SUM(reported_cost_micros)
           FROM usage_daily_chat WHERE day <> '' AND day < ?1 GROUP BY chat_id, provider_id, model, reported {ADD_BY_CHAT}"
    ))
    .bind(local_day(now - keep_ms))
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM usage_daily_chat WHERE day <> '' AND day < ?1").bind(local_day(now - keep_ms)).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

/// At startup: each CLI's latest samples, in `rate_limit_info`'s shape, so
/// the meter, the reserve pause and the limit wait know the plan before the
/// first turn.
pub async fn restore(db: &SqlitePool) {
    let rows: Vec<Sample> = sqlx::query_as(&format!(
        "SELECT {SAMPLE_COLS} FROM plan_usage_samples s
          WHERE seen_at = (SELECT MAX(seen_at) FROM plan_usage_samples t WHERE t.cli = s.cli AND t.window = s.window)"
    ))
    .fetch_all(db)
    .await
    .unwrap_or_default();
    for (cli, info) in restored(&rows) {
        crate::llm::cli::restore_plan_usage(&cli, info);
    }
}

fn restored(latest: &[Sample]) -> Map<String, Value> {
    let mut out = Map::new();
    for s in latest {
        let info = out.entry(s.cli.clone()).or_insert_with(|| json!({"status": "allowed", "seenAt": 0, "unifiedWindows": {}}));
        info["unifiedWindows"][&s.window] = json!({"utilization": s.utilization, "resetsAt": s.resets_at, "status": s.status});
        if s.status == "rejected" || (s.window == "five_hour" && info["status"] != "rejected") {
            info["status"] = json!(s.status);
        }
        if info["seenAt"].as_i64().unwrap_or(0) < s.seen_at {
            info["seenAt"] = json!(s.seen_at);
        }
    }
    out
}

/// One window of a plan: the highest use sampled in it, and whether it hit
/// the limit. A lower bound, since use between turns is not seen.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub window: String,
    pub resets_at: i64,
    pub peak: f64,
    pub hit_limit: bool,
}

/// `samples` in seen order → one entry per (window, resets_at), oldest first.
fn windows_of(samples: &[Sample]) -> Vec<Window> {
    let mut out: Vec<Window> = vec![];
    for s in samples {
        let hit = s.status == "rejected" || s.utilization >= 1.0;
        match out.iter_mut().find(|w| w.window == s.window && w.resets_at == s.resets_at) {
            Some(w) => {
                w.peak = w.peak.max(s.utilization);
                w.hit_limit |= hit;
            }
            None => out.push(Window { window: s.window.clone(), resets_at: s.resets_at, peak: s.utilization, hit_limit: hit }),
        }
    }
    out.sort_by_key(|w| w.resets_at);
    out
}

/// Weekly projection: use so far over the share of the week gone by.
fn weekly(seven_day: &[&Sample], now: i64) -> Value {
    let Some(s) = seven_day.last().filter(|s| s.resets_at * 1000 > now) else { return Value::Null };
    let start = s.resets_at * 1000 - WEEK_MS;
    // At least an hour gone, so the first minutes of a week don't project wildly.
    let gone = ((now - start) as f64 / WEEK_MS as f64).clamp(1.0 / 168.0, 1.0);
    let projected = s.utilization / gone;
    json!({
        "used": s.utilization,
        "projected": projected,
        "unused": (1.0 - projected).max(0.0),
        "resetsAt": s.resets_at,
        "msLeft": s.resets_at * 1000 - now,
    })
}

/// Rises in weekly use, by the later sample's local weekday and hour. A rise
/// counts only when the sample before it is under an hour old; otherwise it
/// happened outside the app or between its turns, and goes to `elsewhere`.
/// A new week's first sample rises from 0. Falls are ignored.
fn profile(seven_day: &[&Sample], local: &impl Fn(i64) -> (usize, usize)) -> ([f64; 7], [f64; 24], f64) {
    let (mut days, mut hours, mut elsewhere) = ([0.0; 7], [0.0; 24], 0.0);
    for pair in seven_day.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let before = if a.resets_at == b.resets_at { a.utilization } else { 0.0 };
        let rise = b.utilization - before;
        if rise <= 0.0 {
            continue;
        }
        if b.seen_at - a.seen_at <= HOUR_MS {
            let (d, h) = local(b.seen_at);
            days[d] += rise;
            hours[h] += rise;
        } else {
            elsewhere += rise;
        }
    }
    (days, hours, elsewhere)
}

fn pct(f: f64) -> i64 {
    (f * 100.0).round() as i64
}

fn list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn left(ms: i64) -> String {
    let h = ms / HOUR_MS;
    match h {
        0 => "under an hour".into(),
        1 => "1 hour".into(),
        2..=47 => format!("{h} hours"),
        // Nearest, not floor: 71h59m left is "3 days", not "2 days".
        _ => format!("{} days", (ms + 12 * HOUR_MS) / (24 * HOUR_MS)),
    }
}

fn pct1(f: f64) -> f64 {
    (f * 1000.0).round() / 10.0
}

/// The daily pace of weekly use (BT 6). Each day's rise in weekly use (a new
/// week rises from 0; a rise lands on the day it was seen, wherever it
/// happened), and an average that adapts across days: an exponentially
/// weighted mean of the finished days, the first (partial) day of history
/// left out. Projected to the reset as if every day from now were average.
/// Before a finished day, the average is this week's so far.
/// `{daily: [{day, pct, avgPct}] (last 28 days), dailyAvgPct, projectedWeekPct, headroomPct}`, in % of the weekly plan.
fn pace(seven_day: &[&Sample], weekly: &Value, now: i64, day: &impl Fn(i64) -> NaiveDate) -> Value {
    let Some(first) = seven_day.first() else { return json!({"daily": [], "dailyAvgPct": null, "projectedWeekPct": null, "headroomPct": null}) };
    let mut rises: std::collections::BTreeMap<NaiveDate, f64> = Default::default();
    for pair in seven_day.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let rise = b.utilization - if a.resets_at == b.resets_at { a.utilization } else { 0.0 };
        if rise > 0.0 {
            *rises.entry(day(b.seen_at)).or_default() += rise;
        }
    }
    let (start, today) = (day(first.seen_at), day(now));
    let mut avg: Option<f64> = None;
    let mut daily = vec![];
    for d in start.iter_days().take_while(|d| *d <= today) {
        let rise = rises.get(&d).copied().unwrap_or(0.0);
        if d != start && d != today {
            avg = Some(avg.map_or(rise, |a| a + DAILY_ALPHA * (rise - a)));
        }
        daily.push(json!({"day": d.format("%Y-%m-%d").to_string(), "pct": pct1(rise), "avgPct": avg.map(pct1)}));
    }
    let daily_avg = avg.or_else(|| weekly["projected"].as_f64().map(|p| p / 7.0));
    let projected = match (weekly["used"].as_f64(), weekly["msLeft"].as_i64(), daily_avg) {
        (Some(used), Some(ms_left), Some(a)) => Some(used + a * ms_left as f64 / DAY_MS as f64),
        _ => None,
    };
    let keep = daily.len().saturating_sub(28);
    json!({
        "daily": daily.split_off(keep),
        "dailyAvgPct": daily_avg.map(pct1),
        "projectedWeekPct": projected.map(pct1),
        "headroomPct": projected.map(|p| pct1((1.0 - p).max(0.0))),
    })
}

/// One CLI's trends from its samples (seen order) at `now`.
fn trends_of(samples: &[Sample], now: i64, local: &impl Fn(i64) -> (usize, usize), day: &impl Fn(i64) -> NaiveDate) -> Value {
    let seven_day: Vec<&Sample> = samples.iter().filter(|s| s.window == "seven_day").collect();
    let weekly = weekly(&seven_day, now);
    let pace = pace(&seven_day, &weekly, now, day);
    // This week: since the current weekly window opened, else the last 7 days.
    let week_start = weekly["resetsAt"].as_i64().map_or(now - WEEK_MS, |r| r * 1000 - WEEK_MS);
    let five: Vec<Window> = windows_of(samples)
        .into_iter()
        .filter(|w| w.window == "five_hour" && w.resets_at * 1000 > week_start)
        .collect();
    let opened = five.len();
    let avg_peak = if opened == 0 { 0.0 } else { five.iter().map(|w| w.peak).sum::<f64>() / opened as f64 };
    let hit = five.iter().filter(|w| w.hit_limit).count();
    let (by_weekday, by_hour, elsewhere) = profile(&seven_day, local);

    let mut sentences = vec![];
    if opened > 0 {
        let s = if opened == 1 { "" } else { "s" };
        let mut line = format!("You opened {opened} five-hour window{s} this week and used {}% of each on average.", pct(avg_peak));
        if hit > 0 {
            line += &format!(" {hit} hit the limit.");
        }
        sentences.push(line);
    }
    if let Some(used) = weekly["used"].as_f64() {
        let mut line = format!("{}% of the weekly plan used, {} left.", pct(used), left(weekly["msLeft"].as_i64().unwrap_or(0)));
        if let (Some(a), Some(p)) = (pace["dailyAvgPct"].as_f64(), pace["projectedWeekPct"].as_f64()) {
            // The unused share is what the rounded projection leaves, so the two add to 100 (73.5% → 74 and 26, not 27).
            line += &format!(" At the daily average, {a}% a day, the week ends near {}%", p.round());
            line += &if p.round() < 100.0 { format!(": about {}% goes unused.", 100.0 - p.round()) } else { ", past the limit before the reset.".into() };
        }
        sentences.push(line);
    }
    let seen: f64 = by_weekday.iter().sum();
    if seen > 0.0 {
        let mut days: Vec<usize> = (0..7).filter(|&d| by_weekday[d] > 0.0).collect();
        days.sort_by(|a, b| by_weekday[*b].total_cmp(&by_weekday[*a]));
        // The busiest days that make up at least half the use, at most three.
        let mut sum = 0.0;
        let mut days: Vec<usize> = days
            .into_iter()
            .take_while(|&d| {
                let more = sum < seen / 2.0;
                sum += by_weekday[d];
                more
            })
            .take(3)
            .collect();
        days.sort_unstable();
        let days: Vec<String> = days.into_iter().map(|d| DAYS[d].to_string()).collect();
        let mut hours: Vec<usize> = (0..24).filter(|&h| by_hour[h] > 0.0).collect();
        hours.sort_by(|a, b| by_hour[*b].total_cmp(&by_hour[*a]));
        hours.truncate(3);
        hours.sort_unstable();
        let hours: Vec<String> = hours.into_iter().map(|h| format!("{h:02}:00")).collect();
        sentences.push(format!("Most of your weekly use in the app is on {}, busiest at {}.", list(&days), list(&hours)));
    }
    if elsewhere > seen {
        sentences.push("Most of the weekly use rose between the app's turns: in a terminal, or elsewhere.".into());
    }

    json!({
        "fiveHour": {"opened": opened, "avgPeak": avg_peak, "hitLimit": hit},
        "weekly": weekly,
        "daily": pace["daily"],
        "dailyAvgPct": pace["dailyAvgPct"],
        "projectedWeekPct": pace["projectedWeekPct"],
        "headroomPct": pace["headroomPct"],
        "byWeekday": by_weekday,
        "byHour": by_hour,
        "elsewhere": elsewhere,
        "sentences": sentences,
    })
}

fn local_date(ms: i64) -> NaiveDate {
    Local.timestamp_millis_opt(ms).single().unwrap_or_else(Local::now).date_naive()
}

fn local_slot(ms: i64) -> (usize, usize) {
    let t = Local.timestamp_millis_opt(ms).single().unwrap_or_else(Local::now);
    (t.weekday().num_days_from_monday() as usize, t.hour() as usize)
}

async fn samples_since(db: &SqlitePool, since_ms: i64) -> AppResult<Vec<Sample>> {
    Ok(sqlx::query_as(&format!("SELECT {SAMPLE_COLS} FROM plan_usage_samples WHERE seen_at >= ?1 ORDER BY seen_at"))
        .bind(since_ms)
        .fetch_all(db)
        .await?)
}

fn by_cli(samples: Vec<Sample>) -> std::collections::BTreeMap<String, Vec<Sample>> {
    let mut out: std::collections::BTreeMap<String, Vec<Sample>> = Default::default();
    for s in samples {
        out.entry(s.cli.clone()).or_default().push(s);
    }
    out
}

/// `{claude: {fiveHour, weekly, byWeekday, byHour, elsewhere, sentences}}`
/// over everything kept.
pub async fn trends(db: &SqlitePool) -> AppResult<Value> {
    let now = now_ts();
    let mut out = Map::new();
    for (cli, samples) in by_cli(samples_since(db, 0).await?) {
        let mut t = trends_of(&samples, now, &local_slot, &local_date);
        t["nudge"] = nudge(db, &cli, &t).await?;
        out.insert(cli, t);
    }
    Ok(Value::Object(out))
}

/// The prompts the unused-plan nudge offers for its night run.
const TEMPLATES: [(&str, &str); 3] = [
    ("Next task in the plan", "Work on the next unchecked task in this project's plan, commit, don't push."),
    ("Fix failing tests", "Run the tests and fix what fails."),
    ("Review today's changes", "Review today's changes and write notes."),
];

fn cli_label(cli: &str) -> &str {
    match cli {
        "claude" => "Claude Code",
        "codex" => "Codex",
        other => other,
    }
}

/// The quietest hour from midnight to 5am in the hour profile; 2am on a tie,
/// since a 5-hour window opened then resets by 7am.
fn quiet_hour(by_hour: &Value) -> usize {
    let at = |h: usize| by_hour[h].as_f64().unwrap_or(0.0);
    [2, 3, 1, 4, 0, 5].into_iter().min_by(|a, b| at(*a).total_cmp(&at(*b))).unwrap_or(2)
}

const SNOOZE_KEY: &str = "usage_nudge_snooze";

async fn snoozes(db: &SqlitePool) -> Value {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?1")
        .bind(SNOOZE_KEY)
        .fetch_optional(db)
        .await
        .ok()
        .flatten();
    raw.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_else(|| json!({}))
}

/// Hide `cli`'s nudge until its weekly reset at `resets_at` (unix s).
async fn snooze(db: &SqlitePool, cli: &str, resets_at: i64) -> AppResult<()> {
    let mut all = snoozes(db).await;
    all[cli] = json!(resets_at);
    sqlx::query("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
        .bind(SNOOZE_KEY)
        .bind(all.to_string())
        .execute(db)
        .await?;
    Ok(())
}

/// `POST /api/usage/nudge/dismiss {cli}`: no nudge for `cli` until its weekly reset.
pub async fn dismiss(db: &SqlitePool, cli: &str) -> AppResult<Value> {
    let resets_at: Option<i64> = sqlx::query_scalar(
        "SELECT resets_at FROM plan_usage_samples WHERE cli = ?1 AND window = 'seven_day' ORDER BY seen_at DESC LIMIT 1",
    )
    .bind(cli)
    .fetch_optional(db)
    .await?;
    let resets_at = resets_at.ok_or_else(|| crate::error::AppError::NotFound(format!("weekly plan use for {cli}")))?;
    snooze(db, cli, resets_at).await?;
    Ok(json!({"cli": cli, "snoozedUntil": resets_at}))
}

/// "Your plan is going unused": when at least `usageNudgeUnusedPct` (30) of
/// the weekly plan is projected unused with 12 h or more to the reset, no
/// enabled run on a zone of this CLI fires before it, and it wasn't dismissed
/// this week. Carries a ready `suggestedRun` for `POST /api/schedules`.
async fn nudge(db: &SqlitePool, cli: &str, t: &Value) -> AppResult<Value> {
    let setting = |k| crate::limit_resume::app_setting(db, k);
    if setting("usageNudge").await.as_bool() == Some(false) {
        return Ok(Value::Null);
    }
    let w = &t["weekly"];
    // What the daily average leaves at the reset (BT 6), else this week's straight-line pace.
    let unused = t["headroomPct"].as_f64().map(|h| h / 100.0).or(w["unused"].as_f64());
    let (Some(unused), Some(resets_at), Some(ms_left)) = (unused, w["resetsAt"].as_i64(), w["msLeft"].as_i64()) else {
        return Ok(Value::Null);
    };
    let min = setting("usageNudgeUnusedPct").await.as_f64().unwrap_or(30.0) / 100.0;
    if unused < min || ms_left < 12 * HOUR_MS || snoozes(db).await[cli].as_i64() >= Some(resets_at) {
        return Ok(Value::Null);
    }
    let providers: Vec<(String, String)> = sqlx::query_as("SELECT id, base_url FROM providers").fetch_all(db).await?;
    let ids: Vec<String> = providers
        .into_iter()
        .filter(|(_, url)| url.trim().trim_end_matches('/').eq_ignore_ascii_case(&format!("cli://{cli}")))
        .map(|(id, _)| id)
        .collect();
    let ids = serde_json::to_string(&ids)?;
    // shortcut: a run with no zone (the default zone) isn't counted, even on this CLI.
    let planned: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM scheduled_runs r JOIN zones z ON z.id = r.zone_id
          WHERE r.enabled = 1 AND r.next_run_at < ?1 AND z.provider_id IN (SELECT value FROM json_each(?2))",
    )
    .bind(resets_at * 1000)
    .bind(&ids)
    .fetch_one(db)
    .await?;
    if planned > 0 {
        return Ok(Value::Null);
    }
    // The zone used most on this CLI, else any on it; none means nowhere to run.
    let zone_id: Option<String> = sqlx::query_scalar(
        "SELECT z.id FROM zones z WHERE z.provider_id IN (SELECT value FROM json_each(?1))
          ORDER BY (SELECT COALESCE(SUM(input_tokens + output_tokens), 0) FROM usage_daily d WHERE d.zone_id = z.id) DESC
          LIMIT 1",
    )
    .bind(&ids)
    .fetch_optional(db)
    .await?;
    let Some(zone_id) = zone_id else { return Ok(Value::Null) };
    let project_id: Option<String> = sqlx::query_scalar(
        "SELECT id FROM projects WHERE COALESCE(directory, '') <> '' AND archived_at IS NULL AND deleting_at IS NULL ORDER BY updated_at DESC LIMIT 1",
    )
    .fetch_optional(db)
    .await?;
    let hour = quiet_hour(&t["byHour"]);
    let ampm = match hour {
        0 => "midnight".to_string(),
        h => format!("{h}am"),
    };
    let label = cli_label(cli);
    Ok(json!({
        "cli": cli,
        "unusedPct": pct(unused),
        "dailyAvgPct": t["dailyAvgPct"],
        "projectedWeekPct": t["projectedWeekPct"],
        "resetsAt": resets_at,
        "timeOfDay": format!("{hour:02}:00"),
        "sentence": format!("About {}% of this week's {label} plan will go unused. Set up a run for {ampm}?", pct(unused)),
        "templates": TEMPLATES.iter().map(|(name, prompt)| json!({"name": name, "prompt": prompt})).collect::<Vec<_>>(),
        "suggestedRun": {
            "name": format!("Night run on the {label} plan"),
            "prompt": TEMPLATES[0].1,
            "target": "new_chat",
            "zoneId": zone_id,
            "projectId": project_id,
            "repeat": "daily",
            "timeOfDay": format!("{hour:02}:00"),
            "enabled": true,
        },
    }))
}

#[derive(Debug, Default, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct DailyRow {
    pub day: String,
    pub provider_id: String,
    pub provider_name: Option<String>,
    pub zone_id: String,
    pub zone_name: Option<String>,
    pub model: String,
    pub requests: i64,
    pub input_tokens: i64,
    pub cached_input_tokens: i64,
    pub output_tokens: i64,
    /// Of `input_tokens`, those written to the cache, and of those the ones kept for an hour.
    pub cache_write_tokens: i64,
    pub cache_write_1h_tokens: i64,
    #[serde(skip)]
    pub reported_cost_micros: Option<i64>,
    #[serde(skip)]
    pub base_url: Option<String>,
    /// Dollars: what the provider reported, else priced from `modelPrices`, else nothing for a model of the user's own.
    #[sqlx(default)]
    pub cost: Option<f64>,
    /// `reported`, `price`, `free` ([`free`]), or null when none is known.
    #[sqlx(default)]
    pub cost_source: Option<String>,
}

/// A model on the user's own computer or network costs nothing, unless it has a price.
fn free(base_url: Option<&str>) -> bool {
    base_url.is_some_and(crate::llm::context_window::is_private_host)
}

/// A row's cost: the provider's own figure wins; else `modelPrices[model]`
/// (dollars per million tokens: input, cachedInput, cacheWrite, cacheWrite1h,
/// output) prices the tokens, so fixing a price re-prices history. Cached reads
/// and cache writes are part of the input. A write without its own price costs
/// what Anthropic charges: 1.25× input for 5 minutes, 2× for an hour. With no price, [`free`] or not known.
fn priced(row: &DailyRow, prices: &Value) -> (Option<f64>, Option<&'static str>) {
    if let Some(m) = row.reported_cost_micros {
        return (Some(m as f64 / 1e6), Some("reported"));
    }
    let p = &prices[&row.model];
    // `modelPrices` is written as a whole by the API, unchecked: a negative price is no price.
    let num = |k: &str| p[k].as_f64().filter(|n| *n >= 0.0);
    let (Some(input), Some(output)) = (num("input"), num("output")) else {
        return if free(row.base_url.as_deref()) { (Some(0.0), Some("free")) } else { (None, None) };
    };
    let cached_price = num("cachedInput").unwrap_or(input);
    let write = num("cacheWrite").unwrap_or(input * 1.25);
    let write_1h = num("cacheWrite1h").unwrap_or(input * 2.0);
    let writes_1h = row.cache_write_1h_tokens.max(0) as f64;
    let writes = (row.cache_write_tokens as f64 - writes_1h).max(0.0);
    let plain = (row.input_tokens - row.cached_input_tokens - row.cache_write_tokens).max(0) as f64;
    let cost = (plain * input
        + row.cached_input_tokens as f64 * cached_price
        + writes * write
        + writes_1h * write_1h
        + row.output_tokens as f64 * output)
        / 1e6;
    (Some(cost), Some("price"))
}

/// What chats have cost together, and their tokens.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Cost {
    pub micros: i64,
    pub tokens: i64,
    /// Some of it has no price, so `micros` is the least it cost.
    pub unpriced: bool,
}

impl Cost {
    pub fn usd(&self) -> f64 {
        self.micros as f64 / 1e6
    }
    /// Dollars, unless nothing says what any of it cost.
    pub fn known(&self) -> Option<i64> {
        (!self.unpriced || self.micros > 0).then_some(self.micros)
    }
    /// "$1.20", "$1.20+" when some of it has no price, "not priced" when none has.
    pub fn words(&self) -> String {
        match (self.known(), self.unpriced) {
            (None, _) => "not priced".into(),
            (_, more) => format!("${:.2}{}", self.usd(), if more { "+" } else { "" }),
        }
    }
}

/// What one chat used: in all (`model` null), or of one model with or without a cost from the provider.
#[derive(sqlx::FromRow)]
struct Part {
    chat_id: String,
    input: i64,
    cached: i64,
    output: i64,
    writes: i64,
    writes_1h: i64,
    reported: Option<i64>,
    model: Option<String>,
    base_url: Option<String>,
}

impl Part {
    fn cost_at(&self, prices: &Value, model: &str) -> Option<i64> {
        crate::tools::lead::priced(prices, model, self.input, self.cached, (self.writes, self.writes_1h), self.output).map(|d| (d * 1e6).round() as i64)
    }
}

/// What these chats have cost: every request at what its provider said, else its tokens at the price of the model that
/// answered (`modelPrices`). A model on the user's own computer or network without a price is free. The one count for
/// goals, Compete and automations, and so for their limits.
/// shortcut: what a chat used before 0.23.13, or with the history off before migration 805, is priced at the model it is on now: nothing says which it was.
pub async fn cost_of(db: &SqlitePool, chats: &[String]) -> Cost {
    add_up(db, chats, true).await
}

/// What one request outside any chat cost, counted as `cost_of` does. With no word of its tokens, that is not known.
pub(crate) async fn cost_of_one(db: &SqlitePool, base_url: &str, model: &str, usage: Option<&crate::llm::types::Usage>) -> Cost {
    let Some(u) = usage else { return Cost { unpriced: !free(Some(base_url)), ..Default::default() } };
    let prices = crate::limit_resume::app_setting(db, "modelPrices").await;
    let usd = u.cost.or_else(|| crate::tools::lead::priced(&prices, model, u.prompt_tokens, u.cached_prompt_tokens(), u.cache_write_tokens(), u.completion_tokens));
    Cost { micros: usd.map_or(0, |d| (d * 1e6).round() as i64), tokens: u.prompt_tokens + u.completion_tokens, unpriced: usd.is_none() && !free(Some(base_url)) }
}

/// How much more `cost_of` says than it did before it knew the model of each part.
pub(crate) async fn moved_by(db: &SqlitePool, chats: &[String]) -> i64 {
    cost_of(db, chats).await.micros - add_up(db, chats, false).await.micros
}

async fn add_up(db: &SqlitePool, chats: &[String], by_model: bool) -> Cost {
    // One statement, so that a request booked meanwhile is in both or in neither.
    let rows: Vec<Part> = sqlx::query_as(
        "SELECT chat_id, input_tokens AS input, cached_input_tokens AS cached, output_tokens AS output, COALESCE(cache_write_tokens, 0) AS writes,
                COALESCE(cache_write_1h_tokens, 0) AS writes_1h, reported_cost_micros AS reported, NULL AS model, NULL AS base_url
           FROM chat_usage WHERE chat_id IN (SELECT value FROM json_each(?1))
         UNION ALL
         SELECT chat_id, SUM(input_tokens), SUM(cached_input_tokens), SUM(output_tokens), SUM(cache_write_tokens), SUM(cache_write_1h_tokens),
                SUM(reported_cost_micros), model, (SELECT base_url FROM providers WHERE id = provider_id)
           FROM usage_daily_chat WHERE ?2 AND chat_id IN (SELECT value FROM json_each(?1))
          GROUP BY chat_id, provider_id, model, reported",
    )
    .bind(json!(chats).to_string())
    .bind(by_model)
    .fetch_all(db)
    .await
    .unwrap_or_default();
    let prices = crate::limit_resume::app_setting(db, "modelPrices").await;
    let (parts, totals): (Vec<Part>, Vec<Part>) = rows.into_iter().partition(|p| p.model.is_some());
    let mut all = Cost::default();
    // What the record doesn't have of each chat, and what is reported in it.
    let mut rest: std::collections::HashMap<String, (Part, Option<i64>)> = Default::default();
    for t in totals {
        all.tokens += t.input + t.output;
        rest.insert(t.chat_id.clone(), (t, None));
    }
    for p in parts {
        let Some((t, reported)) = rest.get_mut(&p.chat_id) else { continue };
        for (of, less) in [(&mut t.input, p.input), (&mut t.cached, p.cached), (&mut t.output, p.output), (&mut t.writes, p.writes), (&mut t.writes_1h, p.writes_1h)] {
            *of = (*of - less).max(0);
        }
        if let Some(r) = p.reported {
            all.micros += r;
            *reported = Some(reported.unwrap_or(0) + r);
        } else if p.input + p.output > 0 {
            match p.cost_at(&prices, p.model.as_deref().unwrap_or("")) {
                Some(m) => all.micros += m,
                None => all.unpriced |= !free(p.base_url.as_deref()),
            }
        }
    }
    for (chat, (t, booked)) in rest {
        // Some of the rest was reported: which of its tokens isn't known, so that is taken for all of it.
        if let Some(r) = t.reported.filter(|r| booked.is_none_or(|b| *r > b)) {
            all.micros += r - booked.unwrap_or(0);
            continue;
        }
        if t.input + t.output == 0 {
            continue;
        }
        let on = crate::commands::messages::effective_zone_and_provider(db, &chat).await.ok();
        match on.as_ref().and_then(|(zone, _)| t.cost_at(&prices, &zone.model)) {
            Some(m) => all.micros += m,
            None => all.unpriced |= !free(on.as_ref().map(|(_, p)| p.base_url.as_str())),
        }
    }
    all
}

/// Once, after the update that prices each part of a chat at its own model (migration 805 leaves word when something is at
/// work): a goal or a run under a limit goes on from the sum it had. Neither stops for the update nor gets more to spend.
pub async fn keep_sums(db: &SqlitePool) -> AppResult<()> {
    let due: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM settings WHERE key = 'costs_by_model')").fetch_one(db).await?;
    if !due {
        return Ok(());
    }
    let goals = crate::goals::kept_sums(db).await?;
    let runs = crate::triggers::kept_sums(db).await?;
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    for (id, uncounted) in goals {
        sqlx::query("UPDATE goals SET uncounted_micros = ?2 WHERE id = ?1").bind(id).bind(uncounted).execute(&mut *tx).await?;
    }
    for (id, path, micros) in runs {
        sqlx::query("UPDATE trigger_runs SET steps_log = json_set(steps_log, ?2, ?3) WHERE id = ?1").bind(id).bind(path).bind(micros).execute(&mut *tx).await?;
    }
    sqlx::query("DELETE FROM settings WHERE key = 'costs_by_model'").execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

/// The last `days` days: `{since, plans: {claude: {samples, windows}}, daily}`.
/// `since` is the first day anything was recorded (history starts at 0.23.3).
pub async fn history(db: &SqlitePool, days: i64) -> AppResult<Value> {
    let from = now_ts() - days.clamp(1, 366) * 24 * HOUR_MS;
    let mut plans = Map::new();
    for (cli, samples) in by_cli(samples_since(db, from).await?) {
        let windows = windows_of(&samples);
        plans.insert(cli, json!({"samples": samples, "windows": windows}));
    }
    let mut daily: Vec<DailyRow> = sqlx::query_as(
        "SELECT d.day, d.provider_id, p.name AS provider_name, d.zone_id, z.name AS zone_name, d.model,
                d.requests, d.input_tokens, d.cached_input_tokens, d.output_tokens, d.reported_cost_micros,
                d.cache_write_tokens, d.cache_write_1h_tokens, p.base_url
           FROM usage_daily d
           LEFT JOIN providers p ON p.id = d.provider_id
           LEFT JOIN zones z ON z.id = d.zone_id
          WHERE d.day >= ?1
          ORDER BY d.day, d.provider_id, d.zone_id, d.model",
    )
    .bind(local_day(from))
    .fetch_all(db)
    .await?;
    let prices = crate::limit_resume::app_setting(db, "modelPrices").await;
    for row in &mut daily {
        let (cost, source) = priced(row, &prices);
        (row.cost, row.cost_source) = (cost, source.map(str::to_string));
    }
    let first_day: Option<String> = sqlx::query_scalar("SELECT MIN(day) FROM usage_daily").fetch_one(db).await?;
    let first_sample: Option<i64> = sqlx::query_scalar("SELECT MIN(seen_at) FROM plan_usage_samples").fetch_one(db).await?;
    let since = [first_day, first_sample.map(local_day)].into_iter().flatten().min();
    Ok(json!({"today": local_day(now_ts()), "since": since, "plans": plans, "daily": daily}))
}

#[tauri::command(root = "crate")]
pub async fn usage_history(state: State<'_, AppState>, days: Option<i64>) -> AppResult<Value> {
    history(&state.db, days.unwrap_or(30)).await
}

#[tauri::command(root = "crate")]
pub async fn usage_trends(state: State<'_, AppState>) -> AppResult<Value> {
    trends(&state.db).await
}

#[tauri::command(root = "crate")]
pub async fn usage_nudge_dismiss(state: State<'_, AppState>, cli: String) -> AppResult<Value> {
    dismiss(&state.db, &cli).await
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_796_180_000_000;

    async fn db() -> SqlitePool {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        db
    }

    fn report(five: f64, week: f64, status: &str, seen: i64) -> Value {
        json!({"claude": {"status": status, "seenAt": seen, "unifiedWindows": {
            "five_hour": {"utilization": five, "resetsAt": 1_796_183_400, "status": status},
            "seven_day": {"utilization": week, "resetsAt": 1_796_324_400, "status": "allowed"}}}})
    }

    async fn count(db: &SqlitePool) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM plan_usage_samples").fetch_one(db).await.unwrap()
    }

    fn s(window: &str, u: f64, resets: i64, status: &str, seen: i64) -> Sample {
        Sample { cli: "claude".into(), window: window.into(), utilization: u, resets_at: resets, status: status.into(), seen_at: seen }
    }

    #[tokio::test]
    async fn usage_by_project_adds_up_to_the_total() {
        let db = db().await;
        sqlx::query("INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p', 'Garden', 0, 0)").execute(&db).await.unwrap();
        for (id, project) in [("a", Some("p")), ("b", None)] {
            sqlx::query("INSERT INTO chats (id, title, project_id, created_at, updated_at) VALUES (?1, 't', ?2, 0, 0)").bind(id).bind(project).execute(&db).await.unwrap();
        }
        for (chat, model, input, output, cost) in [("a", "m", 100, 10, Some(0.002)), ("a", "plan", 100, 10, None), ("b", "m", 30, 3, None), ("gone", "m", 5, 1, None)] {
            record_daily(&db, chat, None, "p1", model, input, 0, (0, 0), output, cost).await;
            record_by_chat(&mut db.acquire().await.unwrap(), &day_kept(&db).await, chat, "p1", model, input, 0, (0, 0), output, cost).await.unwrap();
        }
        // Kept without a day: of no day asked about, nor the first.
        record_by_chat(&mut db.acquire().await.unwrap(), "", "a", "p1", "m", 9, 0, (0, 0), 9, None).await.unwrap();
        let out = by_project(&db, Some(30)).await.unwrap();
        let rows = out["projects"].as_array().unwrap();
        assert_eq!((rows.len(), rows[0]["name"].as_str(), rows[0]["tokens"].as_i64()), (2, Some("Garden"), Some(220)));
        assert_eq!((rows[0]["cost"].as_f64(), rows[0]["unpriced"].as_bool()), (Some(0.002), Some(true)));
        assert!(rows[1]["projectId"].is_null() && rows[1]["cost"].is_null(), "no cost is shown where none is known");
        assert_eq!(out["since"], local_day(now_ts()));
        let total: i64 = sqlx::query_scalar("SELECT SUM(input_tokens + output_tokens) FROM usage_daily").fetch_one(&db).await.unwrap();
        assert_eq!(rows.iter().map(|r| r["tokens"].as_i64().unwrap()).sum::<i64>(), total);

    }

    /// As goals and shared chats count it: nothing for a model of one's own, unless it has a price or says what it cost.
    #[tokio::test]
    async fn a_model_of_ones_own_without_a_price_is_free() {
        let db = db().await;
        for (id, url) in [("home", "http://127.0.0.1:1234/v1"), ("lan", "http://192.168.1.20:11434/v1"), ("cloud", "https://api.example.com/v1")] {
            sqlx::query("INSERT INTO providers (id, name, base_url, created_at) VALUES (?1, ?1, ?2, 0)").bind(id).bind(url).execute(&db).await.unwrap();
        }
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"modelPrices\":{\"dear\":{\"input\":2,\"output\":2}}}') ON CONFLICT(key) DO UPDATE SET value = excluded.value").execute(&db).await.unwrap();
        for (i, (on, model, cost)) in [("home", "m", None), ("lan", "m", None), ("cloud", "m", None), ("gone", "m", None), ("home", "dear", None), ("home", "says", Some(0.5))].into_iter().enumerate() {
            let (chat, project) = (format!("c{i}"), format!("p{i}"));
            sqlx::query("INSERT INTO projects (id, name, created_at, updated_at) VALUES (?1, ?1, 0, 0)").bind(&project).execute(&db).await.unwrap();
            sqlx::query("INSERT INTO chats (id, title, project_id, created_at, updated_at) VALUES (?1, 't', ?2, 0, 0)").bind(&chat).bind(&project).execute(&db).await.unwrap();
            record_daily(&db, &chat, None, on, model, 500_000, 0, (0, 0), 500_000, cost).await;
            record_by_chat(&mut db.acquire().await.unwrap(), &day_kept(&db).await, &chat, on, model, 500_000, 0, (0, 0), 500_000, cost).await.unwrap();
        }
        let h = history(&db, 30).await.unwrap();
        let row = |on: &str, model: &str| h["daily"].as_array().unwrap().iter().find(|d| d["providerId"] == on && d["model"] == model).map(|d| (d["cost"].as_f64(), d["costSource"].as_str())).unwrap();
        assert_eq!([row("home", "m"), row("lan", "m")], [(Some(0.0), Some("free")); 2]);
        assert_eq!([row("cloud", "m"), row("gone", "m")], [(None, None); 2]);
        assert_eq!([row("home", "dear"), row("home", "says")], [(Some(2.0), Some("price")), (Some(0.5), Some("reported"))]);
        sqlx::query("UPDATE chats SET project_id = 'p1' WHERE id = 'c3'").execute(&db).await.unwrap(); // one free, one not known
        let all = by_project(&db, Some(30)).await.unwrap();
        let project = |id: &str| all["projects"].as_array().unwrap().iter().find(|p| p["projectId"] == id).map(|p| (p["cost"].as_f64(), p["unpriced"] == true)).unwrap();
        assert_eq!(["p0", "p1", "p2", "p4", "p5"].map(project), [(Some(0.0), false), (None, true), (None, true), (Some(2.0), false), (Some(0.5), false)]);
    }

    #[tokio::test]
    async fn all_time_by_project_prices_what_is_kept_by_model() {
        let db = models().await;
        let all = || async { by_project(&db, None).await.unwrap()["projects"][0].clone() };
        ask(&db, "dear", 1_000_000, None).await;
        sqlx::query("UPDATE usage_daily_chat SET day = ''").execute(&db).await.unwrap(); // its days are gone
        ask(&db, "says", 1_000_000, Some(0.5)).await;
        assert_eq!(all().await, json!({ "projectId": null, "name": null, "tokens": 2_000_000, "cost": 10.5, "unpriced": false }));
        // From before the record: its tokens count, and only what the provider said of its cost.
        sqlx::query("UPDATE chat_usage SET input_tokens = input_tokens + 7").execute(&db).await.unwrap();
        assert_eq!(all().await, json!({ "projectId": null, "name": null, "tokens": 2_000_007, "cost": 10.5, "unpriced": true }));
        sqlx::query("UPDATE chat_usage SET reported_cost_micros = reported_cost_micros + 250000").execute(&db).await.unwrap();
        assert_eq!(all().await, json!({ "projectId": null, "name": null, "tokens": 2_000_007, "cost": 10.75, "unpriced": false }));
    }

    #[tokio::test]
    async fn the_sampler_skips_an_unchanged_reading_and_writes_a_changed_one() {
        let db = db().await;
        sample_from(&db, &report(0.2, 0.4, "allowed", NOW)).await.unwrap();
        assert_eq!(count(&db).await, 2);
        // Same reading, seen again later: nothing new.
        sample_from(&db, &report(0.2, 0.4, "allowed", NOW + 1000)).await.unwrap();
        assert_eq!(count(&db).await, 2);
        // The 5-hour use moved, the weekly didn't: one row.
        sample_from(&db, &report(0.3, 0.4, "allowed", NOW + 2000)).await.unwrap();
        assert_eq!(count(&db).await, 3);
        // A status change alone is a row (a limit hit).
        sample_from(&db, &report(0.3, 0.4, "rejected", NOW + 3000)).await.unwrap();
        assert_eq!(count(&db).await, 4);
    }

    /// Older Codex says "resets in 600 seconds", so the time worked out from it moves a little with every answer.
    #[tokio::test]
    async fn a_reset_that_wobbles_is_one_window() {
        let db = db().await;
        for i in 0..5 {
            let mut r = report(0.1 * i as f64, 0.4, "allowed", NOW + i * 60_000);
            r["claude"]["unifiedWindows"]["five_hour"]["resetsAt"] = json!(1_796_183_400 + i * 2);
            sample_from(&db, &r).await.unwrap();
        }
        let windows = |all: Vec<(String, Vec<Sample>)>| windows_of(&all[0].1).iter().filter(|w| w.window == "five_hour").count();
        let samples = || async { by_cli(samples_since(&db, 0).await.unwrap()).into_iter().collect::<Vec<_>>() };
        assert_eq!(windows(samples().await), 1);
        let mut next = report(0.0, 0.4, "allowed", NOW + 6 * HOUR_MS);
        next["claude"]["unifiedWindows"]["five_hour"]["resetsAt"] = json!(1_796_183_400 + 5 * 3600);
        sample_from(&db, &next).await.unwrap();
        assert_eq!(windows(samples().await), 2);
    }

    #[test]
    fn the_first_day_is_right_when_the_clocks_change() {
        let nz = chrono_tz::Pacific::Auckland;
        let at = |s: &str| nz.from_local_datetime(&chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()).unwrap().timestamp_millis();
        // Spring forward on 27 September 2026 (a 23-hour day), back on 5 April (25 hours).
        assert_eq!(day_before(&nz, at("2026-09-28 00:30"), 1), "2026-09-27");
        assert_eq!(day_before(&nz, at("2026-04-05 23:30"), 1), "2026-04-04");
        assert_eq!(day_before(&nz, at("2026-04-05 23:30"), 0), "2026-04-05");
    }

    #[tokio::test]
    async fn history_off_writes_nothing() {
        let db = db().await;
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"usageHistory\":false}')")
            .execute(&db)
            .await
            .unwrap();
        sample_from(&db, &report(0.2, 0.4, "allowed", NOW)).await.unwrap();
        record_daily(&db, "c1", None, "p1", "m", 100, 10, (0, 0), 5, None).await;
        assert_eq!(count(&db).await, 0);
        let daily: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM usage_daily").fetch_one(&db).await.unwrap();
        assert_eq!(daily, 0);
    }

    /// Turning recording off still lets old rows age out (bug sweep 5).
    #[tokio::test]
    async fn history_off_still_prunes() {
        let db = db().await;
        sqlx::query("INSERT INTO plan_usage_samples VALUES ('claude', 'seven_day', 0.1, 1, 'allowed', ?1)")
            .bind(NOW - 100 * 24 * HOUR_MS)
            .execute(&db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"usageHistory\":false}')")
            .execute(&db)
            .await
            .unwrap();
        sample_from(&db, &report(0.2, 0.4, "allowed", NOW)).await.unwrap();
        prune(&db, NOW).await.unwrap();
        assert_eq!(count(&db).await, 0);
    }

    #[tokio::test]
    async fn prune_keeps_the_retention_window() {
        let db = db().await;
        let day = 24 * HOUR_MS;
        sample_from(&db, &report(0.1, 0.1, "allowed", NOW - 91 * day)).await.unwrap();
        sample_from(&db, &report(0.2, 0.2, "allowed", NOW - 89 * day)).await.unwrap();
        for d in [local_day(NOW - 91 * day), local_day(NOW - 89 * day)] {
            sqlx::query("INSERT INTO usage_daily (day, provider_id, model) VALUES (?1, 'p', 'm')").bind(d).execute(&db).await.unwrap();
        }
        prune(&db, NOW).await.unwrap();
        assert_eq!(count(&db).await, 2);
        let days: Vec<String> = sqlx::query_scalar("SELECT day FROM usage_daily").fetch_all(&db).await.unwrap();
        assert_eq!(days, vec![local_day(NOW - 89 * day)]);
    }

    #[tokio::test]
    async fn daily_rows_add_up_per_day_zone_and_model() {
        let db = db().await;
        sqlx::query("INSERT INTO providers (id, name, base_url, created_at) VALUES ('p1', 'Mock', 'http://x', 0)").execute(&db).await.unwrap();
        record_daily(&db, "c1", None, "p1", "m", 100, 10, (0, 0), 5, None).await;
        record_daily(&db, "c1", None, "p1", "m", 50, 0, (0, 0), 5, None).await;
        record_daily(&db, "c1", None, "p1", "other", 1, 0, (0, 0), 1, None).await;
        let h = history(&db, 30).await.unwrap();
        let daily = h["daily"].as_array().unwrap();
        assert_eq!(daily.len(), 2);
        assert_eq!(daily[0]["model"], "m");
        assert_eq!(daily[0]["requests"], 2);
        assert_eq!(daily[0]["inputTokens"], 150);
        assert_eq!(daily[0]["cachedInputTokens"], 10);
        assert_eq!(daily[0]["outputTokens"], 10);
        assert_eq!(daily[0]["providerName"], "Mock");
        assert_eq!(daily[0]["zoneId"], "");
        assert_eq!(h["since"], local_day(now_ts()));
        assert_eq!(h["today"], local_day(now_ts()), "a phone abroad has another date");
    }

    /// A perspective or ask_zone turn runs in the chat but on another zone:
    /// its tokens are that zone's, not the chat's primary's (bug sweep 5).
    #[tokio::test]
    async fn a_turn_on_another_zone_is_booked_to_that_zone() {
        let db = db().await;
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('primary', 'P', 'm', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES ('c1', 't', 'primary', 0, 0)").execute(&db).await.unwrap();
        record_daily(&db, "c1", None, "p1", "m", 1, 0, (0, 0), 1, None).await;
        record_daily(&db, "c1", Some("persp"), "p1", "m", 1, 0, (0, 0), 1, None).await;
        let zones: Vec<String> = sqlx::query_scalar("SELECT zone_id FROM usage_daily ORDER BY zone_id").fetch_all(&db).await.unwrap();
        assert_eq!(zones, vec!["persp", "primary"]);
    }

    #[tokio::test]
    async fn restore_rebuilds_the_report_from_the_latest_samples() {
        let db = db().await;
        sample_from(&db, &report(0.2, 0.4, "allowed", NOW)).await.unwrap();
        sample_from(&db, &report(1.0, 0.5, "rejected", NOW + 1000)).await.unwrap();
        let rows: Vec<Sample> = sqlx::query_as(&format!(
            "SELECT {SAMPLE_COLS} FROM plan_usage_samples s
              WHERE seen_at = (SELECT MAX(seen_at) FROM plan_usage_samples t WHERE t.cli = s.cli AND t.window = s.window)"
        ))
        .fetch_all(&db)
        .await
        .unwrap();
        let info = &restored(&rows)["claude"];
        assert_eq!(info["status"], "rejected");
        assert_eq!(info["seenAt"], NOW + 1000);
        assert_eq!(info["unifiedWindows"]["five_hour"]["utilization"], 1.0);
        assert_eq!(info["unifiedWindows"]["seven_day"]["utilization"], 0.5);
        // The limit logic reads it as it would the live report.
        assert_eq!(crate::limit_resume::limited_until(Some(info), NOW), Some(1_796_183_400_000));
    }

    #[test]
    fn window_peaks_and_limit_hits() {
        let samples = [
            s("five_hour", 0.2, 100, "allowed", 1),
            s("five_hour", 0.6, 100, "allowed", 2),
            s("five_hour", 1.0, 100, "rejected", 3),
            s("five_hour", 0.3, 200, "allowed", 4),
            s("seven_day", 0.4, 900, "allowed", 4),
        ];
        let w = windows_of(&samples);
        assert_eq!(w.len(), 3);
        assert_eq!((w[0].resets_at, w[0].peak, w[0].hit_limit), (100, 1.0, true));
        assert_eq!((w[1].resets_at, w[1].peak, w[1].hit_limit), (200, 0.3, false));
        assert_eq!(w[2].window, "seven_day");
    }

    #[test]
    fn weekly_projection_at_zero_mid_week_and_at_reset() {
        let reset_s = (NOW + WEEK_MS / 2) / 1000; // half the week gone
        let mid = s("seven_day", 0.25, reset_s, "allowed", NOW);
        let w = weekly(&[&mid], NOW);
        assert!((w["projected"].as_f64().unwrap() - 0.5).abs() < 1e-9);
        assert!((w["unused"].as_f64().unwrap() - 0.5).abs() < 1e-9);
        let zero = s("seven_day", 0.0, reset_s, "allowed", NOW);
        assert_eq!(weekly(&[&zero], NOW)["unused"], 1.0);
        // Over pace: nothing unused, never below 0.
        let hot = s("seven_day", 0.8, reset_s, "allowed", NOW);
        assert_eq!(weekly(&[&hot], NOW)["unused"], 0.0);
        // At the reset the week is over: the report no longer counts.
        let done = s("seven_day", 0.3, NOW / 1000, "allowed", NOW - 1000);
        assert_eq!(weekly(&[&done], NOW), Value::Null);
    }

    #[test]
    fn the_profile_ignores_falls_and_rises_after_a_gap() {
        let slot = |ms: i64| (((ms / HOUR_MS) / 24 % 7) as usize, (ms / HOUR_MS % 24) as usize);
        let t = 30 * 24 * HOUR_MS; // a Monday-aligned origin for `slot`: day 2
        let samples = [
            s("seven_day", 0.10, 900, "allowed", t),
            s("seven_day", 0.15, 900, "allowed", t + HOUR_MS / 2), // +5% at hour 0
            s("seven_day", 0.30, 900, "allowed", t + 5 * HOUR_MS), // +15% after a gap: elsewhere
            s("seven_day", 0.02, 1500, "allowed", t + 5 * HOUR_MS + 60_000), // new week, from 0: +2% at hour 5
            s("seven_day", 0.01, 1500, "allowed", t + 6 * HOUR_MS), // fall: ignored
        ];
        let refs: Vec<&Sample> = samples.iter().collect();
        let (days, hours, elsewhere) = profile(&refs, &slot);
        assert!((hours[0] - 0.05).abs() < 1e-9);
        assert!((hours[5] - 0.02).abs() < 1e-9);
        assert!((elsewhere - 0.15).abs() < 1e-9);
        assert!((days.iter().sum::<f64>() - 0.07).abs() < 1e-9);
    }

    fn utc_day(ms: i64) -> NaiveDate {
        chrono::DateTime::from_timestamp_millis(ms).unwrap().date_naive()
    }

    #[test]
    fn the_daily_average_adapts_across_days_and_projects_the_week() {
        // NOW is 02:53 UTC; days run in UTC here. A week reset 2.5 days from now.
        let reset_s = (NOW + 60 * HOUR_MS) / 1000;
        let at = |days_ago: i64, u: f64| s("seven_day", u, reset_s, "allowed", NOW - days_ago * DAY_MS);
        // History starts 4 days ago at 10% (that day is partial: left out), then +10, +10, +30 over three days, +5 today.
        let samples = [at(4, 0.10), at(3, 0.20), at(2, 0.30), at(1, 0.60), at(0, 0.65)];
        let refs: Vec<&Sample> = samples.iter().collect();
        let w = weekly(&refs, NOW);
        let p = pace(&refs, &w, NOW, &utc_day);
        let daily: Vec<(f64, Option<f64>)> =
            p["daily"].as_array().unwrap().iter().map(|d| (d["pct"].as_f64().unwrap(), d["avgPct"].as_f64())).collect();
        // 10, then 10 + 0.3 × (10 − 10), then 10 + 0.3 × (30 − 10) = 16; today carries it.
        assert_eq!(daily, [(0.0, None), (10.0, Some(10.0)), (10.0, Some(10.0)), (30.0, Some(16.0)), (5.0, Some(16.0))]);
        assert_eq!(p["dailyAvgPct"], 16.0);
        // 65% used + 16% a day × 2.5 days = 105%: no headroom.
        assert_eq!(p["projectedWeekPct"], 105.0);
        assert_eq!(p["headroomPct"], 0.0);
        // A new week rises from 0, and a fall is not use.
        let next = s("seven_day", 0.04, reset_s + 7 * 24 * 3600, "allowed", NOW);
        let fresh = [at(2, 0.90), next.clone()];
        let refs: Vec<&Sample> = fresh.iter().collect();
        let p = pace(&refs, &weekly(&refs, NOW), NOW, &utc_day);
        assert_eq!(p["daily"].as_array().unwrap().last().unwrap()["pct"], 4.0);
        // No finished day after the first: this week's straight-line pace, per day.
        let p = pace(&refs[1..], &json!({"used": 0.04, "projected": 0.28, "msLeft": 7 * DAY_MS}), NOW, &utc_day);
        assert_eq!((p["dailyAvgPct"].clone(), p["projectedWeekPct"].clone(), p["headroomPct"].clone()), (json!(4.0), json!(32.0), json!(68.0)));
        // Nothing seen: nothing claimed.
        assert!(pace(&[], &Value::Null, NOW, &utc_day)["dailyAvgPct"].is_null());
    }

    /// Bug sweep 28: "2 days left" with 71h59m to go, and 74% projected with 27% unused.
    #[test]
    fn the_words_round_to_what_they_say() {
        assert_eq!(left(3 * 24 * HOUR_MS - 1000), "3 days");
        assert_eq!(left(60 * HOUR_MS), "3 days");
        assert_eq!(left(59 * HOUR_MS), "2 days");
        let reset_s = (NOW + 3 * 24 * HOUR_MS - 1000) / 1000;
        let t = trends_of(&[s("seven_day", 0.735, reset_s, "allowed", NOW - HOUR_MS)], NOW, &|_| (1, 10), &utc_day);
        let line = t["sentences"].as_array().unwrap().iter().filter_map(|l| l.as_str()).find(|l| l.contains("weekly plan")).unwrap().to_string();
        assert!(line.starts_with("74% of the weekly plan used, 3 days left."), "{line}");
        let p = t["projectedWeekPct"].as_f64().unwrap();
        if p.round() < 100.0 {
            assert!(line.ends_with(&format!("ends near {}%: about {}% goes unused.", p.round(), 100.0 - p.round())), "{line}");
        }
    }

    #[test]
    fn trends_say_it_in_words() {
        let reset_s = (NOW + 3 * 24 * HOUR_MS) / 1000;
        let samples = [
            s("five_hour", 0.3, (NOW - 30 * HOUR_MS) / 1000, "allowed", NOW - 32 * HOUR_MS),
            s("seven_day", 0.30, reset_s, "allowed", NOW - 32 * HOUR_MS),
            s("five_hour", 1.0, (NOW - 2 * HOUR_MS) / 1000, "rejected", NOW - 3 * HOUR_MS),
            s("seven_day", 0.40, reset_s, "allowed", NOW - 3 * HOUR_MS + 60_000),
        ];
        let t = trends_of(&samples, NOW, &|_| (1, 10), &utc_day);
        assert_eq!(t["fiveHour"]["opened"], 2);
        assert_eq!(t["fiveHour"]["hitLimit"], 1);
        let lines: Vec<&str> = t["sentences"].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect();
        assert_eq!(lines[0], "You opened 2 five-hour windows this week and used 65% of each on average. 1 hit the limit.");
        assert_eq!(lines[1], "40% of the weekly plan used, 3 days left. At the daily average, 10% a day, the week ends near 70%: about 30% goes unused.");
        // The rise after a 29 h gap is elsewhere, so no busiest-day line yet.
        assert_eq!(lines.len(), 3);
        assert!(lines[2].starts_with("Most of the weekly use rose between"));

        // Busiest days that make half the use, in week order, then the top hours.
        let near = |u: f64, min: i64| s("seven_day", u, reset_s, "allowed", NOW - 3 * HOUR_MS + min * 60_000);
        let samples = [near(0.40, 1), near(0.47, 2), near(0.52, 3), near(0.60, 4)];
        let slots = [(0, 0), (2, 9), (0, 14), (4, 10)];
        let slot = |ms: i64| slots[((ms - (NOW - 3 * HOUR_MS)) / 60_000 - 1) as usize];
        let t = trends_of(&samples, NOW, &slot, &utc_day);
        let last = t["sentences"].as_array().unwrap().last().unwrap().as_str().unwrap().to_string();
        assert_eq!(last, "Most of your weekly use in the app is on Wed and Fri, busiest at 09:00, 10:00 and 14:00.");
    }

    async fn nudge_db() -> SqlitePool {
        let db = db().await;
        sqlx::query("INSERT INTO providers (id, name, base_url, created_at) VALUES ('p', 'Claude Code', 'cli://claude', 0), ('o', 'Other', 'https://x', 0)")
            .execute(&db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO zones (id, name, provider_id, model, created_at, updated_at) VALUES ('z1', 'Coder', 'p', 'm', 0, 0), ('z2', 'Elsewhere', 'o', 'm', 0, 0)")
            .execute(&db)
            .await
            .unwrap();
        db
    }

    fn week(unused: f64, ms_left: i64) -> Value {
        json!({"weekly": {"unused": unused, "resetsAt": (NOW + ms_left) / 1000, "msLeft": ms_left}, "byHour": vec![0.0; 24]})
    }

    #[tokio::test]
    async fn the_nudge_fires_with_a_run_ready_to_post() {
        let db = nudge_db().await;
        let n = nudge(&db, "claude", &week(0.35, 3 * 24 * HOUR_MS)).await.unwrap();
        assert_eq!(n["unusedPct"], 35);
        assert_eq!(n["sentence"], "About 35% of this week's Claude Code plan will go unused. Set up a run for 2am?");
        // The daily average's headroom, when there is one, is what goes unused.
        let mut paced = week(0.10, 3 * 24 * HOUR_MS);
        (paced["headroomPct"], paced["dailyAvgPct"]) = (json!(42.0), json!(6.0));
        let p = nudge(&db, "claude", &paced).await.unwrap();
        assert_eq!((p["unusedPct"].clone(), p["dailyAvgPct"].clone()), (json!(42), json!(6.0)));
        let run: crate::schedule::ScheduleInput = serde_json::from_value(n["suggestedRun"].clone()).unwrap();
        assert_eq!((run.zone_id.as_deref(), run.repeat.as_deref(), run.time_of_day.as_deref()), (Some("z1"), Some("daily"), Some("02:00")));
        crate::schedule::upsert(&db, run).await.unwrap();

        // The quietest early hour wins over 2am.
        let mut t = week(0.35, 3 * 24 * HOUR_MS);
        t["byHour"][2] = json!(0.1);
        sqlx::query("DELETE FROM triggers").execute(&db).await.unwrap();
        assert_eq!(nudge(&db, "claude", &t).await.unwrap()["timeOfDay"], "03:00");

        // Filed in the project last worked in, not in one just archived.
        sqlx::query("INSERT INTO projects (id, name, directory, archived_at, created_at, updated_at) VALUES ('live', 'L', '/l', NULL, 0, 1), ('done', 'D', '/d', 9, 0, 9)").execute(&db).await.unwrap();
        assert_eq!(nudge(&db, "claude", &t).await.unwrap()["suggestedRun"]["projectId"], "live");
    }

    #[tokio::test]
    async fn the_nudge_stays_away_when_used_planned_late_or_dismissed() {
        let db = nudge_db().await;
        let quiet = |n: Value| assert_eq!(n, Value::Null);
        quiet(nudge(&db, "claude", &week(0.25, 3 * 24 * HOUR_MS)).await.unwrap()); // under 30%
        quiet(nudge(&db, "claude", &week(0.5, 11 * HOUR_MS)).await.unwrap()); // under 12 h left
        quiet(nudge(&db, "codex", &week(0.5, 3 * 24 * HOUR_MS)).await.unwrap()); // no zone runs on it

        // An enabled run on a Claude Code zone before the reset.
        let run = |zone: &str| crate::schedule::ScheduleInput {
            name: "r".into(),
            prompt: "p".into(),
            zone_id: Some(zone.into()),
            repeat: Some("daily".into()),
            time_of_day: Some("02:00".into()),
            ..Default::default()
        };
        let other = crate::schedule::upsert(&db, run("z2")).await.unwrap();
        let mine = crate::schedule::upsert(&db, run("z1")).await.unwrap();
        sqlx::query("UPDATE triggers SET state = json_set(state, '$.nextRunAt', ?1)").bind(NOW + HOUR_MS).execute(&db).await.unwrap();
        quiet(nudge(&db, "claude", &week(0.5, 3 * 24 * HOUR_MS)).await.unwrap());
        crate::schedule::delete(&db, &mine.id).await.unwrap();
        assert!(nudge(&db, "claude", &week(0.5, 3 * 24 * HOUR_MS)).await.unwrap().is_object(), "a run on another provider doesn't count: {}", other.id);

        // Dismissed: snoozed until this week's reset, back the week after.
        sample_from(&db, &report(0.2, 0.5, "allowed", NOW)).await.unwrap();
        let until = dismiss(&db, "claude").await.unwrap()["snoozedUntil"].as_i64().unwrap();
        let this_week = json!({"weekly": {"unused": 0.5, "resetsAt": until, "msLeft": 3 * 24 * HOUR_MS}, "byHour": []});
        quiet(nudge(&db, "claude", &this_week).await.unwrap());
        let mut next_week = this_week.clone();
        next_week["weekly"]["resetsAt"] = json!(until + 7 * 24 * 3600);
        assert!(nudge(&db, "claude", &next_week).await.unwrap().is_object());
    }

    #[tokio::test]
    async fn cost_is_reported_else_priced_else_unknown() {
        let db = db().await;
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', ?1)")
            .bind(json!({"modelPrices": {"deepseek-chat": {"input": 0.27, "cachedInput": 0.07, "output": 1.10}}}).to_string())
            .execute(&db)
            .await
            .unwrap();
        // Two reported costs add up; a request that reports none leaves the sum alone.
        record_daily(&db, "c", None, "or", "deepseek/deepseek-chat", 1000, 0, (0, 0), 100, Some(0.0012)).await;
        record_daily(&db, "c", None, "or", "deepseek/deepseek-chat", 1000, 0, (0, 0), 100, Some(0.0003)).await;
        record_daily(&db, "c", None, "or", "deepseek/deepseek-chat", 1000, 0, (0, 0), 100, None).await;
        record_daily(&db, "c", None, "ds", "deepseek-chat", 2_000_000, 1_000_000, (0, 0), 1_000_000, None).await;
        record_daily(&db, "c", None, "ds", "unknown-model", 10, 0, (0, 0), 10, None).await;
        let h = history(&db, 30).await.unwrap();
        let row = |m: &str| h["daily"].as_array().unwrap().iter().find(|r| r["model"] == m).unwrap().clone();
        assert_eq!(row("deepseek/deepseek-chat")["costSource"], "reported");
        assert!((row("deepseek/deepseek-chat")["cost"].as_f64().unwrap() - 0.0015).abs() < 1e-9);
        // 1M uncached × 0.27 + 1M cached × 0.07 + 1M out × 1.10
        assert_eq!(row("deepseek-chat")["costSource"], "price");
        assert!((row("deepseek-chat")["cost"].as_f64().unwrap() - 1.44).abs() < 1e-9);
        assert_eq!(row("unknown-model")["cost"], Value::Null);
        assert_eq!(row("unknown-model")["costSource"], Value::Null);
        assert!(row("deepseek-chat").get("reportedCostMicros").is_none());
    }

    #[tokio::test]
    async fn cache_writes_cost_more_than_input_by_their_ttl_unless_priced() {
        let db = db().await;
        // Claude Code's Sonnet rates, as its own result lines charge them.
        let prices = json!({"modelPrices": {
            "sonnet": {"input": 2, "cachedInput": 0.1, "output": 10},
            "priced": {"input": 2, "cachedInput": 0.1, "output": 10, "cacheWrite": 3, "cacheWrite1h": 5},
            "negative": {"input": -1, "output": 10},
            "bad-write": {"input": 2, "output": 10, "cacheWrite": -3},
        }});
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', ?1)").bind(prices.to_string()).execute(&db).await.unwrap();
        // The real result line in llm::cli's test: 6 in, 66,696 read, 18,367 written for an hour, 2,403 out.
        record_daily(&db, "c", None, "cc", "sonnet", 85069, 66696, (18367, 18367), 2403, None).await;
        // 1,000 written for 5 minutes, beside 1,000 plain.
        record_daily(&db, "c", None, "cc5", "sonnet", 2000, 0, (1000, 0), 0, None).await;
        record_daily(&db, "c", None, "cc", "priced", 2000, 0, (1000, 400), 0, None).await;
        record_daily(&db, "c", None, "cc", "negative", 2000, 0, (0, 0), 0, None).await;
        record_daily(&db, "c", None, "cc", "bad-write", 2000, 0, (1000, 0), 0, None).await;
        let h = history(&db, 30).await.unwrap();
        let row = |m: &str| h["daily"].as_array().unwrap().iter().find(|r| r["model"] == m).unwrap().clone();
        // A price the API let through negative is no price: unpriced, or the default write rate.
        assert!(row("negative")["cost"].is_null());
        assert!((row("bad-write")["cost"].as_f64().unwrap() - 0.0045).abs() < 1e-9);
        let cost = |p: &str, m: &str| {
            h["daily"].as_array().unwrap().iter().find(|r| r["providerId"] == p && r["model"] == m).unwrap()["cost"].as_f64().unwrap()
        };
        // Exactly what Claude Code charged: the hour's writes at 2× input.
        assert!((cost("cc", "sonnet") - 0.1041796).abs() < 1e-9, "{}", cost("cc", "sonnet"));
        // 1,000 × 2 + 1,000 × 2.5 (1.25×).
        assert!((cost("cc5", "sonnet") - 0.0045).abs() < 1e-9);
        // A row's own write prices win: 1,000 × 2 + 600 × 3 + 400 × 5.
        assert!((cost("cc", "priced") - 0.0058).abs() < 1e-9);
    }

    #[test]
    fn openrouter_usage_carries_its_cost() {
        let u: crate::llm::types::Usage =
            serde_json::from_value(json!({"prompt_tokens": 10, "completion_tokens": 2, "cost": 0.00042})).unwrap();
        assert_eq!(u.cost, Some(0.00042));
    }

    /// Providers `dear` and `cheap` ($10 and $1 a million, in and out), `says` (reports its costs), `home` (this computer),
    /// each with a zone of its name and model `<name>-m`, and chat `c` on `dear`.
    async fn models() -> SqlitePool {
        let db = db().await;
        let price = |p: i64| json!({ "input": p, "output": p });
        set(&db, json!({ "modelPrices": { "dear-m": price(10), "cheap-m": price(1) } })).await;
        for (p, url) in [("dear", "https://a.example.com"), ("cheap", "https://b.example.com"), ("says", "https://c.example.com"), ("home", "http://localhost:1/v1")] {
            sqlx::query("INSERT INTO providers (id, name, base_url, created_at) VALUES (?1, ?1, ?2, 0)").bind(p).bind(url).execute(&db).await.unwrap();
            sqlx::query("INSERT INTO zones (id, name, provider_id, model, created_at, updated_at) VALUES (?1, ?1, ?1, ?1 || '-m', 0, 0)").bind(p).execute(&db).await.unwrap();
        }
        sqlx::query("INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES ('c', 'c', 'dear', 0, 0)").execute(&db).await.unwrap();
        db
    }

    async fn set(db: &SqlitePool, settings: Value) {
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', ?1) ON CONFLICT DO UPDATE SET value = json_patch(value, excluded.value)").bind(settings.to_string()).execute(db).await.unwrap();
    }

    /// The chat is moved to `on`, which answers one request of `tokens`, half of them in.
    async fn ask(db: &SqlitePool, on: &str, tokens: i64, cost: Option<f64>) {
        sqlx::query("UPDATE chats SET zone_id = ?1").bind(on).execute(db).await.unwrap();
        let u = crate::llm::types::Usage { prompt_tokens: tokens / 2, completion_tokens: tokens - tokens / 2, cost, ..Default::default() };
        crate::llm::tokens::record_request(db, "c", on, &format!("{on}-m"), &Default::default(), Some(&u)).await;
    }

    /// Requests from before the record: only in the chat's own sum.
    async fn unrecorded(db: &SqlitePool, tokens: i64, reported: Option<i64>) {
        sqlx::query("INSERT INTO chat_usage (chat_id, input_tokens, reported_cost_micros, updated_at) VALUES ('c', ?1, ?2, 0)").bind(tokens).bind(reported).execute(db).await.unwrap();
    }

    async fn words(db: &SqlitePool) -> String {
        cost_of(db, &["c".into()]).await.words()
    }

    #[tokio::test]
    async fn each_part_of_a_chat_costs_what_its_own_model_does() {
        let db = models().await;
        ask(&db, "dear", 1_000_000, None).await;
        assert_eq!(words(&db).await, "$10.00");
        // To another price, to one on this computer, to one that says its costs, and back.
        ask(&db, "cheap", 1_000_000, None).await;
        assert_eq!(words(&db).await, "$11.00");
        ask(&db, "home", 1_000_000, None).await;
        assert_eq!(words(&db).await, "$11.00", "free here, and what was paid stays paid");
        ask(&db, "says", 1_000_000, Some(0.5)).await;
        assert_eq!(words(&db).await, "$11.50");
        ask(&db, "dear", 500_000, None).await;
        assert_eq!(cost_of(&db, &["c".into()]).await, Cost { micros: 16_500_000, tokens: 4_500_000, unpriced: false });
        // Deleted zones and providers take nothing back.
        sqlx::query("DELETE FROM zones WHERE id = 'dear'").execute(&db).await.unwrap();
        sqlx::query("DELETE FROM providers WHERE id = 'dear'").execute(&db).await.unwrap();
        assert_eq!(words(&db).await, "$16.50");
        // The one that says its costs didn't this once (it was stopped): no price, so there is more than is known.
        ask(&db, "says", 1_000, None).await;
        assert_eq!(words(&db).await, "$16.50+");
        set(&db, json!({ "modelPrices": { "says-m": { "input": 1000, "output": 1000 } } })).await;
        assert_eq!(words(&db).await, "$17.50", "its price is for that one only");
    }

    #[tokio::test]
    async fn a_chats_cost_stays_when_its_days_go() {
        let db = models().await;
        let day = 24 * HOUR_MS;
        for (on, cost) in [("dear", None), ("cheap", None), ("says", Some(0.000_001)), ("says", None), ("home", None)] {
            for tokens in [333, 777, 1_111] {
                ask(&db, on, tokens, cost).await;
            }
            // Each in turn is older than the one before it.
            sqlx::query("UPDATE usage_daily_chat SET day = date(day, '-1 day')").execute(&db).await.unwrap();
        }
        let was = cost_of(&db, &["c".into()]).await;
        assert!(was.micros > 0 && was.unpriced);
        for ahead in 0..100 {
            prune(&db, now_ts() + ahead * day).await.unwrap();
            assert_eq!(cost_of(&db, &["c".into()]).await, was, "{ahead} days on");
        }
        let days: Vec<String> = sqlx::query_scalar("SELECT day FROM usage_daily_chat").fetch_all(&db).await.unwrap();
        assert_eq!(days, [""; 5], "one row for each model, and what was reported apart");
        // The history off, and on again: no day is kept, and the cost is the same.
        for off in [true, false] {
            set(&db, json!({ "usageHistory": !off })).await;
            let before = cost_of(&db, &["c".into()]).await.micros;
            ask(&db, "dear", 1_000_000, None).await;
            ask(&db, "home", 10, None).await;
            assert_eq!(cost_of(&db, &["c".into()]).await.micros, before + 10_000_000);
            let dated: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM usage_daily_chat WHERE day <> ''").fetch_one(&db).await.unwrap();
            assert_eq!(dated, if off { 0 } else { 2 });
        }
        // Deleted, it stays spent (a goal counts its deleted workers too), and its rows without a day are what says at which price.
        let was = cost_of(&db, &["c".into()]).await;
        assert!(crate::commands::chats::delete_row(&db, "c").await.unwrap());
        crate::commands::chats::after_delete(&db, "c").await;
        prune(&db, now_ts() + 100 * day).await.unwrap();
        assert_eq!(cost_of(&db, &["c".into()]).await, was);
        let left: Vec<(i64, i64)> = sqlx::query_as("SELECT (SELECT COUNT(*) FROM chat_usage), COUNT(*) FROM usage_daily_chat").fetch_all(&db).await.unwrap();
        assert_eq!(left, [(1, 5)], "its own sum, and one row for each model, reported apart");
    }

    #[tokio::test]
    async fn what_no_record_has_is_priced_at_the_model_the_chat_is_on() {
        let on = |zone: &'static str, db: SqlitePool| async move {
            sqlx::query("UPDATE chats SET zone_id = ?1").bind(zone).execute(&db).await.unwrap();
            words(&db).await
        };
        let db = models().await;
        unrecorded(&db, 1_000_000, None).await;
        ask(&db, "cheap", 1_000_000, None).await;
        assert_eq!((on("cheap", db.clone()).await, on("dear", db.clone()).await), ("$2.00".into(), "$11.00".into()));
        ask(&db, "says", 1_000_000, Some(0.5)).await;
        assert_eq!((on("dear", db.clone()).await, on("says", db.clone()).await), ("$11.50".into(), "$1.50+".into()));
        // A provider that then says $0.00 says it of its own request only.
        let db = models().await;
        unrecorded(&db, 1_000_000, None).await;
        ask(&db, "says", 1_000_000, Some(0.0)).await;
        assert_eq!((on("dear", db.clone()).await, on("says", db.clone()).await), ("$10.00".into(), "not priced".into()));
        // Some of it was reported: that is taken for all of it, and counted once.
        let db = models().await;
        unrecorded(&db, 1_000_000, Some(3_000_000)).await;
        assert_eq!(on("dear", db.clone()).await, "$3.00");
        ask(&db, "says", 1_000_000, Some(0.5)).await;
        ask(&db, "dear", 1_000_000, None).await;
        assert_eq!((on("dear", db.clone()).await, on("home", db.clone()).await), ("$13.50".into(), "$13.50".into()));
        // As it was counted before.
        assert_eq!((add_up(&db, &["c".into()], false).await.micros, moved_by(&db, &["c".into()]).await), (3_500_000, 10_000_000));
    }

    /// `cargo test --lib cost_of_a_big_library -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "a measurement"]
    async fn cost_of_a_big_library() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::init(dir.path()).await.unwrap();
        set(&db, json!({ "modelPrices": { "m0": { "input": 3, "output": 15 }, "m1": { "input": 1, "output": 5 } } })).await;
        // 5,000 chats, each used on 40 days of a year, on 2 models, reported or not.
        sqlx::raw_sql(
            "INSERT INTO providers (id, name, base_url, created_at) VALUES ('p', 'P', 'https://a.example.com', 0);
             INSERT INTO zones (id, name, provider_id, model, created_at, updated_at) VALUES ('z', 'Z', 'p', 'm0', 0, 0);
             WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < 4999) INSERT INTO chats (id, title, zone_id, created_at, updated_at) SELECT 'c' || i, 't', 'z', 0, 0 FROM n;
             WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i < 39) INSERT INTO usage_daily_chat (chat_id, day, provider_id, model, reported, requests, input_tokens, output_tokens, reported_cost_micros)
               SELECT c.id, date('2026-01-01', (i * 9 + length(c.id)) || ' days'), 'p', 'm' || m.value, r.value, 9, 90000, 900, iif(r.value, 5, NULL) FROM chats c, n, json_each('[0,1]') m, json_each('[0,1]') r;
             INSERT INTO chat_usage (chat_id, input_tokens, output_tokens, reported_cost_micros, updated_at) SELECT chat_id, SUM(input_tokens) + 1000, SUM(output_tokens), SUM(reported_cost_micros), 0 FROM usage_daily_chat GROUP BY chat_id;",
        )
        .execute(&db)
        .await
        .unwrap();
        let rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM usage_daily_chat").fetch_one(&db).await.unwrap();
        // As it was counted before (nothing reported, so each chat's model is looked up), then all in the record, then a part older than it.
        for (what, by_model, sql) in [
            ("before", false, "UPDATE chat_usage SET input_tokens = input_tokens - 1000, reported_cost_micros = NULL"),
            ("recorded", true, "UPDATE chat_usage SET reported_cost_micros = 400"),
            ("part recorded", true, "UPDATE chat_usage SET input_tokens = input_tokens + 1000"),
        ] {
            sqlx::query(sql).execute(&db).await.unwrap();
            for n in [1, 10, 50, 200] {
                let chats: Vec<String> = (0..n).map(|i| format!("c{}", i * 17)).collect();
                let mut took = vec![];
                for _ in 0..50 {
                    let t = std::time::Instant::now();
                    assert!(add_up(&db, &chats, by_model).await.micros > 0);
                    took.push(t.elapsed().as_secs_f64() * 1e3);
                }
                took.sort_by(f64::total_cmp);
                println!("{rows} rows, {n} chats, {what}: {:.2} ms, worst {:.2}", took[25], took[49]);
            }
        }
        let t = std::time::Instant::now();
        by_project(&db, Some(30)).await.unwrap();
        println!("by project: {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
        let t = std::time::Instant::now();
        by_project(&db, None).await.unwrap();
        println!("by project, all time: {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
        let t = std::time::Instant::now();
        prune(&db, now_ts()).await.unwrap();
        println!("prune: {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
    }
}
