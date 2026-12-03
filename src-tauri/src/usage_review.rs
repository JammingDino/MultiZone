//! "Review my usage" (0.23.3, from the 4 Dec review): a new chat whose first
//! message hands an agent the facts about the plan — the trends, the limits
//! and their resets, tokens by model, the projects — and asks it for a plan to
//! make the most of the subscription. The Usage page's button and
//! `POST /api/usage/review` both start it here, so both send the same prompt.

use crate::commands::messages::{run_send_entry, EngineCtx, InputPart, StreamSink, TurnOverride};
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
}

fn pct(f: f64) -> String {
    format!("{}%", (f * 100.0).round() as i64)
}

fn tokens(n: i64) -> String {
    match n {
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
    out += &format!("Now: {}.\n", when(now));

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
                    out += &format!(
                        "- Weekly limit: {} used, resets {}. Projected at the reset at this pace: {}, so {}.\n",
                        pct(used),
                        when(w["resetsAt"].as_i64().unwrap_or(0) * 1000),
                        pct(w["projected"].as_f64().unwrap_or(0.0)),
                        if unused > 0.0 { format!("about {} would go unused", pct(unused)) } else { "it would run out before the reset".into() },
                    );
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
            }
        }
    }

    // Tokens by provider and model over the history's days, busiest first.
    let mut models: Vec<(String, i64, i64, i64, Option<f64>)> = vec![];
    for d in history["daily"].as_array().into_iter().flatten() {
        let name = format!(
            "{} · {}",
            d["providerName"].as_str().or(d["providerId"].as_str()).unwrap_or("?"),
            d["model"].as_str().unwrap_or("?")
        );
        let i = models.iter().position(|m| m.0 == name).unwrap_or_else(|| {
            models.push((name, 0, 0, 0, None));
            models.len() - 1
        });
        let m = &mut models[i];
        m.1 += d["requests"].as_i64().unwrap_or(0);
        m.2 += d["inputTokens"].as_i64().unwrap_or(0);
        m.3 += d["outputTokens"].as_i64().unwrap_or(0);
        if let Some(c) = d["cost"].as_f64() {
            m.4 = Some(m.4.unwrap_or(0.0) + c);
        }
    }
    models.sort_by_key(|m| -(m.2 + m.3));
    out += "\n## Tokens by model, last 30 days\n";
    if models.is_empty() {
        out += "Nothing recorded yet.\n";
    }
    for (name, req, input, output, cost) in models.iter().take(12) {
        let cost = cost.map(|c| format!(", ${c:.2}")).unwrap_or_default();
        let s = if *req == 1 { "" } else { "s" };
        out += &format!("- {name}: {req} request{s}, {} in, {} out{cost}\n", tokens(*input), tokens(*output));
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
    }

    out += "\n## What I want\n\
        1. A short verdict on how well the plan is used: where allowance goes unused, when and why limits get hit.\n\
        2. An optimised weekly plan: what to run when (days and hours, including unattended night runs with MultiZone's scheduled runs), \
        which projects to batch together, how to spread work over 5-hour windows so none hits its limit, and how to use the allowance \
        that would otherwise expire at the weekly reset.\n\
        3. Concrete steps for the rest of this week, and anything worth setting up (scheduled runs, a cheaper model or provider for lighter work).\n\
        If you can read the projects' folders, look at their plans or task lists to judge what work is waiting. Keep it practical and brief.\n";
    out
}

/// The user's own chats only: sub-agent chats share their parent's project.
async fn projects(db: &SqlitePool, now: i64) -> AppResult<Vec<ProjectActivity>> {
    Ok(sqlx::query_as(
        "SELECT p.name, p.directory,
                (SELECT COUNT(*) FROM chats c WHERE c.project_id = p.id AND c.parent_chat_id IS NULL AND c.updated_at >= ?1) AS recent_chats,
                (SELECT MAX(c.updated_at) FROM chats c WHERE c.project_id = p.id AND c.parent_chat_id IS NULL) AS last_active,
                (SELECT group_concat(title, ' | ') FROM
                   (SELECT c.title FROM chats c WHERE c.project_id = p.id AND c.parent_chat_id IS NULL ORDER BY c.updated_at DESC LIMIT 5)) AS titles
           FROM projects p
          ORDER BY last_active IS NULL, last_active DESC
          LIMIT 30",
    )
    .bind(now - 14 * DAY_MS)
    .fetch_all(db)
    .await?)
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
    sqlx::query("UPDATE chats SET title = 'Usage review' WHERE id = ?1").bind(&chat.id).execute(&state.db).await?;
    let _ = app.emit("chats-changed", serde_json::json!({}));
    let ctx = EngineCtx::from_state(&state);
    let sink = StreamSink::tauri(app.clone());
    let id = chat.id.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = run_send_entry(&ctx, &sink, &id, vec![InputPart::Text { text }], TurnOverride::default()).await {
            tracing::warn!("usage review turn failed: {e}");
        }
    });
    Ok(chat.id)
}

#[tauri::command]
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
            "fiveHour": {"opened": 9, "avgPeak": 0.4, "hitLimit": 2},
            "byWeekday": [0.2, 0.15, 0.1, 0.0, 0.0, 0.0, 0.02],
            "byHour": [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.1, 0.12],
            "elsewhere": 0.05,
            "sentences": ["You opened 9 five-hour windows this week and used 40% of each on average. 2 hit the limit."],
        }});
        let plan_now = json!({"claude": {"unifiedWindows": {"five_hour": {"utilization": 0.3, "resetsAt": 1_796_183_400}}}});
        let history = json!({"daily": [
            {"providerName": "Claude Code", "model": "opus", "requests": 3, "inputTokens": 2_000_000, "outputTokens": 100_000, "cost": null},
            {"providerName": "Claude Code", "model": "opus", "requests": 2, "inputTokens": 500_000, "outputTokens": 50_000, "cost": null},
            {"providerId": "p2", "providerName": null, "model": "deepseek-chat", "requests": 1, "inputTokens": 1000, "outputTokens": 10, "cost": 0.5},
        ]});
        let projects = vec![
            ProjectActivity { name: "MultiZone".into(), directory: Some("/dev/mz".into()), recent_chats: 4, last_active: Some(now - DAY_MS), titles: Some("Polish charts | Fix CLI".into()) },
            ProjectActivity { name: "Garden".into(), directory: None, recent_chats: 0, last_active: None, titles: None },
        ];
        let when = |ms: i64| format!("t{}", (ms - now) / 3_600_000);
        let p = build_prompt(&trends, &plan_now, &history, &projects, now, &when);

        assert!(p.contains("## Plan: Claude Code"), "{p}");
        assert!(p.contains("Weekly limit: 47% used, resets t40. Projected at the reset at this pace: 65%, so about 35% would go unused."), "{p}");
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
        assert!(p.contains("- Garden: 0 chats in the last 14 days, no chats yet"), "{p}");
        assert!(p.contains("optimised weekly plan"));
    }

    #[test]
    fn a_pace_past_the_limit_says_it_runs_out() {
        let trends = json!({"claude": {"weekly": {"used": 0.5, "projected": 1.4, "unused": 0.0, "resetsAt": 0}, "fiveHour": {}}});
        let p = build_prompt(&trends, &json!({}), &json!({}), &[], 0, &|_| "t".into());
        assert!(p.contains("Projected at the reset at this pace: 140%, so it would run out before the reset."), "{p}");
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
        let p = projects(&db, now).await.unwrap();
        assert_eq!(p[0].name, "Busy");
        assert_eq!(p[0].recent_chats, 2);
        assert_eq!(p[0].titles.as_deref(), Some("second | first"));
        assert_eq!((p[1].name.as_str(), p[1].recent_chats), ("Old", 0));
    }
}
