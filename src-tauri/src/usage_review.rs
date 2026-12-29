//! "Review my usage" (0.23.3, from the 4 Dec review): a new chat whose first
//! message hands an agent the facts about the plan — the trends, the limits
//! and their resets, tokens by model, the projects — and asks it for a plan to
//! make the most of the subscription. The Usage page's button and
//! `POST /api/usage/review` both start it here, so both send the same prompt.

use crate::commands::messages::{run_send_entry, EngineCtx, StreamSink};
use crate::commands::pending::{as_parts, turn_of, Mode, Pending, Pick};
use crate::error::AppResult;
use crate::state::AppState;
use chrono::{Local, TimeZone};
use serde_json::Value;
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Manager, State};

const DAY_MS: i64 = 86_400_000;
const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// One project and its recent chats.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ProjectActivity {
    pub name: String,
    pub directory: Option<String>,
    /// Chats updated in the last 14 days.
    pub recent_chats: i64,
    /// Unix ms of the latest chat update, if any.
    pub last_active: Option<i64>,
    /// Up to five latest chat titles, joined by " | ".
    pub titles: Option<String>,
    /// The open tasks in the project's plan file, as a line for the prompt.
    #[sqlx(skip)]
    pub tasks: Option<String>,
}

/// Plan files looked for in a project's folder, first match wins.
const PLAN_FILES: [&str; 5] = ["docs/RELEASE_PLAN.md", "docs/ROADMAP.md", "ROADMAP.md", "TODO.md", "PLAN.md"];

/// A to-do line's words after its open box: `- [ ]`, `* [ ]`, `+ [ ]`, `1. [ ]`.
fn open_box(line: &str) -> Option<&str> {
    let digits = line.trim_start_matches(|c: char| c.is_ascii_digit());
    let marks: &[char] = if digits.len() < line.len() { &['.', ')'] } else { &['-', '*', '+'] };
    digits.strip_prefix(marks)?.strip_prefix([' ', '\t'])?.trim_start().strip_prefix("[ ] ")
}

/// A plan file's open tasks: how many `- [ ]` lines, and up to 12 named ones —
/// the `- [ ] **Title**` items, each after the heading it sits under — or, in a
/// file with no bold titles, the first 12 as written.
pub fn open_tasks(text: &str) -> (usize, Vec<String>) {
    let (mut count, mut named, mut plain, mut heading) = (0, vec![], vec![], "");
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with('#') {
            heading = t.trim_start_matches('#').trim();
        } else if let Some(rest) = open_box(t) {
            count += 1;
            if let Some(title) = rest.strip_prefix("**").and_then(|r| r.split("**").next()) {
                let title = title.trim_end_matches([':', '.']);
                named.push(if heading.is_empty() { title.to_string() } else { format!("{heading}: {title}") });
            } else {
                plain.push(rest.chars().take(80).collect::<String>());
            }
        }
    }
    let list = if named.is_empty() { plain } else { named };
    (count, list.into_iter().take(12).collect())
}

/// The prompt's line about `dir`'s plan file, if it has open tasks.
fn tasks_line(dir: &str) -> Option<String> {
    PLAN_FILES.iter().find_map(|f| {
        let text = std::fs::read_to_string(std::path::Path::new(dir).join(f)).ok()?;
        let (count, list) = open_tasks(&text);
        (count > 0).then(|| format!("open tasks in {f}: {count}, among them: {}", list.join("; ")))
    })
}

fn pct(f: f64) -> String {
    format!("{}%", (f * 100.0).round() as i64)
}

fn tokens(n: i64) -> String {
    match n {
        n if n >= 1_000_000_000 => format!("{:.1}B", n as f64 / 1e9),
        n if n >= 1_000_000 => format!("{:.1}M", n as f64 / 1e6),
        n if n >= 1_000 => format!("{:.0}k", n as f64 / 1e3),
        n => n.to_string(),
    }
}

/// The prompt, from the data the Usage page shows. `when` formats a unix-ms
/// time for the reader (local time in the app; fixed in tests).
pub fn build_prompt(
    trends: &Value,
    plan_now: &Value,
    history: &Value,
    projects: &[ProjectActivity],
    now: i64,
    when: &dyn Fn(i64) -> String,
) -> String {
    let mut out = String::from(
        "Review how I'm using my AI subscription plan and build me an optimised plan to make the most of it.\n\n\
         Below are the facts MultiZone keeps. Plan use is read off the reports Claude Code (and Codex) send with each turn the app runs, \
         as a share of each limit: the plan's absolute limits are never reported, only the percentage used and when each window resets. \
         The 5-hour window starts with the first message after the last one ends; the weekly limit resets at a fixed time. \
         Allowance left at a reset does not carry over: that is what \"unused\" means here.\n\n",
    );
    out += &format!("Now: {} (all times are my local time).\n", when(now));

    let clis = trends.as_object().filter(|m| !m.is_empty());
    match clis {
        None => out += "\n## Plans\nNo plan use recorded yet (no Claude Code or Codex turns since history began).\n",
        Some(clis) => {
            for (cli, t) in clis {
                let label = match cli.as_str() {
                    "claude" => "Claude Code",
                    "codex" => "Codex",
                    other => other,
                };
                out += &format!("\n## Plan: {label}\n");
                let w = &t["weekly"];
                if let Some(used) = w["used"].as_f64() {
                    let unused = w["unused"].as_f64().unwrap_or(0.0);
                    let hours_in = (7 * DAY_MS - w["msLeft"].as_i64().unwrap_or(0)).max(0) / 3_600_000;
                    out += &format!(
                        "- Weekly limit: {} used, {hours_in} hours into the week; resets {}. Projected at the reset at this pace: {}, so {}{}.\n",
                        pct(used),
                        when(w["resetsAt"].as_i64().unwrap_or(0) * 1000),
                        pct(w["projected"].as_f64().unwrap_or(0.0)),
                        if unused > 0.0 { format!("about {} would go unused", pct(unused)) } else { "it would run out before the reset".into() },
                        if hours_in < 24 { " (a projection this early in the week is rough)" } else { "" },
                    );
                    if let (Some(a), Some(p), Some(h)) = (t["dailyAvgPct"].as_f64(), t["projectedWeekPct"].as_f64(), t["headroomPct"].as_f64()) {
                        out += &format!(
                            "- Daily average (adapts across days, recent days count most): {a}% of the weekly limit a day. If every day to the reset is like that, the week ends near {}%, leaving {}% headroom: the allowance to spend on background or scheduled work.\n",
                            p.round(),
                            h.round(),
                        );
                    }
                } else {
                    out += "- Weekly limit: no reading in the current week yet.\n";
                }
                let five = &plan_now[cli]["unifiedWindows"]["five_hour"];
                if let (Some(u), Some(r)) = (five["utilization"].as_f64(), five["resetsAt"].as_i64()) {
                    if r * 1000 > now {
                        out += &format!("- Current 5-hour window: {} used, resets {}.\n", pct(u), when(r * 1000));
                    }
                }
                let f = &t["fiveHour"];
                out += &format!(
                    "- 5-hour windows this week: {} opened, average peak {}, {} hit the limit.\n",
                    f["opened"].as_i64().unwrap_or(0),
                    pct(f["avgPeak"].as_f64().unwrap_or(0.0)),
                    f["hitLimit"].as_i64().unwrap_or(0),
                );
                let series = |key: &str, names: &dyn Fn(usize) -> String| -> String {
                    let vals: Vec<String> = t[key]
                        .as_array()
                        .map(|a| a.iter().enumerate().filter_map(|(i, v)| v.as_f64().filter(|v| *v > 0.0).map(|v| format!("{} {}", names(i), pct(v)))).collect())
                        .unwrap_or_default();
                    if vals.is_empty() { "none seen".into() } else { vals.join(", ") }
                };
                out += &format!("- Rise in weekly use by weekday, all history kept: {}.\n", series("byWeekday", &|i| DAYS[i % 7].to_string()));
                out += &format!("- Rise in weekly use by local hour: {}.\n", series("byHour", &|h| format!("{h:02}:00")));
                if let Some(e) = t["elsewhere"].as_f64().filter(|e| *e > 0.0) {
                    out += &format!("- Rise in weekly use between the app's turns (a terminal, another device), all history kept: {}.\n", pct(e));
                }
                for s in t["sentences"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                    out += &format!("- {s}\n");
                }
                // The record behind the trends: how each past week ended, and the 5-hour windows over the history.
                let windows: Vec<&Value> = history["plans"][cli]["windows"].as_array().into_iter().flatten().collect();
                let past: Vec<String> = windows
                    .iter()
                    .filter(|w| w["window"] == "seven_day" && w["resetsAt"].as_i64().is_some_and(|r| r * 1000 <= now))
                    .map(|w| format!("week to {}: {}{}", when(w["resetsAt"].as_i64().unwrap_or(0) * 1000), pct(w["peak"].as_f64().unwrap_or(0.0)), if w["hitLimit"] == true { " (hit the limit)" } else { "" }))
                    .collect();
                if !past.is_empty() {
                    out += &format!("- Past weeks ended at: {}. Whatever is under 100% there was allowance that expired.\n", past.join("; "));
                }
                let five: Vec<&&Value> = windows.iter().filter(|w| w["window"] == "five_hour").collect();
                if !five.is_empty() {
                    let peaks: Vec<f64> = five.iter().map(|w| w["peak"].as_f64().unwrap_or(0.0)).collect();
                    let hit: Vec<String> = five.iter().filter(|w| w["hitLimit"] == true).map(|w| when(w["resetsAt"].as_i64().unwrap_or(0) * 1000 - 5 * 3_600_000)).collect();
                    out += &format!(
                        "- 5-hour windows over the last 30 days: {} opened, average peak {}, {} under 25%.{}\n",
                        five.len(),
                        pct(peaks.iter().sum::<f64>() / peaks.len() as f64),
                        peaks.iter().filter(|p| **p < 0.25).count(),
                        if hit.is_empty() { " None hit the limit.".to_string() } else { format!(" Hit the limit in the windows opened {}.", hit.join(", ")) },
                    );
                    // What a 5-hour window costs of the week, measured rather than left to the reader to guess.
                    let weekly_total: f64 = windows.iter().filter(|w| w["window"] == "seven_day").filter_map(|w| w["peak"].as_f64()).sum();
                    let five_total: f64 = peaks.iter().sum();
                    if weekly_total > 0.0 && five_total > 0.0 {
                        out += &format!(
                            "- Over the same days, a full 5-hour window cost about {:.0}% of the weekly limit (weekly use gained ÷ 5-hour use, summed).\n",
                            weekly_total / five_total * 100.0
                        );
                    }
                }
            }
        }
    }

    // Tokens by provider and model over the history's days, busiest first.
    let mut models: Vec<(String, i64, i64, i64, Option<f64>, i64)> = vec![];
    for d in history["daily"].as_array().into_iter().flatten() {
        let name = format!(
            "{} · {}",
            d["providerName"].as_str().or(d["providerId"].as_str()).unwrap_or("?"),
            d["model"].as_str().unwrap_or("?")
        );
        let i = models.iter().position(|m| m.0 == name).unwrap_or_else(|| {
            models.push((name, 0, 0, 0, None, 0));
            models.len() - 1
        });
        let m = &mut models[i];
        m.1 += d["requests"].as_i64().unwrap_or(0);
        m.2 += d["inputTokens"].as_i64().unwrap_or(0);
        m.3 += d["outputTokens"].as_i64().unwrap_or(0);
        m.5 += d["cachedInputTokens"].as_i64().unwrap_or(0);
        if let Some(c) = d["cost"].as_f64() {
            m.4 = Some(m.4.unwrap_or(0.0) + c);
        }
    }
    models.sort_by_key(|m| -(m.2 + m.3));
    out += "\n## Tokens by model, last 30 days\n";
    if models.is_empty() {
        out += "Nothing recorded yet.\n";
    }
    for (name, req, input, output, cost, cached) in models.iter().take(12) {
        let cost = cost.map(|c| format!(", ${c:.2}")).unwrap_or_default();
        let s = if *req == 1 { "" } else { "s" };
        let cached = if *cached > 0 { format!(" ({} of it cached)", tokens(*cached)) } else { String::new() };
        out += &format!("- {name}: {req} request{s}, {} in{cached}, {} out{cost}\n", tokens(*input), tokens(*output));
    }

    let mut days: Vec<(String, i64)> = vec![];
    for d in history["daily"].as_array().into_iter().flatten() {
        let tok = d["inputTokens"].as_i64().unwrap_or(0) + d["outputTokens"].as_i64().unwrap_or(0);
        let day = d["day"].as_str().unwrap_or("?").to_string();
        match days.iter_mut().find(|x| x.0 == day) {
            Some(x) => x.1 += tok,
            None => days.push((day, tok)),
        }
    }
    if !days.is_empty() {
        days.sort();
        let list: Vec<String> = days.iter().map(|(d, t)| format!("{d} {}", tokens(*t))).collect();
        out += &format!("- Tokens per day (days not listed had none): {}\n", list.join(", "));
    }

    out += "\n## Projects\n";
    if projects.is_empty() {
        out += "No projects yet.\n";
    }
    for p in projects {
        let dir = p.directory.as_deref().map(|d| format!(" ({d})")).unwrap_or_default();
        let last = p.last_active.map(|t| format!(", last active {}", when(t))).unwrap_or_else(|| ", no chats yet".into());
        let titles = p.titles.as_deref().filter(|t| !t.is_empty()).map(|t| format!("; recent chats: {t}")).unwrap_or_default();
        let s = if p.recent_chats == 1 { "" } else { "s" };
        out += &format!("- {}{dir}: {} chat{s} in the last 14 days{last}{titles}\n", p.name, p.recent_chats);
        if let Some(t) = &p.tasks {
            out += &format!("  - {t}\n");
        }
    }

    out += "\n## What I want\n\
        Review how well the plan is used and plan the rest of this week and the next one to get the most out of it: \
        no allowance expiring unused at the weekly reset, and no 5-hour window hitting its limit when work is waiting. \
        Schedule the open tasks listed under each project by name (read the projects' folders too if you can), \
        and say which suit unattended runs.\n\n\
        Answer in exactly this shape, and use the numbers above: every claim should cite one.\n\
        1. **Summary**: three lines. How much of the plan was used last week and is on course this week; the biggest waste; the biggest risk.\n\
        2. **Schedule**: a table with columns Day | Local time | Project | What to run | Attended? | Expected plan use. \
        Cover the days left until the weekly reset, then a typical week. Put long, self-contained work (test sweeps, benchmarks, \
        well-specified tasks) in unattended slots such as nights, using MultiZone's scheduled runs, and keep work that needs me \
        in my usual hours. Batch projects that share a context into the same 5-hour window, and keep each window's expected use under its limit.\n\
        3. **Changes**: three to five concrete changes, each with the number that justifies it and how to set it up in MultiZone \
        (a scheduled run with its time and prompt, a zone or model switch, a habit).\n\
        Skip generic advice. Keep the whole answer under about 400 words plus the table.\n";
    out
}

/// The user's own chats only: sub-agent chats share their parent's project.
async fn projects(db: &SqlitePool, now: i64) -> AppResult<Vec<ProjectActivity>> {
    let mut list: Vec<ProjectActivity> = sqlx::query_as(
        "SELECT p.name, p.directory,
                (SELECT COUNT(*) FROM chats c WHERE c.project_id = p.id AND c.parent_chat_id IS NULL AND c.deleting_at IS NULL AND c.updated_at >= ?1) AS recent_chats,
                (SELECT MAX(c.updated_at) FROM chats c WHERE c.project_id = p.id AND c.parent_chat_id IS NULL AND c.deleting_at IS NULL) AS last_active,
                (SELECT group_concat(title, ' | ') FROM
                   (SELECT c.title FROM chats c WHERE c.project_id = p.id AND c.parent_chat_id IS NULL AND c.archived_at IS NULL AND c.deleting_at IS NULL
                      AND c.id NOT IN (SELECT value FROM json_each(?2)) ORDER BY c.updated_at DESC LIMIT 5)) AS titles
           FROM projects p
          WHERE p.archived_at IS NULL AND p.deleting_at IS NULL
          ORDER BY last_active IS NULL, last_active DESC
          LIMIT 30",
    )
    .bind(now - 14 * DAY_MS)
    // Every locked chat, one open in the window too: the review is another chat, and its model may be anywhere.
    .bind(crate::chat_lock::hidden_chats_json_for(db, "").await?)
    .fetch_all(db)
    .await?;
    // Read here rather than handing the chat the folders: the review gets the waiting work without new access.
    for p in &mut list {
        p.tasks = p.directory.as_deref().and_then(tasks_line);
    }
    Ok(list)
}

fn local_time(ms: i64) -> String {
    Local.timestamp_millis_opt(ms).single().map_or_else(|| "unknown".into(), |t| t.format("%a %-d %b %H:%M").to_string())
}

/// The prompt with today's facts.
pub async fn prompt(db: &SqlitePool) -> AppResult<String> {
    let now = crate::commands::now_ts();
    let trends = crate::usage_history::trends(db).await?;
    let history = crate::usage_history::history(db, 30).await?;
    Ok(build_prompt(&trends, &crate::llm::cli::plan_usage(), &history, &projects(db, now).await?, now, &local_time))
}

/// Make the review chat (in `zone_id`, else the Quick-chat zone), titled
/// "Usage review", and start its first turn. Answers with the chat id at once;
/// the turn streams like any other.
pub async fn start(app: &AppHandle, zone_id: Option<String>) -> AppResult<String> {
    let state = app.state::<AppState>();
    let text = prompt(&state.db).await?;
    let zone_id = match zone_id {
        Some(z) => Some(z),
        None => crate::limit_resume::app_setting(&state.db, "baseZoneId").await.as_str().map(str::to_string),
    };
    let chat = crate::commands::chats::insert_chat(&state.db, zone_id, None).await?;
    // Dated, so past reviews are easy to find and compare in the sidebar or by search.
    let title = format!("Usage review · {}", Local::now().format("%-d %b %H:%M"));
    sqlx::query("UPDATE chats SET title = ?1 WHERE id = ?2").bind(&title).bind(&chat.id).execute(&state.db).await?;
    let _ = app.emit("chats-changed", serde_json::json!({}));
    let ctx = EngineCtx::from_state(&state);
    let sink = StreamSink::tauri(app.clone());
    let id = chat.id.clone();
    // As a message that waited, so one that can't go out (no model picked yet) stays in the chat with Send now: an error alone
    // would leave the chat empty, with nothing for Retry to send.
    let queued = [Pending { id: crate::commands::new_id(), text, hidden: vec![], mode: Mode::Next, pick: Pick::default(), held: false, asks_first: false, from_agent: false, stops_before: None }];
    tauri::async_runtime::spawn(async move {
        if let Err(e) = run_send_entry(&ctx, &sink, &id, as_parts(&queued), turn_of(&queued)).await {
            tracing::warn!("usage review turn failed: {e}");
        }
    });
    Ok(chat.id)
}

#[tauri::command(root = "crate")]
pub async fn usage_review(app: AppHandle, _state: State<'_, AppState>, zone_id: Option<String>) -> AppResult<String> {
    start(&app, zone_id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_prompt_carries_the_plan_the_models_and_the_projects() {
        let now = 1_796_180_000_000;
        let trends = json!({"claude": {
            "weekly": {"used": 0.47, "projected": 0.65, "unused": 0.35, "resetsAt": 1_796_324_400, "msLeft": 1},
            "dailyAvgPct": 9.5, "projectedWeekPct": 72.0, "headroomPct": 28.0,
            "fiveHour": {"opened": 9, "avgPeak": 0.4, "hitLimit": 2},
            "byWeekday": [0.2, 0.15, 0.1, 0.0, 0.0, 0.0, 0.02],
            "byHour": [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.1, 0.12],
            "elsewhere": 0.05,
            "sentences": ["You opened 9 five-hour windows this week and used 40% of each on average. 2 hit the limit."],
        }});
        let plan_now = json!({"claude": {"unifiedWindows": {"five_hour": {"utilization": 0.3, "resetsAt": 1_796_183_400}}}});
        let history = json!({"plans": {"claude": {"windows": [
            {"window": "seven_day", "resetsAt": 1_796_000_000, "peak": 0.62, "hitLimit": false},
            {"window": "seven_day", "resetsAt": 1_796_324_400, "peak": 0.47, "hitLimit": false},
            {"window": "five_hour", "resetsAt": 1_796_100_000, "peak": 1.0, "hitLimit": true},
            {"window": "five_hour", "resetsAt": 1_796_150_000, "peak": 0.2, "hitLimit": false},
        ]}}, "daily": [
            {"day": "2026-12-01", "providerName": "Claude Code", "model": "opus", "requests": 3, "inputTokens": 2_000_000, "outputTokens": 100_000, "cost": null},
            {"day": "2026-12-02", "providerName": "Claude Code", "model": "opus", "requests": 2, "inputTokens": 500_000, "outputTokens": 50_000, "cost": null},
            {"day": "2026-12-02", "providerId": "p2", "providerName": null, "model": "deepseek-chat", "requests": 1, "inputTokens": 1000, "outputTokens": 10, "cost": 0.5},
        ]});
        let projects = vec![
            ProjectActivity { name: "MultiZone".into(), directory: Some("/dev/mz".into()), recent_chats: 4, last_active: Some(now - DAY_MS), titles: Some("Polish charts | Fix CLI".into()), tasks: Some("open tasks in TODO.md: 2, among them: a; b".into()) },
            ProjectActivity { name: "Garden".into(), directory: None, recent_chats: 0, last_active: None, titles: None, tasks: None },
        ];
        let when = |ms: i64| format!("t{}", (ms - now) / 3_600_000);
        let p = build_prompt(&trends, &plan_now, &history, &projects, now, &when);

        assert!(p.contains("## Plan: Claude Code"), "{p}");
        assert!(p.contains("Weekly limit: 47% used, 167 hours into the week; resets t40. Projected at the reset at this pace: 65%, so about 35% would go unused."), "{p}");
        assert!(p.contains("Daily average (adapts across days, recent days count most): 9.5% of the weekly limit a day. If every day to the reset is like that, the week ends near 72%, leaving 28% headroom"), "{p}");
        assert!(p.contains("Current 5-hour window: 30% used, resets t0."), "{p}");
        assert!(p.contains("9 opened, average peak 40%, 2 hit the limit"), "{p}");
        assert!(p.contains("by weekday, all history kept: Mon 20%, Tue 15%, Wed 10%, Sun 2%."), "{p}");
        assert!(p.contains("by local hour: 09:00 10%, 10:00 12%."), "{p}");
        assert!(p.contains("between the app's turns (a terminal, another device), all history kept: 5%"), "{p}");
        // Models summed over days, busiest first; cost only where known.
        assert!(p.contains("- Claude Code · opus: 5 requests, 2.5M in, 150k out\n"), "{p}");
        assert!(p.contains("- p2 · deepseek-chat: 1 request, 1k in, 10 out, $0.50\n"), "{p}");
        assert!(p.find("opus").unwrap() < p.find("deepseek").unwrap());
        assert!(p.contains("- MultiZone (/dev/mz): 4 chats in the last 14 days, last active t-24; recent chats: Polish charts | Fix CLI"), "{p}");
        assert!(p.contains("Fix CLI\n  - open tasks in TODO.md: 2, among them: a; b\n"), "{p}");
        assert!(p.contains("- Garden: 0 chats in the last 14 days, no chats yet"), "{p}");
        // The record: past weeks only (the current one is still open), and the 5-hour windows.
        assert!(p.contains("- Past weeks ended at: week to t-50: 62%. Whatever"), "{p}");
        assert!(p.contains("2 opened, average peak 60%, 1 under 25%. Hit the limit in the windows opened t-27."), "{p}");
        // (62% + 47%) of the week over (100% + 20%) of windows.
        assert!(p.contains("a full 5-hour window cost about 91% of the weekly limit"), "{p}");
        assert!(p.contains("Tokens per day (days not listed had none): 2026-12-01 2.1M, 2026-12-02 551k"), "{p}");
        assert!(p.contains("Day | Local time | Project | What to run | Attended? | Expected plan use"));
    }

    #[test]
    fn a_pace_past_the_limit_says_it_runs_out() {
        let trends = json!({"claude": {"weekly": {"used": 0.5, "projected": 1.4, "unused": 0.0, "resetsAt": 0, "msLeft": 7 * DAY_MS - 4 * 3_600_000}, "fiveHour": {}}});
        let p = build_prompt(&trends, &json!({}), &json!({}), &[], 0, &|_| "t".into());
        assert!(p.contains("50% used, 4 hours into the week;"), "{p}");
        assert!(p.contains("Projected at the reset at this pace: 140%, so it would run out before the reset (a projection this early in the week is rough)."), "{p}");
    }

    #[test]
    fn open_tasks_are_named_by_heading_or_listed_as_written() {
        let plan = "# 1.0\n- [x] **Done**: yes\n- [ ] **Ship it**: soon\n- [ ] a loose note\n## Backlog\n- [ ] **Later.** maybe\n";
        assert_eq!(open_tasks(plan), (3, vec!["1.0: Ship it".to_string(), "Backlog: Later".to_string()]));
        assert_eq!(open_tasks("* [ ] one\n+ [ ] two\n1. [ ] three\n* [x] done\n-  [ ] four\n* a point"), (4, ["one", "two", "three", "four"].map(String::from).to_vec()));
        assert_eq!(open_tasks("- [ ] buy milk\n  - [ ] and bread\n- [x] eggs"), (2, vec!["buy milk".to_string(), "and bread".to_string()]));
        assert_eq!(open_tasks("nothing to do").0, 0);
    }

    #[tokio::test]
    async fn a_project_folder_with_a_plan_lists_its_open_tasks() {
        let dir = std::env::temp_dir().join(format!("mz-review-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        std::fs::write(dir.join("docs/ROADMAP.md"), "## Next\n- [ ] **Faster sync**\n").unwrap();
        assert_eq!(tasks_line(dir.to_str().unwrap()).as_deref(), Some("open tasks in docs/ROADMAP.md: 1, among them: Next: Faster sync"));
        assert_eq!(tasks_line("/no/such/folder"), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn with_nothing_recorded_it_says_so() {
        let p = build_prompt(&json!({}), &json!({}), &json!({"daily": []}), &[], 0, &|_| "t".into());
        assert!(p.contains("No plan use recorded yet"));
        assert!(p.contains("## Tokens by model, last 30 days\nNothing recorded yet."));
        assert!(p.contains("No projects yet."));
    }

    #[tokio::test]
    async fn projects_list_recent_chats_newest_first() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        let now = 1_796_180_000_000_i64;
        for (id, name) in [("a", "Old"), ("b", "Busy")] {
            sqlx::query("INSERT INTO projects (id, name, created_at, updated_at) VALUES (?1, ?2, 0, 0)").bind(id).bind(name).execute(&db).await.unwrap();
        }
        for (id, pid, title, at) in [("c1", "b", "first", now - DAY_MS), ("c2", "b", "second", now - 1000), ("c3", "a", "ancient", now - 30 * DAY_MS)] {
            sqlx::query("INSERT INTO chats (id, title, project_id, created_at, updated_at) VALUES (?1, ?3, ?2, 0, ?4)")
                .bind(id).bind(pid).bind(title).bind(at).execute(&db).await.unwrap();
        }
        // A sub-agent's chat is not one of the user's.
        sqlx::query("INSERT INTO chats (id, title, project_id, parent_chat_id, created_at, updated_at) VALUES ('s1', '↳ Poet', 'b', 'c2', 0, ?1)")
            .bind(now).execute(&db).await.unwrap();
        // A locked chat is counted and not named, open in the window or not.
        sqlx::query("INSERT INTO chats (id, title, project_id, lock_kind, created_at, updated_at) VALUES ('l1', 'private words', 'a', 'chat', 0, ?1)")
            .bind(now - 20 * DAY_MS).execute(&db).await.unwrap();
        let p = projects(&db, now).await.unwrap();
        assert_eq!(p[1].titles.as_deref(), Some("ancient"));
        assert_eq!(p[0].name, "Busy");
        assert_eq!(p[0].recent_chats, 2);
        assert_eq!(p[0].titles.as_deref(), Some("second | first"));
        assert_eq!((p[1].name.as_str(), p[1].recent_chats), ("Old", 0));
    }
}
