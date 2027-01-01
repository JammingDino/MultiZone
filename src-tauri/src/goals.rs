//! Goals (phases 1 and 2 of docs/designs/long-projects.md; how to use it: docs/GOALS.md).
//!
//! A goal is multi-day work. A `general` goal (research, writing, planning) has no folder: workers
//! answer in their own chats, each reply goes on the goal's board with its sources ([`finish_result`]),
//! and the lead judges the whole against the finish line ([`finish_check`]). A `code` goal is on a git
//! folder. Built from what exists:
//!
//! - **The lead** is an ordinary chat on the lead zone, working in the goal's own worktree
//!   (on the goal branch). It writes the plan with `goal_plan` and asks the user with `goal_card`.
//! - **Workers** are sub-agent chats (`chats.agent_spec` + `work_dir`, as compete's candidates),
//!   one per item, each in its own `git worktree` on its own branch, run with
//!   `subchat::run_turn_boxed`.
//! - **The merge** is the engine's, not a model's: a finished item's branch is merged into the goal
//!   branch in the goal worktree, and the project's test command is the gate (`compete::run_tests`).
//!   A conflict or a failed check goes back to the same worker as a fix round, twice at most.
//! - **Check-ins** are a schedule aimed at the lead chat; `triggers::run_step` hands
//!   it to [`check_in`], which tells the lead the board and the user's new card answers.
//!   The scheduler's weekly-plan hold (`limit_resume::plan_pause`) holds them like any run.
//! - **Pacing**: spend (reported cost of every goal chat) against an optional cap, linearly to an
//!   optional deadline ([`pace`]). No new worker starts above the line; at the cap the goal stops.
//!
//! Every goal runs autonomously (the user's call, 12 Dec): its chats' approval prompts are answered
//! yes, deny rules still refuse (`approvals::Policy::autonomous`). Its turns are autonomous for the
//! shell sandbox too (`TurnOverride::autonomous`, docs/SANDBOX.md): the zone's or app's setting
//! decides, on by default; `goals.sandboxed = false` turns it off for that goal.

use crate::chat_lock::results;
use crate::commands::messages::{run_send_entry, EngineCtx, InputPart, StreamSink, TurnOverride};
use crate::commands::{message_time, new_id, now_ts};
use crate::compete::{add_worktree, git, half_made_has_work, unfinished_worktree};
use crate::error::{AppError, AppResult};
use crate::goal_wait::{self, Trouble};
use crate::llm::types::{Tool, ToolFunction};
use crate::state::AppState;
use crate::usage_history::{cost_of, moved_by, Cost};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

/// A conflict or a failed check goes back to the worker this many times in all before the item fails.
const MAX_ATTEMPTS: i64 = 3;
/// How long the project's check may run after a merge.
const TEST_LIMIT: Duration = Duration::from_secs(20 * 60);
/// Stop before the cap, not at it: workers already running keep spending.
const STOP_AT: f64 = 0.95;

pub const PLAN_TOOL: &str = "goal_plan";
pub const CARD_TOOL: &str = "goal_card";
pub const FINISH_TOOL: &str = "goal_finish";
/// A general goal's lead judges the finish line this many times before it stops to ask the user.
const MAX_FINISH_CHECKS: i64 = 3;
/// A lead that says nothing useful this many times running stops the goal: every try costs.
const MAX_LEAD_MISSES: u32 = 3;
/// This many items failed one after another stop the goal.
const STOP_AFTER: usize = 3;
/// The most items a plan may come to, ended ones included: a lead that keeps adding work doesn't go on for ever.
const MAX_ITEMS: usize = 60;
/// How often a goal that waits for its folder or the disk looks again.
const LOOK_AGAIN: Duration = Duration::from_secs(10);

/// Between the lead's instructions and the user's own words for the goal.
pub(crate) const GOAL_MARK: &str = "\n\nThe goal:\n";

const PLAN_PROMPT: &str = "You lead the goal below. Look at the project in your folder as much as you need, then call \
goal_plan once with 2 to 8 items. Each item is one piece of work a worker can finish and commit on its own git branch: \
a short `step` title and a `detail` the worker can follow without you. Don't edit files yourself; workers do the work, \
and the app merges each finished item into the goal branch when the project's check passes.";

const PLAN_PROMPT_GENERAL: &str = "You lead the goal below. It is not code: it is research, writing or planning. \
Call goal_plan once with 2 to 8 items. Each item is one piece of the work a worker can do on its own in its own chat, with \
the zone's tools (web search, the browser, files, boards): a short `step` title and a `detail` the worker can follow \
without you, saying what to find out or write. Don't do the items yourself; each worker's result, with its sources, \
goes on the goal's board, and you judge the whole against the finish line at the end.";

const FINISH_PROMPT: &str = "Every item of the goal is finished; their results are above. Judge them against the \
goal's finish line. Call goal_finish once: `met: true` with a `summary` (the answer the user wanted, in a few short \
paragraphs or a list, with the sources that matter), or `met: false` with what is `missing`. If something is missing, \
also call goal_plan with the items that would fill the gap.";

const CHECKIN_PROMPT: &str = "Goal check-in. Read the board and the user's feedback above. If the plan should change, \
call goal_plan with the new items still to do (finished items stay). If you need the user to decide something, call \
goal_card with a question. Then write 2 to 4 short lines for the user: what changed for them since the last check-in, \
and what is next.";

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Goal {
    pub id: String,
    pub title: String,
    pub description: String,
    pub folder: String,
    pub base_branch: String,
    pub goal_branch: String,
    pub lead_zone_id: Option<String>,
    pub worker_zone_id: Option<String>,
    pub worker_model: Option<String>,
    pub lead_chat_id: Option<String>,
    pub test_command: Option<String>,
    pub cap_usd: Option<f64>,
    pub deadline_at: Option<i64>,
    pub checkin_minutes: i64,
    pub schedule_id: Option<String>,
    pub max_workers: i64,
    pub sandboxed: bool,
    /// planning | running | paused | done | capped | cancelled
    pub status: String,
    pub note: Option<String>,
    pub last_checkin_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    /// `code` (a git folder) or `general` (research, writing, planning: results go on `board_id`).
    pub kind: String,
    /// What the lead judges a general goal done against; the description when empty.
    pub finish_line: Option<String>,
    pub board_id: Option<String>,
    pub finish_checks: i64,
    /// Spent before the limit counted what has only a price, so it isn't held against the limit. None: not looked at yet.
    #[serde(skip)]
    pub uncounted_micros: Option<i64>,
}

impl Goal {
    pub fn general(&self) -> bool {
        self.kind == "general"
    }
    /// A general goal that works on a private copy of the user's folder (changes are applied by the user).
    pub fn has_copy(&self) -> bool {
        self.general() && !self.folder.is_empty()
    }
    fn finish_text(&self) -> &str {
        self.finish_line.as_deref().filter(|f| !f.trim().is_empty()).unwrap_or(&self.description)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct GoalItem {
    pub id: String,
    pub goal_id: String,
    pub position: i64,
    pub title: String,
    pub detail: Option<String>,
    /// pending | working | merged (code) or done (general) | failed | skipped
    pub status: String,
    pub branch: Option<String>,
    pub work_dir: Option<String>,
    pub chat_id: Option<String>,
    pub attempts: i64,
    pub note: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub finished_at: Option<i64>,
    /// This item's own model; none uses the goal's `worker_model`, then the worker zone's.
    pub model: Option<String>,
    /// When its first worker turn began; none until then (migration 410).
    pub started_at: Option<i64>,
    /// Time its worker turns actually ran, summed over tries (not waiting, not paused).
    pub active_ms: i64,
    /// Copied from `chat_usage` when the item ends, so a deleted chat keeps the history.
    pub cost_micros: Option<i64>,
    pub tokens: Option<i64>,
    /// The model that ran it, resolved at the start.
    pub model_used: Option<String>,
    pub est_low_ms: Option<i64>,
    pub est_high_ms: Option<i64>,
    pub est_cost_micros: Option<i64>,
    /// Numbers guessed once from old data; they count with less weight.
    pub backfilled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct GoalCard {
    pub id: String,
    pub goal_id: String,
    pub item_id: Option<String>,
    /// item | question | checkin | note
    pub kind: String,
    pub title: String,
    pub body: String,
    pub question: Option<String>,
    pub rating: Option<i64>,
    pub ticked: bool,
    pub comment: Option<String>,
    pub answered_at: Option<i64>,
    pub fed_back_at: Option<i64>,
    pub created_at: i64,
}

/// What a caller (the window's form, the API) asks for.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalInput {
    pub title: Option<String>,
    #[serde(default)]
    pub description: String,
    /// A code goal's git folder; a general goal has none.
    #[serde(default)]
    pub folder: String,
    pub base_branch: Option<String>,
    /// The project its chats are filed in; left out, the project whose folder is the goal's.
    pub project_id: Option<String>,
    pub lead_zone_id: Option<String>,
    pub worker_zone_id: Option<String>,
    pub worker_model: Option<String>,
    pub test_command: Option<String>,
    pub cap_usd: Option<f64>,
    pub deadline_at: Option<i64>,
    pub checkin_minutes: Option<i64>,
    pub max_workers: Option<i64>,
    pub sandboxed: Option<bool>,
    /// `code` or `general`; left out, a goal with a folder is code and one without is general.
    pub kind: Option<String>,
    pub finish_line: Option<String>,
    /// Start from a template (`GET /api/goal-templates`); what is given beside it wins. Its `{{blanks}}` come from `params`.
    pub template_id: Option<String>,
    pub params: Option<Value>,
    /// The chat an agent asked from: its goal keeps to rules and limits no looser than there.
    #[serde(skip)]
    pub from_agent: Option<crate::api::FromAgent>,
}

// ── Pure parts ───────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq, Eq)]
pub enum Pace {
    Go,
    /// Spend is ahead of the straight line from the start to the deadline.
    Wait,
    /// At the cap (less a margin for work already running).
    Stop,
}

/// Whether new work may start. No cap: always. A cap with no deadline: until the cap.
pub fn pace(spent: f64, cap: Option<f64>, start: i64, deadline: Option<i64>, now: i64) -> Pace {
    let Some(cap) = cap.filter(|c| *c > 0.0) else { return Pace::Go };
    if spent >= cap * STOP_AT {
        return Pace::Stop;
    }
    if let Some(end) = deadline.filter(|e| *e > start) {
        let frac = ((now - start) as f64 / (end - start) as f64).clamp(0.0, 1.0);
        if spent > cap * frac {
            return Pace::Wait;
        }
    }
    Pace::Go
}

const PACING: &str = "Waiting: it is spending the";
const PAUSED_BY_USER: &str = "Paused: workers finish the item in hand; nothing new starts.";

/// [`PAUSED_BY_USER`] as it reads with no item in hand: no worker is finishing anything. The note kept stays as it was.
fn idle_pause(goal: &Goal, items: &[GoalItem]) -> Option<&'static str> {
    (goal.status == "paused" && goal.note.as_deref() == Some(PAUSED_BY_USER) && !items.iter().any(|i| i.status == "working")).then_some("Paused: nothing new starts.")
}

/// "Waiting: ...", with when the line reaches what is spent.
fn pace_note(spent: f64, goal: &Goal) -> String {
    let (cap, at) = (goal.cap_usd.unwrap_or_default(), line_reaches(spent, goal));
    format!("{PACING} ${cap:.2} evenly up to the deadline, and is ahead (${spent:.2} so far). The next item starts by itself at {}.", goal_wait::clock(at))
}

/// When a goal that spends evenly up to its deadline may have spent this much.
fn line_reaches(spent: f64, goal: &Goal) -> i64 {
    let (cap, end) = (goal.cap_usd.unwrap_or_default(), goal.deadline_at.unwrap_or_default());
    goal.created_at + (spent / cap.max(0.01) * (end - goal.created_at) as f64).ceil() as i64
}

/// How many workers a goal may run at once: what it asked for (default 1), within the app's ceiling
/// (`goalMaxWorkers`, default 3). A code goal stays at two or fewer, as each worker is a worktree and a build.
pub fn worker_limit(general: bool, asked: Option<i64>, ceiling: i64) -> i64 {
    asked.unwrap_or(1).clamp(1, if general { ceiling.max(1) } else { ceiling.clamp(1, 2) })
}

/// Why the disk is too full: it has less free than the floor (`goalMinFreeGb`, 0 = no guard).
/// An unknown amount of free space is never "too full".
pub fn disk_low(free: Option<u64>, floor_gb: i64) -> Option<String> {
    let (free, floor) = (free?, floor_gb.max(0) as u64 * (1 << 30));
    (floor > 0 && free < floor).then(|| format!("the disk has {:.1} GB free, below the {floor_gb} GB floor", free as f64 / (1u64 << 30) as f64))
}

/// [`disk_low`] for the disk that holds `dir`: before a copy of a project is made there.
pub(crate) async fn no_room(db: &SqlitePool, dir: &Path) -> Option<String> {
    disk_low(free_bytes(dir).await, setting_n(db, "goalMinFreeGb", 5).await)
}

/// How long a goal that waits for disk space waits before it looks again.
const DISK_LOOK_MS: i64 = 60_000;

/// What a goal's note says while that holds new workers back.
pub fn disk_hold(free: Option<u64>, floor_gb: i64) -> Option<String> {
    disk_low(free, floor_gb).map(|why| format!("Waiting: {why}. No new worker starts until there is room (free some space, or lower the floor in Settings, Chat); work in hand carries on."))
}

/// Free bytes on the disk holding `dir` (its nearest existing parent); None when it can't be read.
pub(crate) async fn free_bytes(dir: &Path) -> Option<u64> {
    let mut d = dir;
    while !d.exists() {
        d = d.parent()?;
    }
    free_on(d).await
}

#[cfg(unix)]
async fn free_on(d: &Path) -> Option<u64> {
    let out = tokio::process::Command::new("df").arg("-Pk").arg(d).output().await.ok()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.lines().nth(1)?.split_whitespace().nth(3)?.parse::<u64>().ok().map(|k| k * 1024)
}

#[cfg(windows)]
async fn free_on(d: &Path) -> Option<u64> {
    let mut free = 0u64;
    // SAFETY: a path that ends in a zero, and a number to write to, both alive for the call.
    unsafe { windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(&windows::core::HSTRING::from(d.as_os_str()), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

async fn setting_n(db: &SqlitePool, key: &str, default: i64) -> i64 {
    crate::limit_resume::app_setting(db, key).await.as_i64().unwrap_or(default)
}

/// A branch-safe slug: the title's words in any script, with single dashes.
pub fn slug(s: &str, max: usize) -> String {
    Some(crate::util::names::slug(s, max)).filter(|s| !s.is_empty()).unwrap_or_else(|| "goal".into())
}

/// A plan's items as `(title, detail)`: the plan tool's `step` or the API's `title`, or a bare string;
/// `acceptance` joins the detail as "Done when: …". Items with no title are dropped.
pub fn plan_items(raw: &[Value]) -> Vec<(String, Option<String>)> {
    let raw: Vec<Value> = raw
        .iter()
        .map(|v| match v {
            Value::Object(o) if o.get("step").is_none() && o.contains_key("title") => {
                let mut o = o.clone();
                o.insert("step".into(), o["title"].clone());
                Value::Object(o)
            }
            other => other.clone(),
        })
        .collect();
    crate::plans::sanitize_steps(&raw)
        .into_iter()
        .map(|s| {
            let detail = [s.detail, s.acceptance.map(|a| format!("Done when: {a}"))].into_iter().flatten().collect::<Vec<_>>().join("\n\n");
            (s.step, (!detail.is_empty()).then_some(detail))
        })
        .collect()
}

/// The model each plan item names (`model`), by lowercase title; blank means none.
pub fn plan_models(raw: &[Value]) -> HashMap<String, String> {
    raw.iter()
        .filter_map(|v| {
            let title = v.get("step").or_else(|| v.get("title"))?.as_str()?.trim().to_lowercase();
            let model = v.get("model")?.as_str()?.trim().to_string();
            (!title.is_empty() && !model.is_empty()).then_some((title, model))
        })
        .collect()
}

/// The lead's judgement of a general goal against its finish line (`goal_finish`'s arguments).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Met(String),
    NotMet(String),
}

pub fn finish_verdict(args: &Value) -> Result<Verdict, String> {
    let text = |k: &str| match args.get(k) {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(|s| format!("- {s}")).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    };
    let met = match args.get("met") {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) if matches!(s.trim().to_lowercase().as_str(), "true" | "yes") => true,
        Some(Value::String(s)) if matches!(s.trim().to_lowercase().as_str(), "false" | "no") => false,
        _ => return Err("give `met`: true when the results meet the finish line, false when they don't".into()),
    };
    if met {
        let summary = text("summary");
        if summary.is_empty() {
            return Err("give a `summary`: the answer the user wanted, with its sources".into());
        }
        Ok(Verdict::Met(summary))
    } else {
        let missing = text("missing");
        Ok(Verdict::NotMet(if missing.is_empty() { "The lead didn't say what is missing.".into() } else { missing }))
    }
}

/// The web links in a worker's result, in order, once each.
pub fn sources(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (i, _) in text.match_indices("http") {
        let rest = &text[i..];
        if !(rest.starts_with("https://") || rest.starts_with("http://")) {
            continue;
        }
        let end = rest.find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '`')).unwrap_or(rest.len());
        let mut url = &rest[..end];
        // Markdown and prose put these after a link; a balanced ")" stays (Wikipedia's links have them).
        while let Some(c) = url.chars().last().filter(|c| matches!(c, '.' | ',' | ';' | ':' | ']' | ')' | '*')) {
            if c == ')' && url.matches('(').count() >= url.matches(')').count() {
                break;
            }
            url = &url[..url.len() - 1];
        }
        if url.len() > "https://".len() && !out.iter().any(|u| u == url) {
            out.push(url.to_string());
        }
    }
    out
}

/// What the lead reads at a check-in: the items, the spend, and the user's answers since the last one.
/// All of it every time: the lead's chat is condensed as it grows, and may no longer hold the goal itself.
pub fn board_note(goal: &Goal, items: &[GoalItem], feedback: &[GoalCard], decided: &[GoalCard], spent: Cost) -> String {
    let mut s = format!("This message was sent by the check-in clock of the goal \"{}\", not typed by the user; they may not be watching.\n", goal.title);
    s.push_str(&format!("The goal, in the user's words: {}\n", clip(&goal.description, 2000)));
    s.push_str(&if goal.general() {
        format!("Not code: workers' results go on the goal's board. Finish line: {}\nStatus: {}.\n", clip(goal.finish_text(), 600), goal.status)
    } else {
        format!("Goal branch: {} (from {}). Status: {}.\n", goal.goal_branch, goal.base_branch, goal.status)
    });
    s.push_str(&match goal.cap_usd {
        Some(cap) => format!("Spent {} of a ${cap:.2} cap.\n", spent.words()),
        None => format!("Spent {} (no cap).\n", spent.words()),
    });
    s.push_str("\nItems:\n");
    for i in items {
        s.push_str(&format!("{}. [{}] {}", i.position, i.status, i.title));
        if let Some(n) = i.note.as_deref().filter(|n| !n.is_empty()) {
            s.push_str(&format!(" ({})", clip(n, 200)));
        }
        s.push('\n');
    }
    s.push_str(&decided_note(decided));
    s.push_str(&feedback_note(feedback));
    s
}

fn decided_note(decided: &[GoalCard]) -> String {
    if decided.is_empty() {
        return String::new();
    }
    let said = decided.iter().map(|c| format!("- On \"{}\"{}: \"{}\"\n", c.title, c.question.as_deref().map(|q| format!(" ({})", clip(q, 200))).unwrap_or_default(), clip(c.comment.as_deref().unwrap_or_default(), 300)));
    format!("\nWhat the user told you before (it still holds):\n{}", said.collect::<String>())
}

/// The user's answers on cards, as the lead reads them.
fn feedback_note(feedback: &[GoalCard]) -> String {
    let mut s = String::new();
    if feedback.is_empty() {
        s.push_str("\nNo new feedback from the user.\n");
    } else {
        s.push_str("\nThe user's feedback since the last check-in (follow it):\n");
        for c in feedback {
            let mut parts = Vec::new();
            if let Some(r) = c.rating {
                parts.push(format!("rated {r}/10"));
            }
            if c.ticked {
                parts.push("ticked \"looks good\"".into());
            }
            if let Some(q) = &c.question {
                parts.push(format!("asked \"{}\"", clip(q, 200)));
            }
            if let Some(m) = c.comment.as_deref().filter(|m| !m.trim().is_empty()) {
                parts.push(format!("said \"{}\"", clip(m, 1000)));
            }
            if c.answered_at.is_none() {
                parts.push("no answer from the user yet".into());
            }
            s.push_str(&format!("- On \"{}\": {}\n", c.title, parts.join(", ")));
        }
    }
    s
}

fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        return s.to_string();
    }
    format!("{}…", crate::util::names::cut(s, max))
}

// ── Storage ──────────────────────────────────────────────────────────────────

const GOAL_COLS: &str = "id, title, description, folder, base_branch, goal_branch, lead_zone_id, worker_zone_id, \
    worker_model, lead_chat_id, test_command, cap_usd, deadline_at, \
    COALESCE((SELECT CASE repeat WHEN 'interval' THEN interval_minutes WHEN 'daily' THEN 1440 \
        WHEN 'weekly' THEN 10080 / MAX(1, json_array_length(weekdays)) END FROM scheduled_runs WHERE id = goals.schedule_id), checkin_minutes) AS checkin_minutes, \
    schedule_id, max_workers, \
    sandboxed, status, note, last_checkin_at, created_at, updated_at, kind, finish_line, board_id, finish_checks, uncounted_micros";
const ITEM_COLS: &str = "id, goal_id, position, title, detail, status, branch, work_dir, chat_id, attempts, note, \
    created_at, updated_at, finished_at, model, started_at, active_ms, cost_micros, tokens, model_used, est_low_ms, \
    est_high_ms, est_cost_micros, backfilled";
const CARD_COLS: &str = "id, goal_id, item_id, kind, title, body, question, rating, ticked, comment, answered_at, \
    fed_back_at, created_at";

pub async fn get(db: &SqlitePool, id: &str) -> AppResult<Goal> {
    sqlx::query_as::<_, Goal>(&format!("SELECT {GOAL_COLS} FROM goals WHERE id = ?1"))
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("goal {id}")))
}

pub async fn list(db: &SqlitePool) -> AppResult<Vec<Goal>> {
    Ok(sqlx::query_as::<_, Goal>(&format!("SELECT {GOAL_COLS} FROM goals ORDER BY created_at DESC")).fetch_all(db).await?)
}

pub async fn items(db: &SqlitePool, goal_id: &str) -> AppResult<Vec<GoalItem>> {
    Ok(sqlx::query_as::<_, GoalItem>(&format!("SELECT {ITEM_COLS} FROM goal_items WHERE goal_id = ?1 ORDER BY position"))
        .bind(goal_id)
        .fetch_all(db)
        .await?)
}

async fn item(db: &SqlitePool, id: &str) -> AppResult<GoalItem> {
    sqlx::query_as::<_, GoalItem>(&format!("SELECT {ITEM_COLS} FROM goal_items WHERE id = ?1"))
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("goal item {id}")))
}

/// Newest first: the review page reads by day, latest on top.
pub async fn cards(db: &SqlitePool, goal_id: &str) -> AppResult<Vec<GoalCard>> {
    Ok(sqlx::query_as::<_, GoalCard>(&format!("SELECT {CARD_COLS} FROM goal_cards WHERE goal_id = ?1 ORDER BY created_at DESC, rowid DESC"))
        .bind(goal_id)
        .fetch_all(db)
        .await?)
}

/// Its lead and every worker, with the sub-agents they started: also of an item no longer in the plan.
async fn chats_of(db: &SqlitePool, goal: &Goal) -> Vec<String> {
    sqlx::query_scalar(
        "WITH RECURSIVE d(id) AS (
            SELECT ?1 UNION SELECT chat_id FROM goal_items WHERE goal_id = ?2 AND chat_id IS NOT NULL
            UNION SELECT c.id FROM chats c JOIN d ON c.parent_chat_id = d.id WHERE c.initiated_by_zone_id IS NOT NULL
         ) SELECT id FROM d WHERE id <> ''",
    )
    .bind(goal.lead_chat_id.as_deref().unwrap_or(""))
    .bind(&goal.id)
    .fetch_all(db)
    .await
    .unwrap_or_default()
}

/// What a goal's limit counted before 0.23.16: only what the provider said, of the lead, the workers and the lead's own sub-agents.
async fn reported_only(db: &SqlitePool, goal: &Goal) -> i64 {
    sqlx::query_scalar(
        "SELECT COALESCE(SUM(reported_cost_micros), 0) FROM chat_usage
          WHERE chat_id = ?1 OR chat_id IN (SELECT chat_id FROM goal_items WHERE goal_id = ?2 AND chat_id IS NOT NULL)
             OR chat_id IN (SELECT id FROM chats WHERE parent_chat_id = ?1 AND initiated_by_zone_id IS NOT NULL)",
    )
    .bind(goal.lead_chat_id.as_deref().unwrap_or(""))
    .bind(&goal.id)
    .fetch_one(db)
    .await
    .unwrap_or(0)
}

/// What the goal has spent, as its limit counts it; all of it once it has ended, or without a limit.
pub async fn spend(db: &SqlitePool, goal: &Goal) -> Cost {
    let mut all = cost_of(db, &chats_of(db, goal).await).await;
    if goal.cap_usd.is_some() && !matches!(goal.status.as_str(), "done" | "cancelled") {
        all.micros = match goal.uncounted_micros {
            Some(0) => all.micros,
            // Never less than it counted before the update: a chat whose provider reports costs by now has another sum.
            Some(before) => (all.micros - before).max(reported_only(db, goal).await),
            None => reported_only(db, goal).await,
        };
    }
    all
}

/// What each goal at work under a limit must leave out from now on, to have spent what it had before `cost_of` knew the model of each part.
pub(crate) async fn kept_sums(db: &SqlitePool) -> AppResult<Vec<(String, i64)>> {
    let mut out = vec![];
    for g in list(db).await? {
        let (Some(before), Some(_), false) = (g.uncounted_micros, g.cap_usd, matches!(g.status.as_str(), "done" | "cancelled")) else { continue };
        let chats = chats_of(db, &g).await;
        let (now, moved) = (cost_of(db, &chats).await.micros, moved_by(db, &chats).await);
        if moved != 0 {
            let had = (now - moved - before).max(reported_only(db, &g).await);
            out.push((g.id, now - had));
        }
    }
    Ok(out)
}

/// Once for each goal from before 0.23.16: what its limit hasn't counted is left out of it from now on too, and a card says so.
/// Otherwise a goal at work would stop as the update starts. What its ended items cost is worked out again, for the estimates.
async fn count_from_here(db: &SqlitePool, goal: &Goal) -> AppResult<()> {
    if goal.uncounted_micros.is_some() {
        return Ok(());
    }
    for it in items(db, &goal.id).await? {
        if let (Some(chat), true) = (&it.chat_id, it.cost_micros == Some(0) && it.tokens > Some(0)) {
            let cost = chat_spend(db, chat).await;
            if cost.tokens > 0 {
                sqlx::query("UPDATE goal_items SET cost_micros = ?2 WHERE id = ?1").bind(&it.id).bind(cost.known()).execute(db).await?;
            }
        }
    }
    let limit = goal.cap_usd.filter(|_| !matches!(goal.status.as_str(), "done" | "cancelled"));
    let before = match limit {
        Some(_) => (cost_of(db, &chats_of(db, goal).await).await.micros - reported_only(db, goal).await).max(0),
        None => 0,
    };
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    sqlx::query("UPDATE goals SET uncounted_micros = ?2 WHERE id = ?1").bind(&goal.id).bind(before).execute(&mut *tx).await?;
    if let Some(cap) = limit.filter(|_| before >= 5_000) {
        let body = format!(
            "Until this update, the limit only counted costs that the provider reports. It now also counts models with a price in Settings → Usage, and sub-agents of the workers. \
             About ${:.2} spent before was never counted, and still isn't, so the goal goes on. What it spends from here counts towards its limit of ${cap:.2}.",
            before as f64 / 1e6
        );
        add_card(&mut *tx, &goal.id, None, "note", "The spending limit now counts more", &body, None).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// The goal as the API and the window read it: the row plus its items, cards and spend.
pub async fn view(db: &SqlitePool, goal: &Goal) -> AppResult<Value> {
    if results::goal_shut(db, goal).await {
        let mut v = summary(db, goal).await?;
        for (k, none) in [("items", json!([])), ("cards", json!([])), ("estimate", Value::Null), ("tokens", json!(0)), ("leadSpentUsd", json!(0)), ("folderCopy", json!(false))] {
            v[k] = none;
        }
        return Ok(v);
    }
    let cost = spend(db, goal).await;
    let spent = cost.usd();
    let mut v = serde_json::to_value(goal)?;
    v["spentUsd"] = json!(spent);
    v["unpriced"] = json!(cost.unpriced);
    v["tokens"] = json!(cost.tokens);
    v["folderCopy"] = json!(goal.has_copy());
    let (its, total) = items_and_total(db, goal, spent).await?;
    v["items"] = its;
    v["estimate"] = total;
    v["leadSpentUsd"] = json!(chat_spend(db, goal.lead_chat_id.as_deref().unwrap_or("")).await.known().map(|m| m as f64 / 1e6));
    let cards = cards(db, &goal.id).await?;
    v["waiting"] = waiting_of(goal, cards.iter().filter(|c| c.kind == "question" && c.answered_at.is_none()).count() as i64, spent);
    v["cards"] = serde_json::to_value(cards)?;
    if let Some(note) = idle_pause(goal, &items(db, &goal.id).await?) {
        v["note"] = json!(note);
    }
    if let Some(note) = cannot_merge(goal).await {
        v["note"] = json!(note);
    }
    Ok(v)
}

/// How the note of a finished code goal asks for the merge, in every version that had the button.
const PRESS: &str = "When you're happy, press";

/// The page shows Merge while git can do it. When it can't, a note that asks for it says why, and what to do, instead.
async fn cannot_merge(goal: &Goal) -> Option<String> {
    let (did, _) = goal.note.as_deref().filter(|_| goal.status == "done" && !goal.general())?.split_once(PRESS)?;
    let (dir, folder, base, branch) = (Path::new(&goal.folder), &goal.folder, &goal.base_branch, &goal.goal_branch);
    let has = |b: String| async move { git(dir, &["rev-parse", "--verify", "-q", &format!("refs/heads/{b}")]).await.is_ok() };
    let why = match merge_files(dir, base, branch).await {
        Ok((false, _)) => return None,
        Ok((true, _)) => format!("It is all in {base} already, so there is nothing left to merge."),
        Err(_) if !dir.is_dir() => format!("It can't be merged now, because the folder `{folder}` isn't there. Put the folder back, or connect the drive it is on, and **Merge into {base}** shows here."),
        Err(_) if !dir.ancestors().any(|d| d.join(".git").exists()) => format!("It can't be merged now, because `{folder}` isn't a git folder any more: its `.git` folder is gone, and the goal's work was in it. Put that back from a backup, and **Merge into {base}** shows here."),
        Err(_) if !has(branch.clone()).await => format!("The branch {branch} isn't in `{folder}` any more, so there is nothing to merge."),
        Err(_) if !has(base.clone()).await => format!("The branch {base} isn't in `{folder}` any more. Switch to the branch you want the work in, and run `git merge {branch}` there."),
        Err(e) => format!("It can't be merged now, because git can't read `{folder}`: {e}"),
    };
    Some(format!("{did}{why}"))
}

/// What a worker or the lead has cost so far, with the sub-agents it started; another worker of a goal counts for itself.
pub(crate) async fn chat_spend(db: &SqlitePool, chat: &str) -> Cost {
    let family: Vec<String> = sqlx::query_scalar(
        "WITH RECURSIVE d(id) AS (
            SELECT ?1 UNION SELECT c.id FROM chats c JOIN d ON c.parent_chat_id = d.id
             WHERE c.initiated_by_zone_id IS NOT NULL AND c.id NOT IN (SELECT chat_id FROM goal_items WHERE chat_id IS NOT NULL)
         ) SELECT id FROM d WHERE id <> ''",
    )
    .bind(chat)
    .fetch_all(db)
    .await
    .unwrap_or_default();
    cost_of(db, &family).await
}

/// The plan's items, each with what its worker has cost (`spentUsd`, null when nothing says): `GET /api/goals/:id/items`, and the goal's view.
pub async fn items_with_spend(db: &SqlitePool, goal: &Goal) -> AppResult<Value> {
    results::ensure_goal_open(db, &goal.id).await?;
    Ok(items_and_total(db, goal, spend(db, goal).await.usd()).await?.0)
}

/// The items as `items_with_spend` has them, each unfinished one with its `estimate`, and the goal's total estimate (null when no item is unfinished).
async fn items_and_total(db: &SqlitePool, goal: &Goal, goal_spent: f64) -> AppResult<(Value, Value)> {
    let all = items(db, &goal.id).await?;
    let (ests, total) = crate::goal_estimate::for_goal(db, goal, &all, goal_spent).await;
    let mut out = Vec::new();
    for (it, est) in all.iter().zip(&ests) {
        let spent = match &it.chat_id { Some(c) => chat_spend(db, c).await.known().map(|m| m as f64 / 1e6), None => Some(0.0) };
        let mut v = serde_json::to_value(it)?;
        v["spentUsd"] = json!(spent);
        if let Some(e) = est {
            v["estimate"] = e.json();
        }
        out.push(v);
    }
    Ok((Value::Array(out), total))
}

/// Retry: a failed item goes back to pending, to start again (on its own branch, as one more try) when a worker is free.
/// Its "couldn't finish" question is closed, as the retry is the answer. A finished goal, or one stopped at its limit,
/// goes on again. `cap_usd`: a new spending limit, when the old one is in the way.
pub async fn retry_item(app: &AppHandle, goal_id: &str, item_id: &str, cap_usd: Option<f64>) -> AppResult<GoalItem> {
    let db = app.state::<AppState>().db.clone();
    let lock = lock_for(goal_id);
    let guard = lock.lock().await;
    let goal = retry_check(&db, goal_id, item_id, cap_usd).await?;
    // A finished code goal gave up its worktree: if it can't be made again, say so before anything changes.
    if goal.status == "done" && !goal.general() {
        goal_dir(app, &goal).await.map_err(|e| AppError::Invalid(format!("the goal's branch {} can't be opened again (deleted, or checked out in your folder?): {e}", goal.goal_branch)))?;
    }
    retry_in(&db, goal_id, item_id, cap_usd).await?;
    if matches!(goal.status.as_str(), "done" | "capped") {
        enable_schedule(app, &goal, true).await;
    }
    goal_wait::try_now(goal_id);
    drop(guard);
    changed(app, goal_id);
    kick(app, goal_id);
    item(&db, item_id).await
}

async fn retry_check(db: &SqlitePool, goal_id: &str, item_id: &str, cap_usd: Option<f64>) -> AppResult<Goal> {
    let goal = get(db, goal_id).await?;
    if goal.status == "cancelled" {
        return Err(AppError::Invalid("the goal is cancelled, so its items can't run again".into()));
    }
    let it = item(db, item_id).await?;
    if it.goal_id != goal_id {
        return Err(AppError::NotFound(format!("goal item {item_id}")));
    }
    if it.status != "failed" {
        return Err(AppError::Invalid(format!("only an item that couldn't finish can be retried; this one is {}", it.status)));
    }
    if cap_usd.is_some_and(|c| !(c.is_finite() && c > 0.0)) {
        return Err(AppError::Invalid("`capUsd` must be more than 0".into()));
    }
    let cap = cap_usd.or(goal.cap_usd);
    let spent = spend(db, &goal).await;
    if pace(spent.usd(), cap, 0, None, 0) == Pace::Stop {
        return Err(AppError::Invalid(format!(
            "the goal's spending limit is in the way: {} spent of ${:.2}. Raise it: Try again on the goal's page asks for a new one (`capUsd` here, the user's to give)",
            spent.words(),
            cap.unwrap_or_default()
        )));
    }
    Ok(goal)
}

async fn retry_in(db: &SqlitePool, goal_id: &str, item_id: &str, cap_usd: Option<f64>) -> AppResult<()> {
    let goal = retry_check(db, goal_id, item_id, cap_usd).await?;
    // All or nothing: an item pending in a goal left done or capped would never be taken up.
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    if let Some(c) = cap_usd {
        sqlx::query("UPDATE goals SET cap_usd = ?2 WHERE id = ?1").bind(goal_id).bind(c).execute(&mut *tx).await?;
    }
    sqlx::query("UPDATE goal_items SET status = 'pending', note = NULL, finished_at = NULL, updated_at = ?2 WHERE id = ?1").bind(item_id).bind(now_ts()).execute(&mut *tx).await?;
    sqlx::query("UPDATE goal_cards SET answered_at = ?2, fed_back_at = COALESCE(fed_back_at, ?2) WHERE item_id = ?1 AND kind = 'question' AND answered_at IS NULL").bind(item_id).bind(now_ts()).execute(&mut *tx).await?;
    if matches!(goal.status.as_str(), "done" | "capped") {
        status_in(&mut tx, goal_id, "running", None).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Why a goal isn't getting on, for a script (`waiting`; the note says it in words). `retry`: something outside, tried again at
/// `until`. `pace`: spending evenly up to its deadline. `disk`: too little room. `you`: an open question. None while it works,
/// and where `status` or `locked` already says why.
fn standstill(status: &str, note: Option<&str>, questions: i64, wait: Option<goal_wait::Wait>, pace_until: Option<i64>) -> Value {
    let live = matches!(status, "planning" | "running");
    let note = note.unwrap_or("");
    let (kind, why, since, until) = match wait {
        Some(w) if live => ("retry", w.why, Some(w.since), Some(w.until)),
        _ if live && pace_until.is_some() && note.starts_with(PACING) => ("pace", note.into(), None, pace_until),
        _ if live && note.starts_with("Waiting: the disk") => ("disk", note.into(), None, None),
        _ if questions > 0 && (status == "paused" && note != PAUSED_BY_USER || live && note.starts_with("Waiting for")) => ("you", note.into(), None, None),
        _ => return Value::Null,
    };
    json!({ "kind": kind, "why": why, "since": since, "until": until })
}

fn waiting_of(goal: &Goal, questions: i64, spent: f64) -> Value {
    let pace_until = goal.deadline_at.map(|_| line_reaches(spent, goal));
    standstill(&goal.status, goal.note.as_deref(), questions, goal_wait::current(&goal.id), pace_until)
}

/// The list row: the goal plus counts, without every card.
pub async fn summary(db: &SqlitePool, goal: &Goal) -> AppResult<Value> {
    let cost = spend(db, goal).await;
    let spent = cost.usd();
    let all = items(db, &goal.id).await?;
    // One read for both counts: the sidebar asks for every goal at each step of one at work.
    let (open_cards, questions): (i64, i64) = sqlx::query_as("SELECT COUNT(*), COUNT(CASE WHEN kind = 'question' THEN 1 END) FROM goal_cards WHERE goal_id = ?1 AND answered_at IS NULL AND kind IN ('item', 'question')")
        .bind(&goal.id)
        .fetch_one(db)
        .await?;
    let goal_as_is = goal.clone();
    let mut goal = goal.clone();
    let shut = results::goal_shut(db, &goal).await;
    if shut {
        results::blank(&mut goal);
    }
    let idle = idle_pause(&goal, &all);
    let mut v = serde_json::to_value(goal)?;
    if shut {
        v["locked"] = json!(true);
    }
    if let Some(note) = idle {
        v["note"] = json!(note);
    }
    v["spentUsd"] = json!(spent);
    v["unpriced"] = json!(cost.unpriced);
    v["openQuestions"] = json!(questions);
    v["waiting"] = if shut { Value::Null } else { waiting_of(&goal_as_is, questions, spent) };
    v["itemsTotal"] = json!(all.iter().filter(|i| i.status != "skipped").count());
    v["itemsMerged"] = json!(all.iter().filter(|i| matches!(i.status.as_str(), "merged" | "done")).count());
    v["openCards"] = json!(open_cards);
    Ok(v)
}

async fn set_status(db: &SqlitePool, id: &str, status: &str, note: Option<&str>) -> AppResult<()> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    status_in(&mut tx, id, status, note).await?;
    tx.commit().await?;
    Ok(())
}

async fn status_in(tx: &mut sqlx::SqliteConnection, id: &str, status: &str, note: Option<&str>) -> AppResult<()> {
    sqlx::query("UPDATE goals SET status = ?2, note = ?3, updated_at = ?4, finished_at = CASE WHEN ?2 = 'done' THEN ?4 ELSE finished_at END WHERE id = ?1")
        .bind(id)
        .bind(status)
        .bind(note)
        .bind(now_ts())
        .execute(&mut *tx)
        .await?;
    if matches!(status, "done" | "cancelled") {
        // Nobody would read an answer any more.
        sqlx::query("UPDATE goal_cards SET answered_at = ?2, fed_back_at = ?2 WHERE goal_id = ?1 AND kind = 'question' AND answered_at IS NULL").bind(id).bind(now_ts()).execute(&mut *tx).await?;
    } else if matches!(status, "paused" | "capped") {
        // An earlier question of the engine's own names what a stopped goal doesn't offer.
        sqlx::query("UPDATE goal_cards SET answered_at = ?2, fed_back_at = ?2 WHERE goal_id = ?1 AND kind = 'question' AND answered_at IS NULL AND id LIKE 'own-%'").bind(id).bind(now_ts()).execute(&mut *tx).await?;
    }
    Ok(())
}

async fn set_note(db: &SqlitePool, id: &str, note: Option<&str>) {
    let _ = sqlx::query("UPDATE goals SET note = ?2, updated_at = ?3 WHERE id = ?1 AND note IS NOT ?2")
        .bind(id)
        .bind(note)
        .bind(now_ts())
        .execute(db)
        .await;
}

/// A note that names what only a live goal offers: a turn cut off by a pause or a stop keeps the note that stop wrote.
async fn set_live_note(db: &SqlitePool, id: &str, note: &str) {
    let _ = sqlx::query("UPDATE goals SET note = ?2, updated_at = ?3 WHERE id = ?1 AND status IN ('planning', 'running') AND note IS NOT ?2")
        .bind(id)
        .bind(note)
        .bind(now_ts())
        .execute(db)
        .await;
}

pub async fn add_card(db: impl sqlx::SqliteExecutor<'_>, goal_id: &str, item_id: Option<&str>, kind: &str, title: &str, body: &str, question: Option<&str>) -> AppResult<String> {
    let id = new_id();
    sqlx::query("INSERT INTO goal_cards (id, goal_id, item_id, kind, title, body, question, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)")
        .bind(&id)
        .bind(goal_id)
        .bind(item_id)
        .bind(kind)
        .bind(clip(title, 200))
        .bind(body.trim())
        .bind(question.map(str::trim).filter(|q| !q.is_empty()))
        .bind(now_ts())
        .execute(db)
        .await?;
    Ok(id)
}

/// Write the lead's (or the user's) plan: the pending items are replaced; working, merged and failed ones stay, and an item
/// named again after one of them is not added twice. One that waits part-way done (`chat_id`) keeps its chat, branch and
/// tries when it is named again, and is "skipped" when it isn't: what it cost and wrote is not forgotten.
pub async fn apply_plan(db: &SqlitePool, goal_id: &str, raw: &[Value]) -> AppResult<Vec<GoalItem>> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    plan_in(&mut tx, goal_id, raw).await?;
    tx.commit().await?;
    items(db, goal_id).await
}

async fn plan_in(tx: &mut sqlx::SqliteConnection, goal_id: &str, raw: &[Value]) -> AppResult<()> {
    let steps = plan_items(raw);
    if steps.is_empty() {
        return Err(AppError::Invalid("give at least one item, each with a `step` (its title)".into()));
    }
    let mut models = plan_models(raw);
    // A re-plan by the lead (which doesn't know models) keeps the ones the user set on items it names again.
    let old: Vec<(String, String)> = sqlx::query_as("SELECT lower(title), model FROM goal_items WHERE goal_id = ?1 AND status = 'pending' AND model IS NOT NULL").bind(goal_id).fetch_all(&mut *tx).await?;
    // A `model` given blank on purpose (the user cleared it) is not restored.
    let blanked: HashSet<String> = raw.iter().filter(|v| v.get("model").is_some_and(|m| m.is_string())).filter_map(|v| Some(v.get("step").or_else(|| v.get("title"))?.as_str()?.trim().to_lowercase())).collect();
    for (t, m) in old.into_iter().filter(|(t, _)| !blanked.contains(t)) {
        models.entry(t).or_insert(m);
    }
    let now = now_ts();
    sqlx::query("DELETE FROM goal_items WHERE goal_id = ?1 AND status = 'pending' AND chat_id IS NULL").bind(goal_id).execute(&mut *tx).await?;
    sqlx::query("UPDATE goal_items SET status = 'skipped', note = 'Left out of the plan', updated_at = ?2 WHERE goal_id = ?1 AND status = 'pending'").bind(goal_id).bind(now).execute(&mut *tx).await?;
    for (title, detail) in &steps {
        sqlx::query("UPDATE goal_items SET status = 'pending', note = NULL, detail = COALESCE(?3, detail), model = ?4, updated_at = ?5 WHERE goal_id = ?1 AND status = 'skipped' AND lower(title) = ?2")
            .bind(goal_id).bind(title.to_lowercase()).bind(detail).bind(models.get(&title.to_lowercase())).bind(now).execute(&mut *tx).await?;
    }
    let kept: Vec<(String,)> = sqlx::query_as("SELECT lower(title) FROM goal_items WHERE goal_id = ?1").bind(goal_id).fetch_all(&mut *tx).await?;
    let kept: HashSet<String> = kept.into_iter().map(|(t,)| t).collect();
    let mut pos: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(position), 0) FROM goal_items WHERE goal_id = ?1")
        .bind(goal_id)
        .fetch_one(&mut *tx)
        .await?;
    for (title, detail) in steps.iter().filter(|(t, _)| !kept.contains(&t.to_lowercase())) {
        pos += 1;
        sqlx::query("INSERT INTO goal_items (id, goal_id, position, title, detail, created_at, updated_at, model) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7)")
            .bind(new_id())
            .bind(goal_id)
            .bind(pos)
            .bind(title)
            .bind(detail)
            .bind(now)
            .bind(models.get(&title.to_lowercase()))
            .execute(&mut *tx)
            .await?;
    }
    Ok(())
}

/// Whether this chat belongs to a goal (its lead or a worker): its approval prompts are answered yes, and the goal itself goes on
/// with a turn that was cut off. A Try again beside that would do the work twice.
pub async fn is_goal_chat(db: &SqlitePool, chat_id: &str) -> bool {
    sqlx::query_scalar::<_, i64>(
        "SELECT EXISTS(SELECT 1 FROM goals WHERE lead_chat_id = ?1 AND status NOT IN ('done', 'cancelled'))
             OR EXISTS(SELECT 1 FROM goal_items WHERE chat_id = ?1)",
    )
    .bind(chat_id)
    .fetch_one(db)
    .await
    .is_ok_and(|n| n == 1)
}

async fn goal_of_lead(db: &SqlitePool, chat_id: &str) -> Option<Goal> {
    sqlx::query_as::<_, Goal>(&format!("SELECT {GOAL_COLS} FROM goals WHERE lead_chat_id = ?1"))
        .bind(chat_id)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
}

/// The goal a scheduled run checks in on, if it is one.
pub async fn for_schedule(db: &SqlitePool, schedule_id: &str) -> Option<String> {
    sqlx::query_scalar("SELECT id FROM goals WHERE schedule_id = ?1").bind(schedule_id).fetch_optional(db).await.ok().flatten()
}

// ── The lead's tools ─────────────────────────────────────────────────────────

/// The lead chat of a live goal gets the two goal tools.
pub async fn apply(db: &SqlitePool, chat_id: &str, tools: &mut Vec<Tool>) {
    let Some(g) = goal_of_lead(db, chat_id).await.filter(|g| !matches!(g.status.as_str(), "done" | "cancelled")) else { return };
    tools.push(plan_definition());
    tools.push(card_definition());
    if g.general() {
        tools.push(finish_definition());
    }
}

fn plan_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: PLAN_TOOL.into(),
            description: "Write the goal's plan: the items still to do, in order. Replaces the items not yet started; \
                          finished and running items stay. Workers pick items up in order, each on its own git branch."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "items": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "step": { "type": "string", "description": "The item, in a few words." },
                                "detail": { "type": "string", "description": "What the worker should do, specifically enough to do it without asking." },
                                "acceptance": { "type": "string", "description": "How to tell it is done." }
                            },
                            "required": ["step"]
                        }
                    }
                },
                "required": ["items"]
            }),
        },
    }
}

fn card_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: CARD_TOOL.into(),
            description: "Put a card on the goal's review page for the user, and notify their phone. Give `question` \
                          when you need their call; their answer reaches you at the next check-in."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "body": { "type": "string", "description": "A few plain lines, what it means for the user first." },
                    "question": { "type": "string", "description": "What you need the user to decide, if anything." }
                },
                "required": ["title"]
            }),
        },
    }
}

fn finish_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: FINISH_TOOL.into(),
            description: "Judge the goal's gathered results against its finish line, once every item is finished. \
                          Met: the goal ends and your summary goes on its board and a card. Not met: say what is \
                          missing, and call goal_plan with the items that would fill the gap."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "met": { "type": "boolean", "description": "Whether the results meet the finish line." },
                    "summary": { "type": "string", "description": "When met: the answer the user wanted, with the sources that matter." },
                    "missing": { "type": "string", "description": "When not met: what is still missing." }
                },
                "required": ["met"]
            }),
        },
    }
}

/// The verdict a lead's `goal_finish` left for the finish check that is running (by goal id).
fn verdicts() -> &'static std::sync::Mutex<HashMap<String, Verdict>> {
    static MAP: OnceLock<std::sync::Mutex<HashMap<String, Verdict>>> = OnceLock::new();
    MAP.get_or_init(Default::default)
}

pub async fn finish_tool(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let Some(goal) = goal_of_lead(db, chat_id).await.filter(Goal::general) else {
        return Ok(json!({ "error": "This chat leads no research, writing or planning goal." }).to_string());
    };
    match finish_verdict(args) {
        Ok(v) => {
            let met = matches!(v, Verdict::Met(_));
            verdicts().lock().unwrap().insert(goal.id, v);
            Ok(json!({ "ok": true, "note": if met { "The goal ends after this turn." } else { "Add the missing items with goal_plan; workers start on them after this turn." } }).to_string())
        }
        Err(e) => Ok(json!({ "error": e }).to_string()),
    }
}

pub async fn plan_tool(args: &Value, app: &AppHandle, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let Some(goal) = goal_of_lead(db, chat_id).await else {
        return Ok(json!({ "error": "This chat leads no goal." }).to_string());
    };
    let raw = args.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
    if items(db, &goal.id).await?.iter().filter(|i| i.status != "pending").count() + raw.len() > MAX_ITEMS {
        return Ok(json!({ "error": format!("Nothing was changed: with these the goal would come to more than {MAX_ITEMS} items, the most it may have. Finish with what there is, or ask the user with goal_card.") }).to_string());
    }
    match apply_plan(db, &goal.id, &raw).await {
        Ok(all) => {
            changed(app, &goal.id);
            let list: Vec<Value> = all.iter().map(|i| json!({ "n": i.position, "step": i.title, "status": i.status })).collect();
            Ok(json!({ "ok": true, "items": list, "note": "Workers start on the pending items after this turn." }).to_string())
        }
        Err(e) => Ok(json!({ "error": e.to_string() }).to_string()),
    }
}

pub async fn card_tool(args: &Value, app: &AppHandle, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let Some(goal) = goal_of_lead(db, chat_id).await else {
        return Ok(json!({ "error": "This chat leads no goal." }).to_string());
    };
    let text = |k: &str| args.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let Some(title) = text("title") else { return Ok(json!({ "error": "Give the card a `title`." }).to_string()) };
    let question = text("question");
    let id = add_card(db, &goal.id, None, if question.is_some() { "question" } else { "note" }, title, text("body").unwrap_or(""), question).await?;
    let notice = question.map(|q| (format!("{}: your call", goal.title), q.to_string()));
    announce(app, db, &goal, notice).await;
    Ok(json!({ "ok": true, "cardId": id }).to_string())
}

// ── Events and notices ───────────────────────────────────────────────────────

fn changed(app: &AppHandle, id: &str) {
    let _ = app.emit("goals-changed", json!({ "id": id }));
}

/// Tell the windows; with a notice, also the phone (the paired phone and the window notify from the
/// event; a standalone phone's backend says it itself).
async fn announce(app: &AppHandle, db: &SqlitePool, goal: &Goal, notify: Option<(String, String)>) {
    let notify = match notify {
        Some(_) if results::under_lock(db, goal.lead_chat_id.as_deref()).await => Some(("News from a locked goal".into(), "Unlock its chat to see it.".into())),
        n => n,
    };
    let Some((title, body)) = &notify else { return changed(app, &goal.id) };
    if let Some(chat) = &goal.lead_chat_id {
        crate::phone_notify::notify(app, db, chat, crate::phone_notify::Kind::Waiting, title, body).await;
    }
    let _ = app.emit("goals-changed", json!({ "id": goal.id, "notify": { "title": title, "body": body, "chatId": goal.lead_chat_id } }));
}

/// A question of the engine's own, not the lead's: resolved when the goal goes on, and not one to wait for at the end.
async fn own_question(db: &SqlitePool, goal_id: &str, title: &str, body: &str, question: &str) -> AppResult<String> {
    let id = add_card(db, goal_id, None, "question", title, body, Some(question)).await?;
    sqlx::query("UPDATE goal_cards SET id = 'own-' || id WHERE id = ?1").bind(&id).execute(db).await?;
    Ok(format!("own-{id}"))
}

/// The goal goes on, so what the engine asked about is settled.
async fn settle_own(db: &SqlitePool, goal_id: &str) {
    let _ = sqlx::query("UPDATE goal_cards SET answered_at = ?2, fed_back_at = ?2 WHERE goal_id = ?1 AND kind = 'question' AND answered_at IS NULL AND id LIKE 'own-%'").bind(goal_id).bind(now_ts()).execute(db).await;
}

// ── When something is in the way ─────────────────────────────────────────────

/// The goal waits, and goes on by itself. Its page says why at once; a card and a notice only when it takes long, or needs
/// the user (`ask`: for what).
async fn wait_out(app: &AppHandle, goal: &Goal, why: &str, until: Option<i64>, ask: Option<&str>) {
    let db = app.state::<AppState>().db.clone();
    let w = goal_wait::hold(&goal.id, why, until);
    if !get(&db, &goal.id).await.is_ok_and(|g| matches!(g.status.as_str(), "planning" | "running")) {
        return;
    }
    set_note(&db, &goal.id, Some(&w.note())).await;
    let mut notice = None;
    if w.card.is_none() && (ask.is_some() || w.until - w.since >= goal_wait::WORTH_TELLING) {
        let (title, body) = (format!("Waiting since {}", goal_wait::clock(w.since)), format!("{}. Nothing is lost: it goes on by itself from where it stopped.", upper_first(why)));
        let card = match ask {
            Some(q) => own_question(&db, &goal.id, &title, &body, q).await,
            None => add_card(&db, &goal.id, None, "note", &title, &body, None).await,
        };
        if let Ok(card) = card {
            goal_wait::told(&goal.id, card);
        }
        notice = Some((format!("{}: waiting", goal.title), format!("{}. It goes on by itself; next try at {}.", upper_first(why), goal_wait::clock(w.until))));
    }
    announce(app, &db, goal, notice).await;
}

/// A turn worked, so what the goal waited for is over.
async fn went_on(db: &SqlitePool, goal_id: &str) {
    lead_misses().lock().unwrap().remove(goal_id);
    if let Some(card) = goal_wait::over(goal_id).and_then(|w| w.card) {
        // One statement, so a card never says it went on and still asks.
        let _ = sqlx::query(
            "UPDATE goal_cards SET body = body || ?2,
                answered_at = CASE WHEN kind = 'question' THEN COALESCE(answered_at, ?3) ELSE answered_at END,
                fed_back_at = CASE WHEN kind = 'question' AND answered_at IS NULL THEN ?3 ELSE fed_back_at END
              WHERE id = ?1",
        )
        .bind(&card)
        .bind(format!("\n\nIt went on at {}.", goal_wait::clock(now_ts())))
        .bind(now_ts())
        .execute(db)
        .await;
    }
}

/// The goal stops until the user has put something right, and says what to press.
async fn stop_for(app: &AppHandle, goal: &Goal, title: &str, why: &str, question: &str) -> AppResult<()> {
    let db = app.state::<AppState>().db.clone();
    goal_wait::over(&goal.id);
    if !matches!(get(&db, &goal.id).await?.status.as_str(), "planning" | "running") {
        return Ok(());
    }
    set_status(&db, &goal.id, "paused", Some(&format!("Paused: {}. {question}", lower_first(title)))).await?;
    enable_schedule(app, goal, false).await;
    own_question(&db, &goal.id, title, why, question).await?;
    announce(app, &db, goal, Some((format!("{}: paused, it needs you", goal.title), format!("{title}. {question}")))).await;
    Ok(())
}

fn upper_first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_lowercase().chain(c).collect()).unwrap_or_default()
}

/// The goal is at its spending limit: nothing more is asked of a model until the user raises it.
async fn stop_at_cap(app: &AppHandle, goal: &Goal) -> AppResult<()> {
    let db = app.state::<AppState>().db.clone();
    if !matches!(get(&db, &goal.id).await?.status.as_str(), "planning" | "running") {
        return Ok(());
    }
    let spent = spend(&db, goal).await.words();
    let why = format!("Stopped at the spending limit: {spent} spent of ${:.2}, and the next step could pass it.", goal.cap_usd.unwrap_or_default());
    set_status(&db, &goal.id, "capped", Some(&format!("{why} Raise the limit with **Resume** to go on."))).await?;
    enable_schedule(app, goal, false).await;
    add_card(&db, &goal.id, None, "note", "Stopped at the spending limit", &format!("{} Raise the limit and resume to go on.", why.trim_start_matches("Stopped at the spending limit: ")), None).await?;
    announce(app, &db, goal, Some((format!("{}: stopped at the spending limit", goal.title), why))).await;
    Ok(())
}

/// The settings were saved: a new price counts for what was spent before too, so a goal it puts at its limit stops now, not at its next check-in.
pub(crate) fn prices_changed(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let db = app.state::<AppState>().db.clone();
        for g in list(&db).await.unwrap_or_default() {
            if at_cap(&db, &g.id).await.is_none() {
                continue;
            }
            let app = app.clone();
            // Each by itself: the goal's step may be a long merge.
            tauri::async_runtime::spawn(async move {
                let db = app.state::<AppState>().db.clone();
                let lock = lock_for(&g.id);
                let _guard = lock.lock().await;
                let Ok(Some(_held)) = results::hold_goal(&db, &g.id).await else { return };
                let Some(goal) = at_cap(&db, &g.id).await else { return };
                if let Err(e) = results::as_goal_holder(&db, &g.id, stop_at_cap(&app, &goal)).await {
                    tracing::warn!("goal {}: not stopped at its limit: {e}", goal.id);
                }
            });
        }
    });
}

/// The goal, if it is live and has spent what it may. Not one in a locked chat: no turn runs there.
async fn at_cap(db: &SqlitePool, id: &str) -> Option<Goal> {
    let goal = get(db, id).await.ok()?;
    let live = matches!(goal.status.as_str(), "planning" | "running") && goal.cap_usd.is_some() && !results::as_goal_holder(db, id, results::goal_shut(db, &goal)).await;
    (live && pace(spend(db, &goal).await.usd(), goal.cap_usd, 0, None, 0) == Pace::Stop).then_some(goal)
}

/// Why a turn of a goal's, or of a sub-agent of it (`chats_of`), must stop here, between its steps: the goal has spent what
/// it may. Only for turns the goal runs.
pub(crate) async fn over_cap(db: &SqlitePool, chat_id: &str) -> Option<String> {
    let goal = sqlx::query_as::<_, Goal>(&format!(
        "WITH RECURSIVE up(id) AS (SELECT ?1 UNION SELECT c.parent_chat_id FROM chats c JOIN up ON c.id = up.id WHERE c.parent_chat_id IS NOT NULL AND c.initiated_by_zone_id IS NOT NULL)
         SELECT {GOAL_COLS} FROM goals WHERE cap_usd IS NOT NULL
            AND (lead_chat_id IN (SELECT id FROM up) OR id IN (SELECT goal_id FROM goal_items WHERE chat_id IN (SELECT id FROM up)))"
    ))
    .bind(chat_id)
    .fetch_optional(db)
    .await
    .ok()??;
    let cost = spend(db, &goal).await;
    let spent = cost.usd();
    let own = cost_of(db, &[chat_id.to_string()]).await.micros;
    let next = step_cost(&mut last_steps().lock().unwrap(), chat_id, own) as f64 / 1e6;
    let cap = goal.cap_usd.unwrap_or_default();
    let at_it = pace(spent, goal.cap_usd, 0, None, 0) == Pace::Stop;
    (at_it || (cap > 0.0 && spent + next > cap)).then(|| {
        let near = if at_it { String::new() } else { format!(", and the next step would pass it (the last cost ${next:.2})") };
        format!("Stopped: the goal is at its spending limit: {} of ${cap:.2}{near}. It goes on when you raise the limit on the goal's page.", cost.words())
    })
}

/// What each chat had cost at its last step, and what that step cost.
fn last_steps() -> &'static std::sync::Mutex<HashMap<String, (i64, i64)>> {
    static MAP: OnceLock<std::sync::Mutex<HashMap<String, (i64, i64)>>> = OnceLock::new();
    MAP.get_or_init(Default::default)
}

/// The goal is over: nothing asks for these again.
fn forget_steps(goal: &Goal, items: &[GoalItem]) {
    let mut map = last_steps().lock().unwrap();
    for c in goal.lead_chat_id.iter().chain(items.iter().filter_map(|i| i.chat_id.as_ref())) {
        map.remove(c);
    }
}

/// What the chat's next step is likely to cost: as much as its last. 0: not known yet.
fn step_cost(map: &mut HashMap<String, (i64, i64)>, chat: &str, total: i64) -> i64 {
    let seen = map.entry(chat.into()).or_insert((total, 0));
    if total > seen.0 {
        *seen = (total, total - seen.0);
    }
    seen.1
}

/// What became of a turn that ended in an error, or at a limit.
enum Way {
    /// Its own fault: the item (or the lead) has one try less.
    Own(String),
    /// Another zone has taken over: go on at once.
    Again,
    /// The goal waits or has stopped, and says so.
    Held,
}

const NO_FOLDER: &str = "the project folder";
const PUT_BACK: &str = "Put the folder back where it was. The goal then goes on by itself.";

/// A code goal's folder isn't where it was: moved, renamed, or on a drive that isn't connected.
fn folder_gone(goal: &Goal) -> Option<String> {
    (!goal.general() && !Path::new(&goal.folder).join(".git").exists())
        .then(|| format!("{NO_FOLDER} {} isn't there (moved, renamed, or on a drive that isn't connected)", goal.folder))
}

/// The plan report of the CLI that answers in this chat, if one does.
async fn plan_of(db: &SqlitePool, chat: &str) -> Option<Value> {
    let base: String = sqlx::query_scalar("SELECT p.base_url FROM chats c JOIN zones z ON z.id = c.zone_id JOIN providers p ON p.id = z.provider_id WHERE c.id = ?1").bind(chat).fetch_optional(db).await.ok()??;
    crate::llm::cli::Cli::from_base_url(&base).and_then(crate::llm::cli::plan_usage_of)
}

async fn event_since(db: &SqlitePool, chat: &str, kind: &str, since: i64) -> Option<(String, Value)> {
    let row: Option<(String, Option<String>)> = sqlx::query_as("SELECT label, detail FROM session_events WHERE chat_id = ?1 AND kind = ?2 AND zone_id IS NULL AND created_at >= ?3 ORDER BY created_at DESC, rowid DESC LIMIT 1")
        .bind(chat).bind(kind).bind(since).fetch_optional(db).await.ok().flatten();
    row.map(|(l, d)| (l, d.and_then(|d| serde_json::from_str(&d).ok()).unwrap_or_default()))
}

/// Where to raise the token limit a goal's chat stopped at.
fn raise_it(of_project: bool) -> String {
    let place = if of_project { "the project, under Approvals and limits" } else { "Settings → Runs → Chat token limit" };
    format!("Raise it in the lead's chat or in {place}, then press Resume.")
}

/// Why the chat's turn since then didn't end as it should, and what the goal does about it. None: it ended.
async fn way_on(app: &AppHandle, goal: &Goal, chat: &str, since: i64, error: Option<String>) -> AppResult<Option<Way>> {
    let db = app.state::<AppState>().db.clone();
    if let Some((_, d)) = event_since(&db, chat, "spend_limit", since).await {
        if d.get("spent").is_some() {
            let (own, project) = crate::commands::messages::limit_from(&db, chat).await;
            let of_project: Option<i64> = match (own, project) {
                (None, Some(p)) => sqlx::query_scalar("SELECT spend_limit FROM projects WHERE id = ?1").bind(p).fetch_optional(&db).await?.flatten(),
                _ => None,
            };
            stop_for(app, goal, "The goal's chats reached the token limit", &format!("Together they used {} tokens; the limit is {}.", d["spent"], d["cap"]), &raise_it(of_project.is_some())).await?;
        } else {
            stop_at_cap(app, goal).await?;
        }
        return Ok(Some(Way::Held));
    }
    if error.as_deref().is_some_and(|e| e.contains(crate::chat_lock::LOCKED_MESSAGE)) && results::goal_shut(&db, goal).await {
        return Ok(Some(Way::Held)); // locked just before it began: the goal goes on when unlocked
    }
    let Some(error) = error else {
        // Loop detection ends a turn as if it were done: what it left is not a finished item.
        return Ok(event_since(&db, chat, "runaway", since).await.map(|(l, _)| Way::Own(format!("{CIRCLES} ({})", lower_first(l.trim_start_matches("Stopped: "))))));
    };
    if event_since(&db, chat, "zone_fallback", since).await.is_some_and(|(_, d)| d["limit"] == true) {
        return Ok(Some(Way::Again));
    }
    Ok(Some(match goal_wait::read(&error, plan_of(&db, chat).await.as_ref(), now_ts()) {
        Trouble::Own => Way::Own(error),
        Trouble::Limit(until) => {
            wait_out(app, goal, "the plan's usage limit is reached", Some(until), None).await;
            Way::Held
        }
        Trouble::Outage(why) => {
            wait_out(app, goal, why, None, None).await;
            Way::Held
        }
        Trouble::Blocked => {
            stop_for(app, goal, "The model can't be used", &format!("The turn failed: {error}"), "Put the key, the account or the zone's model right in Settings, then press Resume.").await?;
            Way::Held
        }
    }))
}

/// Wait until nothing runs in this chat: a message sent into a busy one is only queued, and its answer would be taken for ours.
async fn free(app: &AppHandle, chat: &str) {
    let state = app.state::<AppState>();
    while state.active_streams.read().await.contains_key(chat) {
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

async fn chat_exists(db: &SqlitePool, chat: &str) -> bool {
    sqlx::query_scalar::<_, i64>("SELECT 1 FROM chats WHERE id = ?1 AND deleting_at IS NULL").bind(chat).fetch_optional(db).await.map_or(true, |r| r.is_some())
}

/// The chats of goal `id` that were deleted a moment ago and can still come back (`undelete`): no turn runs in them.
async fn going(db: &SqlitePool, id: &str) -> HashSet<String> {
    sqlx::query_scalar("SELECT id FROM chats WHERE deleting_at IS NOT NULL AND id IN (SELECT chat_id FROM goal_items WHERE goal_id = ?1 UNION SELECT lead_chat_id FROM goals WHERE id = ?1)")
        .bind(id).fetch_all(db).await.unwrap_or_default().into_iter().collect()
}

/// The user may delete the lead's chat. It is made again under the same id, which its cost and check-ins go by; every
/// check-in tells the lead all it needs.
async fn have_lead(app: &AppHandle, goal: &Goal, lead: &str) -> AppResult<()> {
    let db = app.state::<AppState>().db.clone();
    // Undo may still bring it back; longer than any Undo, its delete failed.
    for _ in 0..700 {
        if !going(&db, &goal.id).await.contains(lead) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    if chat_exists(&db, lead).await || !matches!(get(&db, &goal.id).await?.status.as_str(), "planning" | "running") {
        return Ok(());
    }
    let project = project_of(&db, None, Path::new(&goal.folder)).await?;
    let made = crate::commands::chats::insert_titled_chat(&db, goal.lead_zone_id.clone(), project, Some(&format!("Goal: {}", goal.title))).await?;
    sqlx::query("UPDATE chats SET id = ?2, work_dir = ?3 WHERE id = ?1").bind(&made.id).bind(lead).bind(goal_root(app, &goal.id)?.join("goal").to_string_lossy().as_ref()).execute(&db).await?;
    let _ = app.emit("chats-changed", json!({}));
    Ok(())
}

/// Times running that the lead's turn came to nothing, by goal.
fn lead_misses() -> &'static std::sync::Mutex<HashMap<String, u32>> {
    static MAP: OnceLock<std::sync::Mutex<HashMap<String, u32>>> = OnceLock::new();
    MAP.get_or_init(Default::default)
}

fn lead_missed(goal_id: &str) -> u32 {
    let mut map = lead_misses().lock().unwrap();
    let n = map.entry(goal_id.into()).or_default();
    *n += 1;
    *n
}

/// What the user is told of a turn that came to nothing.
fn failed_words(who: &str, error: &str) -> String {
    match error.strip_prefix(CIRCLES) {
        Some(what) => format!("{who} was stopped: it went round in circles{what}."),
        None => format!("{who}'s turn failed: {error}"),
    }
}
const CIRCLES: &str = "it went round in circles";

/// How the lead's turn ended.
enum Lead {
    Said(String),
    Failed(String),
    /// It didn't run or was cut short, and the goal already says why (or the user stopped it): there is nothing to go by.
    None(Option<String>),
}

/// One turn of the lead's, after whatever it is busy with.
async fn lead_turn(app: &AppHandle, goal: &Goal, lead: &str, parts: Vec<InputPart>) -> AppResult<Lead> {
    let state = app.state::<AppState>();
    let db = state.db.clone();
    have_lead(app, goal, lead).await?;
    free(app, lead).await;
    if !matches!(get(&db, &goal.id).await?.status.as_str(), "planning" | "running") {
        return Ok(Lead::None(None));
    }
    let (ctx, sink) = (EngineCtx::from_state(&state), StreamSink::tauri(app.clone()));
    let mut since = now_ts();
    // The same moment as the chat's messages count it: they can run ahead of this clock.
    let mut from = message_time(&db, lead, since).await?;
    let mut sent = run_send_entry(&ctx, &sink, lead, parts, goal_turn(goal)).await;
    loop {
        free(app, lead).await; // the user was quicker: ours waited behind their message
        let error = match sent {
            Err(e) => Some(e.to_string()),
            Ok(()) => crate::events::turn_error_since(&db, lead, since).await?,
        };
        let said = error.clone();
        match way_on(app, goal, lead, since, error).await? {
            Some(Way::Again) => {
                since = now_ts() + 1;
                from = message_time(&db, lead, since).await?;
                sent = crate::commands::messages::resume::run_resume_owned_as(ctx.clone(), sink.clone(), lead.to_string(), goal_turn(goal)).await;
            }
            Some(Way::Held) => return Ok(Lead::None(said)),
            Some(Way::Own(e)) if said.is_some() => return Ok(Lead::Failed(e)),
            _ if crate::events::cancelled_since(&db, lead, since).await? => return Ok(Lead::None(None)),
            _ => {
                went_on(&db, &goal.id).await;
                return Ok(Lead::Said(crate::tools::subchat::response_since(&db, lead, from).await?.trim().to_string()));
            }
        }
    }
}

// ── Concurrency guards ───────────────────────────────────────────────────────

/// One engine step per goal at a time: merges into the goal branch must not overlap.
fn lock_for(id: &str) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: OnceLock<std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    LOCKS.get_or_init(Default::default).lock().unwrap().entry(id.to_string()).or_default().clone()
}

/// Lead chats with an engine-started turn in flight (planning or a check-in).
fn busy() -> &'static std::sync::Mutex<HashSet<String>> {
    static SET: OnceLock<std::sync::Mutex<HashSet<String>>> = OnceLock::new();
    SET.get_or_init(Default::default)
}

struct Busy(String);
impl Busy {
    fn take(chat: &str) -> Option<Self> {
        busy().lock().unwrap().insert(chat.to_string()).then(|| Busy(chat.to_string()))
    }
}
impl Drop for Busy {
    fn drop(&mut self) {
        busy().lock().unwrap().remove(&self.0);
    }
}

// ── Git ──────────────────────────────────────────────────────────────────────

/// Commits made by the engine (a merge, a worker's leftovers) are the user's own where git knows who
/// they are, else signed as the app.
async fn ident(dir: &Path) -> Vec<&'static str> {
    if git(dir, &["config", "user.email"]).await.is_ok_and(|e| !e.trim().is_empty()) {
        vec![]
    } else {
        vec!["-c", "user.name=MultiZone", "-c", "user.email=goals@multizone.invalid"]
    }
}

async fn git_id(dir: &Path, args: &[&str]) -> AppResult<String> {
    let mut all = ident(dir).await;
    all.extend_from_slice(args);
    git(dir, &all).await
}

#[derive(Debug, PartialEq, Eq)]
pub enum Merge {
    /// Merged and the check passed; the diff's short stat.
    Merged(String),
    /// The branch has nothing the goal branch lacks.
    NoChange,
    /// Merging conflicted (the files); the goal branch is as it was.
    Conflict(String),
    /// The check failed after merging (its output's tail); the merge was undone.
    TestsFailed(String),
}

/// The files a merge under way conflicts in, by the names they have (git escapes one that isn't Latin unless told `-z`).
async fn clashing(dir: &Path) -> String {
    let files = git(dir, &["diff", "--name-only", "--diff-filter=U", "-z"]).await.unwrap_or_default();
    files.split('\0').filter(|f| !f.is_empty()).collect::<Vec<_>>().join(", ")
}

/// Starts [`merge_item`]'s error when the check never ran, which is no verdict on the item's work.
const CANT_CHECK: &str = "the project's check can't be run: ";

/// Merge `branch` into the branch checked out in `goal_dir`, gated by `test_command`.
/// The goal worktree is the engine's: anything left in it is discarded first.
pub async fn merge_item(goal_dir: &Path, branch: &str, test_command: Option<&str>, limit: Duration, zone_config: &Value) -> AppResult<Merge> {
    git(goal_dir, &["reset", "-q", "--hard"]).await?;
    git(goal_dir, &["clean", "-fdq"]).await?;
    let ahead = git(goal_dir, &["rev-list", "--count", &format!("HEAD..{branch}")]).await?;
    if ahead.trim() == "0" {
        // Merged already, and the app closed before the item was marked so?
        let last = git(goal_dir, &["log", "-1", "--merges", "--fixed-strings", "--grep", &format!("goal: merge {branch}"), "--format=%H %P", "HEAD"]).await?;
        let tip = git(goal_dir, &["rev-parse", branch]).await?;
        return Ok(match last.split_whitespace().collect::<Vec<_>>()[..] {
            [merge, before, merged] if merged == tip.trim() => Merge::Merged(git(goal_dir, &["diff", "--shortstat", before, merge]).await?.trim().to_string()),
            _ => Merge::NoChange,
        });
    }
    let stat = git(goal_dir, &["diff", "--shortstat", &format!("HEAD...{branch}")]).await.unwrap_or_default();
    // Committed only once the check has passed: a crash during it must not leave an unchecked merge on the goal branch.
    if let Err(e) = git_id(goal_dir, &["merge", "--no-ff", "--no-commit", "-q", branch]).await {
        let files = clashing(goal_dir).await;
        let _ = git(goal_dir, &["merge", "--abort"]).await;
        if matches!(e, AppError::Invalid(_)) {
            return Err(e); // the project's git settings, not a clash of two changes
        }
        if files.is_empty() {
            return Err(e); // git itself failed: a full disk, say
        }
        return Ok(Merge::Conflict(files));
    }
    if let Some(cmd) = test_command.map(str::trim).filter(|c| !c.is_empty()) {
        let run = crate::compete::run_tests(goal_dir, cmd, limit, zone_config).await;
        if !run.passed() {
            git(goal_dir, &["reset", "-q", "--hard"]).await?;
            if run.not_run {
                return Err(AppError::Other(format!("{CANT_CHECK}{}", run.tail)));
            }
            // Silent checks happen (`test -f x`): the reason must not be empty.
            let silent = run.exit_code.filter(|_| run.tail.trim().is_empty()).map(|c| format!("It printed nothing and ended with exit code {c}."));
            return Ok(Merge::TestsFailed(silent.unwrap_or(run.tail)));
        }
    }
    git_id(goal_dir, &["commit", "-q", "--no-verify", "-m", &format!("goal: merge {branch}")]).await?;
    Ok(Merge::Merged(stat.trim().to_string()))
}

async fn remove_worktree(folder: &Path, dir: &Path) {
    let _ = git(folder, &["worktree", "remove", "--force", &dir.to_string_lossy()]).await;
    let _ = std::fs::remove_dir_all(dir);
    let _ = git(folder, &["worktree", "prune"]).await;
}

/// Commit on `branch` what a worker left uncommitted in `dir` (no hooks, ignored files left out). True when removing the
/// worktree now loses nothing; false when the commit failed, the work isn't on a branch, or it holds a repository of its own.
/// Err: the project's git settings stand in the way, said for the user.
async fn commit_left(dir: &Path, branch: &str, message: &str) -> AppResult<bool> {
    if !dir.join(".git").exists() {
        return Ok(!dir.exists() || std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_none()));
    }
    if unfinished_worktree(dir) {
        // A commit would delete what isn't written: kept if anyone worked in it, else it holds nothing.
        return Ok(!half_made_has_work(dir).await);
    }
    let Ok(head) = git(dir, &["symbolic-ref", "-q", "HEAD"]).await else { return Ok(false) }; // detached: a commit would go with the worktree
    let status = ["status", "--porcelain", "--untracked-files=normal"]; // said, or a user's config can hide the new files
    let clean = |s: AppResult<String>| s.is_ok_and(|s| s.trim().is_empty());
    if !clean(git(dir, &status).await) {
        // As git has it: on a Mac it keeps an "é" given in two characters as one.
        if head.trim() != git(dir, &["for-each-ref", "--format=%(refname)", &format!("refs/heads/{branch}")]).await?.trim() {
            return Ok(false);
        }
        match git(dir, &["add", "-A"]).await {
            Err(e) if matches!(e, AppError::Invalid(_)) || goal_wait::cannot_write(&e.to_string()) => return Err(e),
            Err(_) => return Ok(false),
            Ok(_) => {}
        }
        match git_id(dir, &["commit", "-q", "-m", message]).await {
            Err(e) if goal_wait::cannot_write(&e.to_string()) => return Err(e),
            Err(_) => return Ok(false),
            Ok(_) if !clean(git(dir, &status).await) => return Ok(false),
            Ok(_) => {}
        }
    }
    // A repository made inside is committed as a pointer only: its files are nowhere else.
    Ok(git(dir, &["ls-files", "-s", "-z"]).await.is_ok_and(|l| !l.split('\0').any(|e| e.starts_with("160000 ") && e.split_once('\t').is_some_and(|(_, p)| dir.join(p).join(".git").exists()))))
}

/// A half made item folder that was worked in is moved beside itself, untouched, so a new one can be made where it was.
async fn step_round(folder: &Path, dir: &Path) -> AppResult<()> {
    if !unfinished_worktree(dir) || !half_made_has_work(dir).await {
        return Ok(());
    }
    let name = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let aside = dir.with_file_name(format!("{name}-set-aside-{}", &new_id()[..6]));
    std::fs::rename(dir, &aside)?;
    tracing::warn!("a half made worker folder had changes in it; they are left in {}", aside.display());
    let _ = git(folder, &["worktree", "prune"]).await; // or its branch still counts as checked out
    Ok(())
}

/// The folders `step_round` moved aside from this one, for the item's card to say where they are.
fn moved_aside(dir: &Path) -> Vec<PathBuf> {
    let prefix = format!("{}-set-aside-", dir.file_name().unwrap_or_default().to_string_lossy());
    let beside = dir.parent().and_then(|p| std::fs::read_dir(p).ok()).into_iter().flatten().flatten();
    beside.filter(|e| e.file_name().to_string_lossy().starts_with(&prefix)).map(|e| e.path()).collect()
}

/// An item's worktree goes once its work is on its branch; else it stays where it is.
async fn retire_worktree(folder: &Path, dir: &Path, branch: &str, message: &str) -> bool {
    let safe = commit_left(dir, branch, message).await.unwrap_or(false);
    if safe {
        remove_worktree(folder, dir).await;
    }
    safe
}

/// Every file under a goal's folder, relative to it (links are not followed).
fn files_in(root: &Path) -> Vec<String> {
    let (mut out, mut dirs) = (vec![], vec![root.to_path_buf()]);
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                dirs.push(e.path());
            } else if let Ok(rel) = e.path().strip_prefix(root) {
                out.push(crate::turn_changes::slash(rel));
            }
        }
    }
    out.sort();
    out
}

/// A deleted goal's folder goes only when nothing is left in it: `remove_dir` refuses one that holds anything.
fn drop_if_empty(root: &Path) {
    let _ = std::fs::remove_dir(root);
}

fn goal_root(app: &AppHandle, id: &str) -> AppResult<PathBuf> {
    Ok(crate::util::data_dir(app).map_err(|e| AppError::Other(e.to_string()))?.join("goals").join(id))
}

/// The goal worktree, made again if something removed it.
async fn goal_dir(app: &AppHandle, goal: &Goal) -> AppResult<PathBuf> {
    let dir = goal_root(app, &goal.id)?.join("goal");
    if !dir.join(".git").exists() || unfinished_worktree(&dir) {
        let _ = git(Path::new(&goal.folder), &["worktree", "prune"]).await;
        add_worktree(Path::new(&goal.folder), &dir, &[&dir.to_string_lossy(), &goal.goal_branch]).await?;
    }
    Ok(dir)
}

// ── Lifecycle ────────────────────────────────────────────────────────────────

/// Why a code goal's folder can't be used before git is asked, or None. A mistyped path says so, not "give a folder".
fn folder_problem(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Some("give `folder`: a git folder on this computer (for a goal that isn't code, pick “Research, writing or planning”, or `kind: \"general\"` over the API)".into());
    }
    (!Path::new(raw).is_dir()).then(|| format!("{raw} isn't a folder on this computer: check the path"))
}

async fn check_zones(db: &SqlitePool, lead: &str, worker: Option<&str>) -> AppResult<()> {
    for z in [Some(lead), worker].into_iter().flatten().filter(|z| !z.is_empty()) {
        let found: Option<String> = sqlx::query_scalar("SELECT id FROM zones WHERE id = ?1").bind(z).fetch_optional(db).await?;
        found.ok_or_else(|| AppError::NotFound(format!("zone {z}")))?;
        crate::commands::zones::none_of_a_chat(db, &[z]).await?;
    }
    Ok(())
}

/// The project a goal belongs to: the one named, else the one that works in the goal's folder.
async fn project_of(db: &SqlitePool, named: Option<&str>, folder: &Path) -> AppResult<Option<String>> {
    if let Some(p) = named.filter(|p| !p.is_empty()) {
        let found: Option<String> = sqlx::query_scalar("SELECT id FROM projects WHERE id = ?1").bind(p).fetch_optional(db).await?;
        return found.map(Some).ok_or_else(|| AppError::NotFound(format!("project {p}")));
    }
    if folder.as_os_str().is_empty() {
        return Ok(None);
    }
    // By the folder itself, not its text: git writes `C:/Work/tides` for a project kept as `C:\Work\tides`. Of two on one folder the last here wins: one that isn't archived, then the oldest.
    let all: Vec<(String, String, String)> =
        sqlx::query_as("SELECT id, name, directory FROM projects WHERE TRIM(COALESCE(directory, '')) <> '' AND deleting_at IS NULL ORDER BY archived_at IS NULL, created_at DESC").fetch_all(db).await?;
    let folder = folder.canonicalize().map_or_else(|_| folder.to_path_buf(), |f| crate::grants::strip_verbatim(&f));
    Ok(crate::grants::best_project(&folder, &all).filter(|p| p.exact).map(|p| p.project_id))
}

/// Who leads a goal that names no zone: the project's own zone, else the first one that can do the work
/// (a goal with a folder needs the file tools: a zone without them can only fail every item; any other, a zone made for
/// several steps: the oldest one on a new install only gives its opinion).
async fn default_lead(db: &SqlitePool, project: Option<&str>, files: bool) -> AppResult<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM zones WHERE chat_id IS NULL
          ORDER BY id = COALESCE((SELECT default_zone_id FROM projects WHERE id = ?1), '') DESC,
                   COALESCE(tools_enabled, '') LIKE CASE WHEN ?2 THEN '%\"file\\_system\"%' ELSE '%\"plan\"%' END ESCAPE '\\' DESC, created_at
          LIMIT 1",
    )
    .bind(project)
    .bind(files)
    .fetch_optional(db)
    .await?)
}

/// git's `--shortstat` line the way the app shows changes: "2 files changed (+5 −1)".
fn plain_stat(stat: &str) -> String {
    let n = |word: &str| stat.split(", ").find(|p| p.contains(word)).and_then(|p| p.trim().split(' ').next()).unwrap_or("0").to_string();
    match stat.split(", ").next().map(str::trim) {
        Some(files) if !files.is_empty() => format!("{files} (+{} −{})", n("insertion"), n("deletion")),
        _ => "no file changes".into(),
    }
}

pub(crate) fn count(n: i64, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// What [`create`] has worked out for a new goal's rows.
struct NewGoal<'a> {
    id: &'a str,
    title: &'a str,
    description: &'a str,
    folder: &'a Path,
    base: &'a str,
    goal_branch: &'a str,
    lead_zone: &'a str,
    project: Option<String>,
    dir: &'a Path,
    kind: &'a str,
    checkin: i64,
    max_workers: i64,
    board_id: Option<String>,
    template_id: Option<String>,
}

/// The new goal's lead chat, check-in, row and template plan, saved together; the check-in's id.
async fn save_new(db: &SqlitePool, input: GoalInput, g: NewGoal<'_>, plan: &[Value]) -> AppResult<String> {
    // All or nothing: stopped halfway there would be a chat no goal owns, and a check-in that fires into it.
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let chat = crate::commands::chats::insert_chat_in(&mut tx, Some(g.lead_zone.to_string()), g.project).await?;
    crate::commands::chats::set_title(&mut *tx, &chat.id, &format!("Goal: {}", g.title), false).await?;
    sqlx::query("UPDATE chats SET work_dir = ?1 WHERE id = ?2").bind(g.dir.to_string_lossy().as_ref()).bind(&chat.id).execute(&mut *tx).await?;
    let now = now_ts();
    let schedule_id = crate::schedule::upsert_in(
        &mut tx,
        crate::schedule::ScheduleInput {
            name: format!("Goal check-in: {}", g.title),
            prompt: CHECKIN_PROMPT.into(),
            target: Some("chat".into()),
            chat_id: Some(chat.id.clone()),
            repeat: Some("interval".into()),
            interval_minutes: Some(g.checkin),
            run_at: Some(now + g.checkin * 60_000),
            ..Default::default()
        },
        None,
    )
    .await?;
    sqlx::query(
        "INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, lead_zone_id, worker_zone_id, worker_model,
                            lead_chat_id, test_command, cap_usd, deadline_at, checkin_minutes, schedule_id, max_workers, sandboxed,
                            status, created_at, updated_at, kind, finish_line, board_id, template_id, uncounted_micros)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, 'planning', ?18, ?18, ?19, ?20, ?21, ?22, 0)",
    )
    .bind(g.id)
    .bind(g.title)
    .bind(g.description)
    .bind(g.folder.to_string_lossy().as_ref())
    .bind(g.base)
    .bind(g.goal_branch)
    .bind(g.lead_zone)
    .bind(input.worker_zone_id.filter(|z| !z.is_empty()))
    .bind(input.worker_model.map(|m| m.trim().to_string()).filter(|m| !m.is_empty()))
    .bind(&chat.id)
    .bind(input.test_command.map(|c| c.trim().to_string()).filter(|c| !c.is_empty() && g.kind != "general"))
    .bind(input.cap_usd)
    .bind(input.deadline_at)
    .bind(g.checkin)
    .bind(&schedule_id)
    .bind(g.max_workers)
    .bind(input.sandboxed.unwrap_or(true))
    .bind(now)
    .bind(g.kind)
    .bind(input.finish_line.map(|f| f.trim().to_string()).filter(|f| !f.is_empty()))
    .bind(&g.board_id)
    .bind(&g.template_id)
    .execute(&mut *tx)
    .await?;
    if g.template_id.is_some() {
        sqlx::query("UPDATE goal_templates SET uses = uses + 1 WHERE id = ?1").bind(&g.template_id).execute(&mut *tx).await?;
    }
    // A template's plan: the lead starts from it instead of planning from scratch (it can still change it at a check-in).
    if !plan.is_empty() {
        plan_in(&mut tx, g.id, plan).await?;
    }
    tx.commit().await?;
    Ok(schedule_id)
}

pub async fn create(app: &AppHandle, mut input: GoalInput) -> AppResult<Goal> {
    let db = &app.state::<AppState>().db.clone();
    let bad = |m: &str| AppError::Invalid(m.to_string());
    let mut plan = Vec::new();
    let template_id = input.template_id.clone().filter(|t| !t.is_empty());
    if let Some(tid) = &template_id {
        let t = crate::goal_templates::get(db, tid).await?;
        let params = input.params.clone().unwrap_or_else(|| json!({}));
        plan = crate::goal_templates::apply(&mut input, &t, &params)?;
    }
    let description = input.description.trim().to_string();
    if description.is_empty() {
        return Err(bad("describe the goal"));
    }
    let kind = match input.kind.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        Some(k @ ("code" | "general")) => k.to_string(),
        Some(k) => return Err(bad(&format!("`kind` is code or general, not {k}"))),
        None => if input.folder.trim().is_empty() { "general" } else { "code" }.to_string(),
    };
    let general = kind == "general";
    // A general goal has no git folder: its lead and workers get scratch folders under the goal's, or, when
    // it is given a folder, one private copy of it (the user's own is only written by Apply).
    let (folder, base) = if general {
        match input.folder.trim() {
            "" => (PathBuf::new(), String::new()),
            f => {
                if let Some(problem) = folder_problem(f) {
                    return Err(bad(&problem));
                }
                (PathBuf::from(f), String::new())
            }
        }
    } else {
        let folder = PathBuf::from(input.folder.trim());
        if let Some(problem) = folder_problem(&input.folder) {
            return Err(bad(&problem));
        }
        let top = git(&folder, &["rev-parse", "--show-toplevel"])
            .await
            .map_err(|_| bad("that folder isn't in a git repository; a code goal needs one (for a goal that isn't code, pick “Research, writing or planning”, or `kind: \"general\"` over the API)"))?;
        let folder = PathBuf::from(top.trim());
        let base = match input.base_branch.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
            Some(b) => b.to_string(),
            None => git(&folder, &["rev-parse", "--abbrev-ref", "HEAD"]).await?.trim().to_string(),
        };
        if base == "HEAD" || git(&folder, &["rev-parse", "--verify", "-q", &format!("{base}^{{commit}}")]).await.is_err() {
            return Err(bad("the repository has no branch to start from; give `baseBranch`"));
        }
        (folder, base)
    };
    if input.cap_usd.is_some_and(|c| !(c.is_finite() && c > 0.0)) {
        return Err(bad("`capUsd` must be more than 0, or left out for no cap"));
    }
    let checkin = input.checkin_minutes.unwrap_or(60).clamp(5, 7 * 24 * 60);
    // Code: one or two workers at a time (each a worktree and a build). General: up to Settings' ceiling (3).
    let max_workers = worker_limit(general, input.max_workers, setting_n(db, "goalMaxWorkers", 3).await);
    let title = input
        .title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(String::from)
        .unwrap_or_else(|| clip(description.lines().next().unwrap_or("Goal"), 60));
    let project = project_of(db, input.project_id.as_deref().map(str::trim), &folder).await?;
    let lead_zone = match input.lead_zone_id.clone().filter(|z| !z.is_empty()) {
        Some(z) => z,
        None => default_lead(db, project.as_deref(), !folder.as_os_str().is_empty())
            .await?
            .ok_or_else(|| bad("there is no zone to lead the goal; make one first"))?,
    };
    check_zones(db, &lead_zone, input.worker_zone_id.as_deref()).await?;
    if let Some(agent) = &input.from_agent {
        for zone in std::iter::once(&lead_zone).chain(input.worker_zone_id.as_ref().filter(|z| !z.is_empty())) {
            crate::api::credentials::work_filed(db, agent, project.as_deref(), Some(zone)).await?;
        }
    }

    let id = new_id();
    let dir = goal_root(app, &id)?.join("goal");
    let (goal_branch, board_id) = if general {
        if folder.as_os_str().is_empty() {
            std::fs::create_dir_all(&dir)?;
        } else {
            if let Some(why) = no_room(db, &dir).await {
                return Err(bad(&format!("not started: {why}, and a copy of the folder needs room (free some space, or lower the floor in Settings, Chat)")));
            }
            let copy = crate::compete::isolate(&folder, &dir).await?;
            crate::util::atomic::write(&goal_root(app, &id)?.join("copy.json"), &serde_json::to_vec(&copy)?)?;
        }
        let finish = input.finish_line.as_deref().map(str::trim).filter(|f| !f.is_empty()).unwrap_or(&description);
        let head = json!({ "t": "text", "id": new_id(), "c": "ink", "x": 40, "y": 40, "size": 22, "s": format!("Goal: {title}\nDone when: {}", clip(finish, 300)) });
        let board = crate::commands::boards::create(db, &json!({ "title": format!("Goal: {title}"), "items": [head] })).await?;
        crate::commands::boards::announce(app, &board.id, false, None);
        (String::new(), Some(board.id))
    } else {
        let goal_branch = format!("goal/{}-{}", slug(&title, 30), &id.replace('-', "")[..6]);
        git(&folder, &["branch", &goal_branch, &base]).await?;
        if let Err(e) = add_worktree(&folder, &dir, &[&dir.to_string_lossy(), &goal_branch]).await {
            let _ = git(&folder, &["branch", "-D", &goal_branch]).await;
            return Err(e);
        }
        (goal_branch, None)
    };
    let new = NewGoal { id: &id, title: &title, description: &description, folder: &folder, base: &base, goal_branch: &goal_branch, lead_zone: &lead_zone, project, dir: &dir, kind: &kind, checkin, max_workers, board_id, template_id };
    let schedule_id = save_new(db, input, new, &plan).await?;
    let _ = app.emit("chats-changed", json!({}));
    let _ = app.emit("schedules-changed", json!({ "id": schedule_id }));
    changed(app, &id);
    kick(app, &id);
    get(db, &id).await
}

/// Advance the goal in the background.
pub fn kick(app: &AppHandle, id: &str) {
    let (app, id) = (app.clone(), id.to_string());
    tauri::async_runtime::spawn(async move {
        let db = app.state::<AppState>().db.clone();
        if let Err(e) = results::as_goal_holder(&db, &id, advance(&app, &id)).await {
            tracing::warn!("goal {id}: {e}");
            set_note(&db, &id, Some(&format!("Stuck: {e}"))).await;
            changed(&app, &id);
        }
    });
}

/// One engine step: plan if there is no plan, finish if every item is settled, else start workers
/// on pending items while the spend allows.
async fn advance(app: &AppHandle, id: &str) -> AppResult<()> {
    let db = app.state::<AppState>().db.clone();
    let lock = lock_for(id);
    let guard = lock.lock().await;
    let Some(_held) = results::hold_goal(&db, id).await? else { return Ok(()) };
    let goal = get(&db, id).await?;
    // No turn starts in a locked chat: it goes on when that is unlocked ([`start`]).
    if !matches!(goal.status.as_str(), "planning" | "running") || goal_wait::holding(id) || results::goal_shut(&db, &goal).await {
        return Ok(());
    }
    if let Some(why) = folder_gone(&goal) {
        wait_out(app, &goal, &why, Some(now_ts() + 60_000), Some(PUT_BACK)).await;
        return Ok(());
    }
    if goal_wait::why(id).is_some_and(|w| w.starts_with(NO_FOLDER)) {
        went_on(&db, id).await; // it is back
    }
    let all = items(&db, id).await?;
    if all.is_empty() {
        drop(guard);
        return plan_turn(app, &goal).await;
    }
    if goal.status == "planning" {
        set_status(&db, id, "running", None).await?;
        settle_own(&db, id).await; // "No plan yet"
    }
    if !all.iter().any(|i| matches!(i.status.as_str(), "pending" | "working")) {
        // A failed item's card goes to the lead (answered or not) at a check-in before the goal ends,
        // so the user's call on it can still become new items.
        let waiting: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM goal_cards c JOIN goal_items i ON i.id = c.item_id
              WHERE i.goal_id = ?1 AND i.status = 'failed' AND c.kind = 'question' AND c.fed_back_at IS NULL",
        )
        .bind(id)
        .fetch_one(&db)
        .await?;
        if waiting > 0 {
            let note = format!("Waiting for you: {} couldn't finish. Answer {}; the lead reads your {} at the next check-in.", count(waiting, "item"), if waiting == 1 { "its card" } else { "their cards" }, if waiting == 1 { "answer" } else { "answers" });
            set_note(&db, id, Some(&note)).await;
            changed(app, id);
            return Ok(());
        }
        // Nor does it end over a question of the lead's own: the answer may be more work.
        let asked: Option<String> = sqlx::query_scalar("SELECT question FROM goal_cards WHERE goal_id = ?1 AND kind = 'question' AND item_id IS NULL AND answered_at IS NULL AND id NOT LIKE 'own-%' ORDER BY created_at LIMIT 1").bind(id).fetch_optional(&db).await?;
        if let Some(q) = asked {
            set_note(&db, id, Some(&format!("Waiting for your answer: {} Everything else is done.", clip(&q, 300)))).await;
            changed(app, id);
            return Ok(());
        }
        if goal.general() {
            drop(guard);
            return finish_check(app, &goal).await;
        }
        return finish_goal(app, &goal, None).await;
    }
    let spent = spend(&db, &goal).await.usd();
    match pace(spent, goal.cap_usd, goal.created_at, goal.deadline_at, now_ts()) {
        Pace::Stop => return stop_at_cap(app, &goal).await,
        Pace::Wait => {
            goal_wait::wake(id, line_reaches(spent, &goal)); // not only at the next check-in
            set_note(&db, id, Some(&pace_note(spent, &goal))).await;
            changed(app, id);
            return Ok(());
        }
        Pace::Go => {}
    }
    let working = all.iter().filter(|i| i.status == "working").count() as i64;
    let limit = worker_limit(goal.general(), Some(goal.max_workers), setting_n(&db, "goalMaxWorkers", 3).await);
    let free = (limit - working).max(0) as usize;
    if free > 0 && all.iter().any(|i| i.status == "pending") {
        let root = goal_root(app, id)?;
        if let Some(why) = disk_hold(free_bytes(&root).await, setting_n(&db, "goalMinFreeGb", 5).await) {
            if !goal.note.as_deref().is_some_and(|n| n.starts_with("Waiting: the disk")) {
                add_card(&db, id, None, "note", "Waiting for disk space", &why, None).await?;
                announce(app, &db, &goal, Some((format!("{}: waiting for disk space", goal.title), why.clone()))).await;
            }
            set_note(&db, id, Some(&why)).await;
            goal_wait::wake(id, now_ts() + DISK_LOOK_MS); // nothing else says when there is room again
            changed(app, id);
            return Ok(());
        }
    }
    let going = going(&db, id).await;
    if all.iter().any(|i| i.status == "pending" && i.chat_id.as_ref().is_some_and(|c| going.contains(c))) {
        goal_wait::wake(id, now_ts() + 5_000); // once it is back, or gone and made again
    }
    for it in all.iter().filter(|i| i.status == "pending" && !i.chat_id.as_ref().is_some_and(|c| going.contains(c))).take(free) {
        if let Err(e) = start_worker(app, &goal, it).await {
            if goal_wait::cannot_write(&e.to_string()) {
                let (why, ask) = disk_refused(&goal, &e);
                wait_out(app, &goal, &why, None, Some(&ask)).await;
                return Ok(());
            }
            let why = format!("Couldn't start a worker: {e}");
            settle(&db, it, "failed", &why, ("question", "Couldn't start", &why, Some("Tell the lead what to do about it."))).await?;
            announce(app, &db, &goal, Some((format!("{}: an item couldn't start", goal.title), why))).await;
        }
    }
    set_note(&db, id, None).await;
    changed(app, id);
    Ok(())
}

/// (why, what to do), with git's own words in the log.
fn disk_refused(goal: &Goal, e: &AppError) -> (String, String) {
    tracing::warn!("goal {}: the disk refused a write: {e}", goal.id);
    ("the disk is full, or can't be written to".into(), format!("Free some space on the disk, or make {} writable again. The goal then goes on by itself.", if goal.folder.is_empty() { "it" } else { &goal.folder }))
}

/// The same for a check that couldn't be started.
fn cant_check(e: &AppError) -> (String, String) {
    let e = e.to_string();
    let why = e.split_once(CANT_CHECK).map_or("", |(_, why)| why).replace("Ask the user to delete", "Delete");
    ("the project's check can't be run".into(), format!("{}. The goal then goes on by itself.", upper_first(why.trim_end_matches('.'))))
}

async fn plan_turn(app: &AppHandle, goal: &Goal) -> AppResult<()> {
    let Some(lead) = goal.lead_chat_id.clone() else { return Err(AppError::Invalid("the goal has no lead chat".into())) };
    let Some(_busy) = Busy::take(&lead) else { return Ok(()) };
    let state = app.state::<AppState>();
    let db = state.db.clone();
    set_note(&db, &goal.id, Some("The lead is writing the plan.")).await;
    changed(app, &goal.id);
    let (note, prompt) = if goal.general() {
        (
            format!("This message was sent by the goal \"{}\", not typed by the user. The goal is done when: {}", goal.title, goal.finish_text()),
            PLAN_PROMPT_GENERAL,
        )
    } else {
        (
            format!(
                "This message was sent by the goal \"{}\", not typed by the user. Your folder is the goal's own git worktree, \
                 on branch {} (from {}).{}",
                goal.title,
                goal.goal_branch,
                goal.base_branch,
                goal.test_command.as_deref().map(|c| format!(" The project's check is `{c}`.")).unwrap_or_default(),
            ),
            PLAN_PROMPT,
        )
    };
    let parts = vec![
        InputPart::HiddenText { text: note },
        // The goal last: what the lead acts on (and where a mock's script= rides).
        InputPart::Text { text: format!("{prompt}{GOAL_MARK}{}", goal.description) },
    ];
    let end = lead_turn(app, goal, &lead, parts).await?;
    if items(&db, &goal.id).await?.is_empty() {
        let why = match end {
            Lead::None(Some(_)) => return Ok(()),
            Lead::None(None) => {
                set_live_note(&db, &goal.id, "The lead was stopped before it wrote a plan. **Check in now** to go on, or say more in the lead's chat.").await;
                changed(app, &goal.id);
                return Ok(());
            }
            Lead::Failed(e) => failed_words("The lead", &e),
            Lead::Said(_) => "The lead wrote no plan.".to_string(),
        };
        // Said once, not at every check-in; and it doesn't go on trying (and spending) for ever.
        if lead_missed(&goal.id) >= MAX_LEAD_MISSES {
            settle_own(&db, &goal.id).await;
            lead_misses().lock().unwrap().remove(&goal.id);
            return stop_for(app, goal, "The lead has written no plan", &format!("It was asked {MAX_LEAD_MISSES} times. {why}"), "Try another lead model or other words, or press Resume to let it try again.").await;
        }
        set_live_note(&db, &goal.id, &format!("{why} It tries again at the next check-in. You can say more in the lead's chat.")).await;
        let said: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM goal_cards WHERE goal_id = ?1 AND id LIKE 'own-%' AND answered_at IS NULL").bind(&goal.id).fetch_one(&db).await?;
        if said == 0 {
            own_question(&db, &goal.id, "No plan yet", &why, "Check in now to try again, say more in the lead's chat, or cancel it.").await?;
        }
        announce(app, &db, goal, (said == 0).then(|| (format!("{}: no plan yet", goal.title), "The lead's first try gave no plan. It tries again at the next check-in.".into()))).await;
        return Ok(());
    }
    kick(app, &goal.id);
    Ok(())
}

fn worker_brief(goal: &Goal, dir: &Path, branch: &str) -> String {
    if goal.has_copy() {
        return format!(
            "You are a worker on the goal \"{}\": {}\n\nDo the one item you are given. You work in a private copy of the user's folder at {}; change files only there: \
             the user's own folder is untouched until they review your changes and apply them. Other workers work in the same copy, so touch \
             only the files your item needs and give new files names that belong to your item. Nobody is watching, so don't ask; decide \
             sensibly and say what you assumed. Then reply with a short summary of what you did and found in plain Markdown, and end with a \
             \"Sources:\" list of any links you used, one per line.",
            goal.title,
            clip(&goal.description, 800),
            dir.display(),
        );
    }
    if goal.general() {
        return format!(
            "You are a worker on the goal \"{}\": {}\n\nDo the one item you are given with your tools (web search, the browser, \
             files, boards: whatever you have). Nobody is watching, so don't ask; decide sensibly and say what you assumed. If you \
             write files, write them in {}. Then reply with the result itself (the facts, the draft or the plan the item asks for) \
             in plain Markdown, and end with a \"Sources:\" list of the links you used, one per line. Your reply goes on the goal's board.",
            goal.title,
            clip(&goal.description, 800),
            dir.display(),
        );
    }
    let check = goal
        .test_command
        .as_deref()
        .map(|c| format!(" The project's check is `{c}`: run it before you commit; your item is only merged when it passes."))
        .unwrap_or_default();
    format!(
        "You are a worker on the goal \"{}\": {}\n\nYou work in your own git worktree at {}, on branch {branch}. Change files \
         only there. Do the one item you are given, then commit it (`git add -A && git commit -m \"<what changed>\"`).{check} \
         Don't push, merge or switch branches. Then reply in 2 to 4 plain lines: what changed for the user, and anything left undone.",
        goal.title,
        clip(&goal.description, 800),
        dir.display(),
    )
}

async fn start_worker(app: &AppHandle, goal: &Goal, it: &GoalItem) -> AppResult<()> {
    let db = app.state::<AppState>().db.clone();
    let folder = Path::new(&goal.folder);
    let branch = it.branch.clone().unwrap_or_else(|| format!("{}--{}-{}", goal.goal_branch, it.position, slug(&it.title, 24)));
    let dir = goal_root(app, &goal.id)?.join(if goal.has_copy() { "goal".to_string() } else { format!("item-{}", it.position) });
    if goal.has_copy() {
        // The goal's one copy of the user's folder: every worker works in it.
    } else if goal.general() {
        std::fs::create_dir_all(&dir)?;
    } else {
        step_round(folder, &dir).await?;
    }
    if !goal.has_copy() && !goal.general() && (!dir.join(".git").exists() || unfinished_worktree(&dir)) {
        let _ = git(folder, &["worktree", "prune"]).await;
        let path = dir.to_string_lossy().into_owned();
        if git(folder, &["rev-parse", "--verify", "-q", &format!("refs/heads/{branch}")]).await.is_ok() {
            add_worktree(folder, &dir, &[&path, &branch]).await?;
        } else {
            add_worktree(folder, &dir, &["-b", &branch, &path, &goal.goal_branch]).await?;
        }
    }
    let lead_zone: Option<String> = match &goal.lead_zone_id {
        Some(z) => Some(z.clone()),
        None => sqlx::query_scalar("SELECT zone_id FROM chats WHERE id = ?1").bind(&goal.lead_chat_id).fetch_optional(&db).await?.flatten(),
    };
    let zone_id = goal.worker_zone_id.clone().or(lead_zone.clone()).ok_or_else(|| AppError::Invalid("no zone for the workers".into()))?;
    let tools_raw: Option<String> = sqlx::query_scalar("SELECT tools_enabled FROM zones WHERE id = ?1").bind(&zone_id).fetch_optional(&db).await?;
    let tools: Vec<String> = serde_json::from_str::<Vec<String>>(&tools_raw.unwrap_or_default())
        .unwrap_or_default()
        .into_iter()
        .filter(|t| !matches!(t.as_str(), "subchat" | "teamwork"))
        .collect();
    let mut spec = json!({
        "name": format!("Worker: {}", clip(&it.title, 40)),
        "instructions": worker_brief(goal, &dir, &branch),
        "tools": tools,
        // A record only: the switch rides each turn (`goal_turn`).
        "sandboxed": goal.sandboxed,
    });
    if let Some(m) = it.model.as_ref().or(goal.worker_model.as_ref()) {
        spec["model"] = json!(m);
    }
    let reuse = match &it.chat_id {
        Some(c) => sqlx::query_scalar::<_, String>("SELECT id FROM chats WHERE id = ?1").bind(c).fetch_optional(&db).await?,
        None => None,
    };
    // Cut off by an outage, a limit or a Stop: it carries that turn on, rather than doing the item from the top again.
    let cut = match &reuse {
        Some(c) => crate::commands::messages::resume::turn_to_resume(&db, c, true).await.is_some(),
        None => false,
    };
    let past = crate::goal_estimate::history(&db, &goal.kind).await;
    // All or nothing: a worker's chat that its item doesn't point at would be left beside the one made next time.
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let chat = match reuse {
        Some(c) => {
            sqlx::query("UPDATE chats SET agent_spec = ?2 WHERE id = ?1").bind(&c).bind(spec.to_string()).execute(&mut *tx).await?; // another model since, say
            c
        }
        None => {
            // Deleted by the user: made again under its own id, which what it has cost goes by.
            let sub = it.chat_id.clone().unwrap_or_else(new_id);
            let now = now_ts();
            // Filed as the lead's chat is, so the project's instructions reach the worker too.
            sqlx::query(
                "INSERT INTO chats (id, title, zone_id, parent_chat_id, initiated_by_zone_id, created_at, updated_at, agent_spec, work_dir, project_id, project_context_enabled)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7, ?8, (SELECT project_id FROM chats WHERE id = ?4),
                         COALESCE((SELECT project_context_enabled FROM chats WHERE id = ?4), 0))",
            )
            .bind(&sub)
            .bind(format!("↳ Goal item {}: {}", it.position, clip(&it.title, 40)))
            .bind(&zone_id)
            .bind(&goal.lead_chat_id)
            .bind(lead_zone.as_deref().unwrap_or(&zone_id))
            .bind(now)
            .bind(spec.to_string())
            .bind(dir.to_string_lossy().as_ref())
            .execute(&mut *tx)
            .await?;
            sub
        }
    };
    // What we expect, kept once (a retry keeps the first guess) so the estimates can be scored later.
    let guess = crate::goal_estimate::one(&past, it, goal);
    if let Some((lo, hi)) = guess.ms {
        let _ = sqlx::query("UPDATE goal_items SET est_low_ms = ?2, est_high_ms = ?3, est_cost_micros = ?4 WHERE id = ?1 AND est_low_ms IS NULL")
            .bind(&it.id).bind(lo).bind(hi).bind(guess.mid_micros()).execute(&mut *tx).await;
    }
    sqlx::query("UPDATE goal_items SET status = 'working', branch = ?2, work_dir = ?3, chat_id = ?4, attempts = attempts + 1, note = NULL, updated_at = ?5 WHERE id = ?1")
        .bind(&it.id)
        .bind((!goal.general()).then_some(&branch))
        .bind(dir.to_string_lossy().as_ref())
        .bind(&chat)
        .bind(now_ts())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let _ = app.emit("chats-changed", json!({}));
    spawn_worker_turn(app, goal, &it.id, &chat, (!cut).then(|| item_text(it)));
    Ok(())
}

/// What a worker is told to do. One held at the spending limit (`held_at_cap`) hears why its last try wasn't taken.
fn item_text(it: &GoalItem) -> String {
    format!(
        "Item {} of the goal: {}{}{}",
        it.position,
        it.title,
        it.note.as_deref().map(|n| format!("\n\nYour last try wasn't taken: {n}")).unwrap_or_default(),
        // The detail last: what the worker acts on (and where a mock's script= rides).
        it.detail.as_deref().map(|d| format!("\n\n{d}")).unwrap_or_default()
    )
}

/// A goal's lead turn: nobody is watching, and the shell sandbox counts it as unattended
/// (the zone's or app's setting decides; on by default), unless the goal turned it off.
fn goal_turn(goal: &Goal) -> TurnOverride {
    TurnOverride { unattended: true, autonomous: true, sandbox: (!goal.sandboxed).then_some(false), ..Default::default() }
}

/// A worker turn begins: the item's start time is its first turn's, and the model that runs it is noted once.
async fn begin_turn(db: &SqlitePool, item_id: &str) {
    let _ = sqlx::query(
        "UPDATE goal_items SET started_at = COALESCE(started_at, ?2), model_used = COALESCE(model_used,
           model, (SELECT worker_model FROM goals WHERE id = goal_items.goal_id),
           (SELECT z.model FROM zones z JOIN chats c ON c.zone_id = z.id WHERE c.id = goal_items.chat_id)) WHERE id = ?1",
    )
    .bind(item_id)
    .bind(now_ts())
    .execute(db)
    .await;
}

/// A worker turn ended: its running time counts toward the item.
async fn add_active(db: &SqlitePool, item_id: &str, ms: i64) {
    let _ = sqlx::query("UPDATE goal_items SET active_ms = active_ms + ?2 WHERE id = ?1").bind(item_id).bind(ms.max(0)).execute(db).await;
}

/// An item ended: keep what its worker cost (`chat_spend`), so a deleted chat doesn't erase the history. A cost nobody knows is null.
async fn snapshot(db: impl sqlx::SqliteExecutor<'_>, item_id: &str, cost: Cost) {
    let _ = sqlx::query("UPDATE goal_items SET cost_micros = ?2, tokens = ?3 WHERE id = ?1").bind(item_id).bind(cost.known()).bind(cost.tokens).execute(db).await;
}

/// How an item ended, with its card, in one write: an app closed between the two left the item without its card for good.
/// Anything slow comes after it. False: the item has moved on since `it` was read.
async fn settle(db: &SqlitePool, it: &GoalItem, status: &str, note: &str, card: Ending<'_>) -> AppResult<bool> {
    let cost = chat_spend(db, it.chat_id.as_deref().unwrap_or("")).await;
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let done = sqlx::query("UPDATE goal_items SET status = ?2, note = ?3, finished_at = ?4, updated_at = ?4 WHERE id = ?1 AND status = ?5")
        .bind(&it.id).bind(status).bind(note).bind(now_ts()).bind(&it.status).execute(&mut *tx).await?;
    if done.rows_affected() == 0 {
        return Ok(false);
    }
    snapshot(&mut *tx, &it.id, cost).await;
    let (kind, title, body, question) = card;
    let mut body = body.to_string();
    for aside in it.work_dir.iter().flat_map(|d| moved_aside(Path::new(d))) {
        body += &format!("\n\nAn earlier, half-made folder with changes in it was left untouched in {}.", aside.display());
    }
    add_card(&mut *tx, &it.goal_id, Some(&it.id), kind, &format!("{title}: {}", it.title), &body, question).await?;
    tx.commit().await?;
    Ok(true)
}
/// The card's kind, what its title begins with, its body and its question.
type Ending<'a> = (&'a str, &'a str, &'a str, Option<&'a str>);

/// A settled item's worktree goes. One whose work couldn't be committed stays, and the item's card says where, once.
async fn tidy_item(db: &SqlitePool, folder: &Path, it: &GoalItem) {
    let (Some(dir), Some(branch)) = (&it.work_dir, &it.branch) else { return };
    if !retire_worktree(folder, Path::new(dir), branch, &leftovers(it)).await {
        let _ = sqlx::query(
            "UPDATE goal_cards SET body = body || ?2 WHERE id = (SELECT id FROM goal_cards WHERE item_id = ?1 ORDER BY created_at DESC, rowid DESC LIMIT 1) AND instr(body, ?2) = 0",
        )
        .bind(&it.id).bind(format!("\n\nSome of its work couldn't be committed; it is left in {dir}.")).execute(db).await;
    }
}

/// A worker's next turn: `text` sent to it, or None to carry on the turn a restart cut off.
fn spawn_worker_turn(app: &AppHandle, goal: &Goal, item_id: &str, chat: &str, text: Option<String>) {
    // A worker is a sub-agent the goal drives (no `ask_user`), sandboxed as the goal's turns are.
    let ov = TurnOverride { agent_driven: true, ..goal_turn(goal) };
    let (app, goal_id, item_id, chat) = (app.clone(), goal.id.clone(), item_id.to_string(), chat.to_string());
    // Until its work is taken in, also when the chat is locked meanwhile.
    let held = results::Held::new(goal.lead_chat_id.as_deref().unwrap_or(&goal.id));
    let db = app.state::<AppState>().db.clone();
    let id = goal_id.clone();
    let work = async move {
        let _held = held;
        let state = app.state::<AppState>();
        let (ctx, sink) = (EngineCtx::from_state(&state), StreamSink::tauri(app.clone()));
        // Cancelled between the asking and now: nothing was running to stop.
        if get(&state.db, &goal_id).await.is_ok_and(|g| g.status == "cancelled") {
            return;
        }
        free(&app, &chat).await;
        begin_turn(&state.db, &item_id).await;
        let worker = chat.clone();
        let since = now_ts();
        let turn = async {
            match text {
                Some(text) => crate::tools::subchat::run_turn_boxed_as(&ctx, &sink, &chat, vec![InputPart::Text { text }], ov).await,
                None => crate::commands::messages::resume::run_resume_owned_as(ctx, sink, chat, ov).await,
            }
        };
        // Without end: it only counts, and leaves the computer's sleep out.
        let mut awake = crate::util::clock::Awake(std::time::Duration::MAX);
        let Some(turn) = awake.within(turn).await else { return };
        add_active(&state.db, &item_id, (std::time::Duration::MAX - awake.0).as_millis() as i64).await;
        // A model's refusal is an event, not an error returned: without it the user is told only that nothing was done.
        let failed = match turn {
            Err(e) => Some(e.to_string()),
            Ok(_) => crate::events::turn_error_since(&state.db, &worker, since).await.ok().flatten(),
        };
        settle_item(&app, &goal_id, &item_id, failed).await;
    };
    tauri::async_runtime::spawn(async move { results::as_goal_holder(&db, &id, work).await });
}

/// [`finish_item`], then on with the goal. One that can't be finished says why, or it would be "working" for good.
async fn settle_item(app: &AppHandle, goal_id: &str, item_id: &str, turn_error: Option<String>) {
    let db = app.state::<AppState>().db.clone();
    let result = match set_aside(app, goal_id, item_id, turn_error).await {
        Ok(Some(turn_error)) => take_in(app, goal_id, item_id, turn_error).await,
        Ok(None) => Ok(()),
        Err(e) => Err(e),
    };
    if let Err(e) = result {
        tracing::warn!("goal {goal_id} item {item_id}: {e}");
        match give_up(&db, item_id, &e.to_string()).await {
            Ok(Some((goal, title))) => announce(app, &db, &goal, Some((format!("{}: an item needs you", goal.title), title))).await,
            Ok(None) => {}
            Err(e) => tracing::warn!("goal {goal_id} item {item_id}: {e}"),
        }
    }
    kick(app, goal_id);
}

/// [`finish_item`], once the project folder is there and the disk takes it: the work is done, so it waits rather than fails.
async fn take_in(app: &AppHandle, goal_id: &str, item_id: &str, turn_error: Option<String>) -> AppResult<()> {
    let db = app.state::<AppState>().db.clone();
    let mut waited = false;
    loop {
        let goal = get(&db, goal_id).await?;
        if goal.status == "cancelled" {
            return Ok(());
        }
        let (why, ask) = match folder_gone(&goal) {
            Some(why) => (why, PUT_BACK.to_string()),
            None => match finish_item(app, goal_id, item_id, turn_error.clone()).await {
                Err(e) if goal_wait::cannot_write(&e.to_string()) => disk_refused(&goal, &e),
                Err(e) if e.to_string().contains(CANT_CHECK) => cant_check(&e),
                other => {
                    if waited {
                        went_on(&db, goal_id).await;
                    }
                    return other;
                }
            },
        };
        if results::goal_shut(&db, &goal).await {
            return Ok(()); // not kept readable meanwhile: it is taken in once the chat is unlocked ([`wake`])
        }
        waited = true;
        wait_out(app, &goal, &why, Some(now_ts() + 60_000), Some(&ask)).await;
        tokio::time::sleep(LOOK_AGAIN).await;
    }
}

/// A worker's turn that is no verdict on its item: the provider was away, a limit was reached, the user stopped it or deleted
/// its chat. None: seen to. Else the turn's error, if it had one of its own.
async fn set_aside(app: &AppHandle, goal_id: &str, item_id: &str, turn_error: Option<String>) -> AppResult<Option<Option<String>>> {
    let db = app.state::<AppState>().db.clone();
    let lock = lock_for(goal_id);
    let _guard = lock.lock().await;
    let (goal, it) = (get(&db, goal_id).await?, item(&db, item_id).await?);
    let Some(chat) = it.chat_id.clone().filter(|_| goal.status != "cancelled" && it.status == "working") else { return Ok(Some(turn_error)) };
    let deleted = !chat_exists(&db, &chat).await;
    if deleted || crate::events::cancelled_since(&db, &chat, it.updated_at).await? {
        let why = if deleted { "You deleted its worker's chat, so it isn't finished." } else { "You stopped its worker, so it isn't finished." };
        fail_item(app, &goal, &it, why, "", "Press Try again to go on with it, or tell the lead what to do.", false).await?;
        return Ok(None);
    }
    match way_on(app, &goal, &chat, it.updated_at, turn_error.clone()).await? {
        None => {
            went_on(&db, goal_id).await;
            Ok(Some(turn_error))
        }
        Some(Way::Own(e)) => Ok(Some(Some(e))),
        Some(Way::Again) => {
            sqlx::query("UPDATE goal_items SET updated_at = ?2 WHERE id = ?1").bind(item_id).bind(now_ts() + 1).execute(&db).await?;
            spawn_worker_turn(app, &goal, item_id, &chat, None);
            Ok(None)
        }
        Some(Way::Held) => {
            back_to_wait(&db, item_id).await?;
            Ok(None)
        }
    }
}

/// An item whose turn was cut short through no fault of its own waits for a worker again: that wasn't a try.
async fn back_to_wait(db: &SqlitePool, item_id: &str) -> AppResult<()> {
    sqlx::query("UPDATE goal_items SET status = 'pending', note = NULL, attempts = MAX(attempts - 1, 0), updated_at = ?2 WHERE id = ?1").bind(item_id).bind(now_ts()).execute(db).await?;
    Ok(())
}

/// An item that isn't going to be finished by itself: failed, its work kept, with a card that asks what to do.
async fn fail_item(app: &AppHandle, goal: &Goal, it: &GoalItem, why: &str, reply: &str, question: &str, notify: bool) -> AppResult<()> {
    let db = app.state::<AppState>().db.clone();
    let mut body = why.to_string();
    if let Some(branch) = &it.branch {
        body.push_str(&format!("\n\nIts branch {branch} is kept."));
    }
    if !reply.trim().is_empty() {
        body.push_str(&format!("\n\nThe worker said:\n{}", reply.trim()));
    }
    settle(&db, it, "failed", &clip(why, 300), ("question", "Couldn't finish", &body, Some(question))).await?;
    tidy_item(&db, Path::new(&goal.folder), it).await;
    let all = items(&db, &goal.id).await?;
    let n = failed_in_a_row(&all);
    // One after another: likely the same reason for all of them, so the rest isn't paid for until the user has looked.
    if n > 0 && n % STOP_AFTER == 0 && all.iter().any(|i| i.status == "pending") {
        return stop_for(app, goal, &format!("The last {n} items couldn't be finished"), &format!("The latest: {why}"), "Look at their cards: the model, the check or the plan may be at fault. Then press Resume to go on with the rest.").await;
    }
    announce(app, &db, goal, notify.then(|| (format!("{}: an item needs you", goal.title), format!("Couldn't finish: {}", it.title)))).await;
    Ok(())
}

/// How many items failed since the last one that worked.
fn failed_in_a_row(all: &[GoalItem]) -> usize {
    let mut ended: Vec<_> = all.iter().filter(|i| matches!(i.status.as_str(), "merged" | "done" | "failed")).collect();
    ended.sort_by_key(|i| std::cmp::Reverse(i.finished_at));
    ended.iter().take_while(|i| i.status == "failed").count()
}

fn leftovers(it: &GoalItem) -> String {
    format!("goal: {} (left uncommitted by the worker)", it.title)
}

const WHAT_NOW: &str = "Press Try again, or tell the lead what to do: another way, drop it, or leave it to you.";

/// An item whose work couldn't be taken in: failed, with a card. What it made stays where it is, for Try again.
async fn give_up(db: &SqlitePool, item_id: &str, why: &str) -> AppResult<Option<(Goal, String)>> {
    let it = item(db, item_id).await?;
    let body = format!("Its work couldn't be taken in: {why}");
    if it.status != "working" || !settle(db, &it, "failed", &clip(why, 300), ("question", "Couldn't finish", &body, Some("Try again once that is put right, or tell the lead what to do."))).await? {
        return Ok(None);
    }
    Ok(Some((get(db, &it.goal_id).await?, it.title)))
}

/// Is the spending limit reached or the goal's chat locked, so that a worker isn't sent back? Its item then waits, and goes on in its chat
/// and on its branch when the goal is resumed with a higher one, or the chat is unlocked.
async fn held_at_cap(db: &SqlitePool, goal: &Goal, it: &GoalItem, why: &str) -> AppResult<bool> {
    if goal.status != "capped" && !results::goal_shut(db, goal).await && pace(spend(db, goal).await.usd(), goal.cap_usd, 0, None, 0) != Pace::Stop {
        return Ok(false);
    }
    sqlx::query("UPDATE goal_items SET status = 'pending', note = ?2, updated_at = ?3 WHERE id = ?1").bind(&it.id).bind(clip(why, 300)).bind(now_ts()).execute(db).await?;
    Ok(true)
}

/// A worker's turn ended: commit what it left, merge with the check as the gate, or send it back.
async fn finish_item(app: &AppHandle, goal_id: &str, item_id: &str, turn_error: Option<String>) -> AppResult<()> {
    let db = app.state::<AppState>().db.clone();
    let lock = lock_for(goal_id);
    let _guard = lock.lock().await;
    let goal = get(&db, goal_id).await?;
    let it = item(&db, item_id).await?;
    if goal.status == "cancelled" || it.status != "working" {
        return Ok(());
    }
    if goal.general() {
        return finish_result(app, &goal, &it, turn_error).await;
    }
    let (Some(dir), Some(branch), Some(chat)) = (it.work_dir.clone(), it.branch.clone(), it.chat_id.clone()) else {
        return Err(AppError::Other("the item has no worktree".into()));
    };
    let dir = PathBuf::from(dir);
    // Work the worker left uncommitted is still its work.
    commit_left(&dir, &branch, &leftovers(&it)).await?;
    let reply = crate::tools::subchat::last_response(&db, &chat).await.unwrap_or_default();
    let gdir = goal_dir(app, &goal).await?;
    // The tests are code the workers wrote: sandboxed as the goal's turns are.
    let ov = goal_turn(&goal);
    let run = crate::sandbox::Run { explicit: ov.sandbox, unattended: ov.unattended, ..Default::default() };
    let fence = crate::sandbox::own_run(&db, goal.lead_chat_id.as_deref().unwrap_or(""), run).await;
    // A turn that failed part-way may have committed half the item: that isn't merged as if it were done.
    let outcome = if turn_error.is_some() { Merge::NoChange } else { merge_item(&gdir, &branch, goal.test_command.as_deref(), TEST_LIMIT, &fence).await? };
    // `back` goes to the worker, `why` to the user.
    let (back, why) = match outcome {
        Merge::Merged(stat) => {
            let stat = plain_stat(&stat);
            let body = format!("{}{}\n\n{} · merged into {}", reply.trim(), files_note(&downloads(&db, &chat).await), stat, goal.goal_branch);
            settle(&db, &it, "merged", &stat, ("item", "Done", &body, None)).await?;
            tidy_item(&db, Path::new(&goal.folder), &it).await;
            changed(app, goal_id);
            return Ok(());
        }
        Merge::NoChange => match turn_error {
            Some(e) => (format!("Your turn failed ({e}). Finish the item and commit it."), failed_words("The worker", &e)),
            None => ("You made no commit on your branch. Do the item, then commit it.".to_string(), "The worker stopped without changing any files.".to_string()),
        },
        Merge::Conflict(files) => (
            format!(
                "Merging your branch into {} conflicted ({files}). Run `git merge {}` in your worktree, resolve the conflicts, and commit.",
                goal.goal_branch, goal.goal_branch
            ),
            format!("Its work clashes with what is already merged, in {files}."),
        ),
        Merge::TestsFailed(tail) => {
            let (cmd, tail) = (goal.test_command.as_deref().unwrap_or_default(), clip(&tail, 3000));
            (
                format!("The project's check `{cmd}` failed after merging your branch, so it was not merged:\n\n{tail}\n\nFix it in your worktree and commit."),
                format!("The check `{cmd}` failed with its work in, so it was not merged:\n\n{tail}"),
            )
        }
    };
    if it.attempts < MAX_ATTEMPTS && goal.status != "cancelled" {
        if held_at_cap(&db, &goal, &it, &why).await? {
            return Ok(());
        }
        sqlx::query("UPDATE goal_items SET attempts = attempts + 1, note = ?2, updated_at = ?3 WHERE id = ?1")
            .bind(&it.id)
            .bind(clip(&why, 300))
            .bind(now_ts())
            .execute(&db)
            .await?;
        changed(app, goal_id);
        spawn_worker_turn(app, &goal, &it.id, &chat, Some(back));
        return Ok(());
    }
    fail_item(app, &goal, &it, &why, &reply, WHAT_NOW, true).await
}

/// A general goal's worker finished: its reply is the item's result. It goes on the goal's board
/// with its sources, and a card. A failed turn or an empty reply goes back to the worker.
async fn finish_result(app: &AppHandle, goal: &Goal, it: &GoalItem, turn_error: Option<String>) -> AppResult<()> {
    let db = app.state::<AppState>().db.clone();
    let Some(chat) = it.chat_id.clone() else { return Err(AppError::Other("the item has no worker chat".into())) };
    let reply = crate::tools::subchat::last_response(&db, &chat).await.unwrap_or_default();
    let reply = reply.trim();
    if turn_error.is_some() || reply.is_empty() {
        let (back, why) = match &turn_error {
            Some(e) => (format!("Your turn failed ({e}). Do the item again and reply with the result and its sources."), failed_words("The worker", e)),
            None => ("You gave no result. Do the item and reply with the result and a \"Sources:\" list.".to_string(), "The worker stopped without giving a result.".to_string()),
        };
        if it.attempts < MAX_ATTEMPTS {
            if held_at_cap(&db, goal, it, &why).await? {
                return Ok(());
            }
            sqlx::query("UPDATE goal_items SET attempts = attempts + 1, note = ?2, updated_at = ?3 WHERE id = ?1").bind(&it.id).bind(clip(&why, 300)).bind(now_ts()).execute(&db).await?;
            changed(app, &goal.id);
            spawn_worker_turn(app, goal, &it.id, &chat, Some(back));
            return Ok(());
        }
        return fail_item(app, goal, it, &why, "", WHAT_NOW, true).await;
    }
    let locked = results::under_lock(&db, goal.lead_chat_id.as_deref()).await;
    let files = files_note(&downloads(&db, &chat).await);
    let links = sources(reply);
    let note = match links.len() {
        0 => "No sources given".to_string(),
        1 => "1 source".to_string(),
        n => format!("{n} sources"),
    };
    // A locked chat's words stay off the board, which anyone who opens the app sees: the card has them.
    let board = goal.board_id.as_ref().filter(|_| !locked);
    // On the board first, once: closed before the item is settled, all this is done again.
    if let Some(board) = board {
        add_to_board(app, &db, board, &it.id, &format!("{}. {}\n\n{}{}", it.position, it.title, reply, files), "#bfdbfe").await;
    }
    let body = format!("{reply}{files}\n\n{note}{}", if board.is_some() { " · on the goal's board" } else { "" });
    settle(&db, it, "done", &note, ("item", "Done", &body, None)).await?;
    changed(app, &goal.id);
    Ok(())
}

/// A note's height from its words, as the board's own notes are sized (`tools::boards`): the canvas
/// wraps at the note's width less its 8 px padding, ~9 px a letter (conservative), 20 px a line.
pub fn note_height(text: &str, w: f64) -> f64 {
    let chars = ((w - 16.0) / 9.0) as usize;
    (16.0 + crate::tools::boards::lines_for(text, chars) as f64 * 20.0).max(90.0)
}

/// What the worker's browser downloaded (kept in its chat's files, no message): `(name, path)`.
async fn downloads(db: &SqlitePool, chat: &str) -> Vec<(String, String)> {
    sqlx::query_as("SELECT file_name, storage_path FROM attachments WHERE chat_id = ?1 AND message_id IS NULL AND file_type = 'other' ORDER BY created_at")
        .bind(chat)
        .fetch_all(db)
        .await
        .unwrap_or_default()
}

/// The lines that make a worker's downloads findable from the goal: a "Files:" line per file, path last.
pub fn files_note(files: &[(String, String)]) -> String {
    if files.is_empty() {
        return String::new();
    }
    format!("\n\nFiles downloaded by the worker:\n{}", files.iter().map(|(n, p)| format!("- {n}: {p}")).collect::<Vec<_>>().join("\n"))
}

async fn add_to_board(app: &AppHandle, db: &SqlitePool, board_id: &str, id: &str, text: &str, colour: &str) {
    if put_note(db, board_id, id, text, colour).await.is_ok() {
        crate::commands::boards::announce(app, board_id, false, None);
    }
}

/// Put note `id` on the goal's board, unless it is there: three columns, each new note under the last in its column.
async fn put_note(db: &SqlitePool, board_id: &str, id: &str, text: &str, colour: &str) -> AppResult<()> {
    const W: f64 = 360.0;
    crate::commands::boards::edit(db, board_id, |_, items| {
        if items.iter().any(|i| i["id"] == id) {
            return Ok(false);
        }
        let notes = items.iter().filter(|i| i["t"] == "note").count();
        let x = 40.0 + (notes % 3) as f64 * (W + 30.0);
        let num = |i: &Value, k: &str| i[k].as_f64().unwrap_or(0.0);
        let y = items
            .iter()
            .filter(|i| i["t"] != "note" || (num(i, "x") - x).abs() < 1.0)
            .map(|i| if matches!(i["t"].as_str(), Some("note" | "goal" | "frame" | "chat")) { num(i, "y") + num(i, "h") } else { num(i, "y") + 80.0 }) // a goal frame shown here: below it, never on it
            .fold(40.0f64, f64::max)
            + 30.0;
        items.push(json!({ "t": "note", "id": id, "x": x, "y": y, "w": W, "h": note_height(text, W), "s": text, "bg": colour }));
        Ok(true)
    })
    .await?;
    Ok(())
}

/// Every item of a general goal is finished: the lead judges the results against the finish line.
/// Met ends the goal; not met with new items goes on; not met otherwise pauses it for the user.
async fn finish_check(app: &AppHandle, goal: &Goal) -> AppResult<()> {
    let Some(lead) = goal.lead_chat_id.clone() else { return Err(AppError::Invalid("the goal has no lead chat".into())) };
    let Some(busy) = Busy::take(&lead) else { return Ok(()) };
    let db = app.state::<AppState>().db.clone();
    set_note(&db, &goal.id, Some("The lead is judging the results against the finish line.")).await;
    changed(app, &goal.id);
    let all = items(&db, &goal.id).await?;
    let mut note = format!("This message was sent by the goal \"{}\", not typed by the user.\nThe finish line: {}\nThe goal, in the user's words: {}\n{}\nThe results:\n", goal.title, goal.finish_text(), clip(&goal.description, 2000), decided_note(&decided(&db, &goal.id).await?));
    for it in &all {
        let result = match (&it.chat_id, it.status.as_str()) {
            (Some(c), "done") => match crate::tools::subchat::last_response(&db, c).await.unwrap_or_default() {
                // Its chat was deleted: the result is on its card.
                r if r.trim().is_empty() => sqlx::query_scalar("SELECT body FROM goal_cards WHERE item_id = ?1 AND kind = 'item' ORDER BY created_at DESC LIMIT 1").bind(&it.id).fetch_optional(&db).await?.unwrap_or_default(),
                r => r,
            },
            _ => format!("[{}] {}", it.status, it.note.clone().unwrap_or_default()),
        };
        note.push_str(&format!("\n## {}. {}\n{}\n", it.position, it.title, clip(&result, 4000)));
    }
    let feedback = new_feedback(&db, &goal.id).await?;
    note.push_str(&feedback_note(&feedback));
    verdicts().lock().unwrap().remove(&goal.id);
    let pending_before = all.iter().filter(|i| i.status == "pending").count();
    let parts = vec![InputPart::HiddenText { text: note }, InputPart::Text { text: FINISH_PROMPT.into() }];
    let end = lead_turn(app, goal, &lead, parts).await?;
    drop(busy);
    if let Lead::None(why) = end {
        if why.is_none() {
            set_live_note(&db, &goal.id, "The lead was stopped before it had judged the results. **Check in now** to let it go on.").await;
            changed(app, &goal.id);
        }
        return Ok(());
    }
    fed_back(&db, &feedback).await?;
    sqlx::query("UPDATE goals SET finish_checks = finish_checks + 1 WHERE id = ?1").bind(&goal.id).execute(&db).await?;
    let goal = get(&db, &goal.id).await?;
    if !matches!(goal.status.as_str(), "planning" | "running") {
        return Ok(());
    }
    let verdict = verdicts().lock().unwrap().remove(&goal.id);
    let added = items(&db, &goal.id).await?.iter().filter(|i| i.status == "pending").count() > pending_before;
    match verdict {
        Some(Verdict::Met(summary)) => finish_goal(app, &goal, Some(&summary)).await,
        Some(Verdict::NotMet(_)) if added && goal.finish_checks < MAX_FINISH_CHECKS => {
            kick(app, &goal.id);
            Ok(())
        }
        Some(Verdict::NotMet(m)) => stop_for(app, &goal, "The finish line isn't met yet", &format!("The lead judged the results short of the finish line:\n\n{m}"), "Add items, or press Resume to let the lead try again.").await,
        None => {
            let why = match end {
                Lead::Failed(e) => failed_words("The lead", &e),
                _ => "The lead's answer held no verdict.".to_string(),
            };
            stop_for(app, &goal, "The lead couldn't judge the results", &format!("{why}\n\nThe results are all there, on the goal's board."), "Press Resume to let it try again, or read the results yourself and cancel the goal to keep them.").await
        }
    }
}

async fn finish_goal(app: &AppHandle, goal: &Goal, summary: Option<&str>) -> AppResult<()> {
    let db = app.state::<AppState>().db.clone();
    let all = items(&db, &goal.id).await?;
    let locked = results::under_lock(&db, goal.lead_chat_id.as_deref()).await;
    let merged = all.iter().filter(|i| matches!(i.status.as_str(), "merged" | "done")).count();
    let total = all.iter().filter(|i| i.status != "skipped").count(); // left out of the plan, so nobody waits for it
    let why = if merged == 0 {
        format!("None of its {} could be finished{}", count(total as i64, "item"), if goal.general() { "." } else { ", so there is nothing to merge." })
    } else if goal.general() {
        format!("{merged} of {} items done. The results and their sources are on {}.", total, if locked { "their cards" } else { "the goal's board" })
    } else {
        format!(
            "{merged} of {} items merged into {}. {PRESS} **Merge into {}** on the goal's page.",
            total, goal.goal_branch, goal.base_branch
        )
    };
    let why = if goal.has_copy() { format!("{why} {}", copy_summary(app, goal).await) } else { why };
    settle_own(&db, &goal.id).await;
    let ended = Goal { status: "done".into(), ..goal.clone() }; // all it cost, also what its limit didn't count
    let account = account(&all, spend(&db, &ended).await, now_ts() - goal.created_at);
    let body = summary.map_or_else(|| format!("{why}\n\n{account}"), |s| format!("{s}\n\n{why}\n\n{account}"));
    let (title, short) = match total - merged {
        0 => ("Goal finished".to_string(), "finished".to_string()),
        _ if merged == 0 => ("Goal ended, nothing finished".into(), "ended, nothing finished".into()),
        n => (format!("Goal ended, {} not done", count(n as i64, "item")), format!("ended, {} not done", count(n as i64, "item"))),
    };
    // In one write, as `settle`.
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    status_in(&mut tx, &goal.id, "done", Some(&why)).await?;
    add_card(&mut *tx, &goal.id, None, "note", &title, &body, None).await?;
    tx.commit().await?;
    goal_wait::over(&goal.id);
    forget_steps(goal, &all);
    enable_schedule(app, goal, false).await;
    // So the user can check the goal branch out in their own folder.
    if !goal.general() {
        if let Ok(root) = goal_root(app, &goal.id) {
            remove_worktree(Path::new(&goal.folder), &root.join("goal")).await;
        }
        clear_leftovers(app, goal, &all).await; // an item left out of the plan part-way
    }
    if let (Some(s), Some(board)) = (summary, goal.board_id.as_ref().filter(|_| !locked)) {
        add_to_board(app, &db, board, &new_id(), &format!("Summary\n\n{s}"), "#fde68a").await;
    }
    announce(app, &db, goal, Some((format!("{}: {short}", goal.title), account.lines().next().unwrap_or_default().to_string()))).await;
    Ok(())
}

/// "3 of 4 items done · $4.20 · 2 days 3 h from start to end", then what isn't done and why.
fn account(all: &[GoalItem], spent: Cost, ms: i64) -> String {
    let done = all.iter().filter(|i| matches!(i.status.as_str(), "merged" | "done")).count();
    let total = all.iter().filter(|i| i.status != "skipped").count();
    let mut s = format!("{done} of {} done · {} · {} from start to end", count(total as i64, "item"), spent.words(), long_time(ms));
    let left: Vec<String> = all.iter().filter(|i| matches!(i.status.as_str(), "failed" | "skipped")).map(|i| format!("- {}: {}", i.title, clip(i.note.as_deref().unwrap_or("not done").lines().next().unwrap_or_default().trim_end_matches(':'), 200))).collect();
    if !left.is_empty() {
        s.push_str(&format!("\n\nNot done:\n{}", left.join("\n")));
    }
    s
}

fn long_time(ms: i64) -> String {
    let (d, h, m) = (ms / 86_400_000, ms / 3_600_000 % 24, ms / 60_000 % 60);
    match (d, h) {
        (0, 0) => format!("{} min", m.max(1)),
        (0, h) => format!("{h} h {m} min"),
        (d, 0) => count(d, "day"),
        (d, h) => format!("{} {h} h", count(d, "day")),
    }
}

// ── Folder copies (a general goal given a folder) ────────────────────────────

async fn load_copy(app: &AppHandle, goal: &Goal) -> AppResult<crate::compete::Copy> {
    if !goal.has_copy() {
        return Err(AppError::Invalid("this goal has no folder copy (it was started without a folder)".into()));
    }
    let raw = std::fs::read_to_string(goal_root(app, &goal.id)?.join("copy.json")).map_err(|_| AppError::Invalid("the goal's copy of the folder is gone".into()))?;
    Ok(serde_json::from_str(&raw)?)
}

/// What the workers changed in the copy, against the folder as it was copied: files, lines and the patch. A general goal
/// without a folder: the files in its scratch folders.
pub async fn changes(app: &AppHandle, id: &str) -> AppResult<Value> {
    let goal = get(&app.state::<AppState>().db, id).await?;
    if goal.general() && !goal.has_copy() {
        // Scratch folders: what deleting the goal would take.
        let root = goal_root(app, id)?;
        return Ok(json!({ "folder": root, "files": files_in(&root), "added": 0, "removed": 0, "patch": "", "scratch": true }));
    }
    let (patch, tree) = crate::compete::diff_now(&load_copy(app, &goal).await?).await?;
    let stat = crate::compete::diff_stat(&patch);
    Ok(json!({ "folder": goal.folder, "files": stat.files, "added": stat.added, "removed": stat.removed, "patch": clip(&patch, 200_000), "tree": tree }))
}

async fn copy_summary(app: &AppHandle, goal: &Goal) -> String {
    match changes(app, &goal.id).await {
        Ok(c) if c["files"].as_array().is_some_and(|f| !f.is_empty()) => format!(
            "{} changed in the copy (+{} −{}). Your folder {} is untouched: review the changes on this page, then Apply.",
            count(c["files"].as_array().map_or(0, Vec::len) as i64, "file"),
            c["added"],
            c["removed"],
            goal.folder
        ),
        Ok(_) => "The workers changed no files in the copy.".into(),
        Err(e) => format!("The copy's changes couldn't be read: {e}"),
    }
}

/// The user's yes: put the copy's changes into their folder, all or none (`git apply` checks every hunk first),
/// as checkpointed changes of the lead's chat. What was applied is then the new starting point. `seen`: the `tree` of the
/// [`changes`] they read; nothing is applied when the workers changed the copy since.
pub async fn apply_changes(app: &AppHandle, id: &str, seen: Option<&str>) -> AppResult<Value> {
    let db = app.state::<AppState>().db.clone();
    let lock = lock_for(id);
    let _guard = lock.lock().await;
    let goal = get(&db, id).await?;
    let mut copy = load_copy(app, &goal).await?;
    if !Path::new(&goal.folder).is_dir() {
        return Err(AppError::Invalid(format!("{} isn't a folder any more", goal.folder)));
    }
    let files = apply_copy(&db, &goal, &mut copy, seen).await?;
    if !files.is_empty() {
        crate::util::atomic::write(&goal_root(app, id)?.join("copy.json"), &serde_json::to_vec(&copy)?)?;
        add_card(&db, id, None, "note", "Changes applied", &format!("{} written to {}: {}", count(files.len() as i64, "file"), goal.folder, files.join(", ")), None).await?;
        changed(app, id);
    }
    Ok(json!({ "applied": files }))
}

/// The copy is looked at once, for the patch and for its new starting point: what is written meanwhile stays a change.
async fn apply_copy(db: &SqlitePool, goal: &Goal, copy: &mut crate::compete::Copy, seen: Option<&str>) -> AppResult<Vec<String>> {
    let (patch, tree) = crate::compete::diff_now(copy).await?;
    if seen.is_some_and(|s| s != tree) {
        return Err(AppError::Conflict("stale: the workers changed the copy since you read its changes, so nothing was applied. Read them again, then apply.".into()));
    }
    let lead = goal.lead_chat_id.as_deref().unwrap_or_default();
    let files = crate::compete::run::apply_diff(db, lead, &new_id(), goal.lead_zone_id.as_deref(), &goal.folder, &patch, false)
        .await
        .map_err(|e| AppError::Invalid(format!("nothing was applied: {e} (your folder changed since it was copied, in a file the workers also changed)")))?;
    copy.base = tree;
    Ok(files)
}

/// The user's own git, for the two calls below: what a merge of the goal's branch into the base would bring.
async fn merge_files(folder: &Path, base: &str, branch: &str) -> AppResult<(bool, Vec<String>)> {
    let ahead = git(folder, &["rev-list", "--count", &format!("{base}..{branch}")]).await?;
    let files = git(folder, &["diff", "--name-only", "--no-renames", "-z", &format!("{base}...{branch}")]).await?;
    Ok((ahead.trim() == "0", files.split('\0').filter(|f| !f.is_empty()).map(str::to_string).collect()))
}

/// Merge `branch` into `base` in the user's own folder; the number of files it changed. Refuses, leaving the folder
/// as it was, when `base` isn't checked out, a merge is under way, uncommitted work is in the way, or it conflicts.
/// Never pushes.
pub async fn merge_into(folder: &Path, base: &str, branch: &str) -> AppResult<usize> {
    let no = |m: String| Err(AppError::Invalid(m));
    if git(folder, &["rev-parse", "--verify", "-q", "MERGE_HEAD"]).await.is_ok() {
        return no("Your folder is in the middle of a merge. Finish or abort that one first. Nothing changed.".into());
    }
    let on = git(folder, &["symbolic-ref", "-q", "--short", "HEAD"]).await.unwrap_or_default();
    let on = on.trim();
    if on != base {
        let on = if on.is_empty() { "no branch" } else { on };
        return no(format!("Your folder is on {on}, not {base}. Switch it to {base}, then merge. Nothing changed."));
    }
    let (merged, files) = merge_files(folder, base, branch).await?;
    if merged {
        return no(format!("{branch} is already in {base}. Nothing to merge."));
    }
    let status = git(folder, &["status", "--porcelain", "-z", "--no-renames", "--untracked-files=all"]).await?;
    // A staged change anywhere stops git's merge; an unstaged or new file only where the merge writes.
    let mine: Vec<&str> = status
        .split('\0')
        .filter(|e| e.len() > 3)
        .filter(|e| !matches!(e.as_bytes()[0], b' ' | b'?') || files.iter().any(|f| f == &e[3..]))
        .map(|e| &e[3..])
        .collect();
    if !mine.is_empty() {
        let more = if mine.len() > 5 { format!(" and {} more", mine.len() - 5) } else { String::new() };
        return no(format!("You have uncommitted changes the merge would touch: {}{more}. Commit or set them aside, then merge. Nothing changed.", mine[..mine.len().min(5)].join(", ")));
    }
    if let Err(e) = git_id(folder, &["merge", "--no-ff", "-q", "-m", &format!("Merge {branch}"), branch]).await {
        let clash = clashing(folder).await;
        if git(folder, &["rev-parse", "--verify", "-q", "MERGE_HEAD"]).await.is_ok() {
            git(folder, &["merge", "--abort"]).await?;
        }
        return no(if clash.is_empty() {
            format!("git couldn't merge, and nothing changed: {e}")
        } else {
            format!("The merge conflicts in {clash}, so it was undone: your folder is as it was. Merge it by hand with `git merge {branch}`.")
        });
    }
    Ok(files.len())
}

async fn mergeable(db: &SqlitePool, id: &str) -> AppResult<Goal> {
    let goal = get(db, id).await?;
    if goal.general() || goal.status != "done" {
        return Err(AppError::Invalid("only a finished code goal has a branch to merge".into()));
    }
    Ok(goal)
}

/// What Merge would do: `{into, from, files, merged}`.
pub async fn merge_preview(app: &AppHandle, id: &str) -> AppResult<Value> {
    let goal = mergeable(&app.state::<AppState>().db, id).await?;
    let (merged, files) = merge_files(Path::new(&goal.folder), &goal.base_branch, &goal.goal_branch).await?;
    Ok(json!({ "into": goal.base_branch, "from": goal.goal_branch, "files": files.len(), "merged": merged }))
}

/// The user's yes: the finished goal's branch into the branch it started from.
pub async fn merge_goal(app: &AppHandle, id: &str) -> AppResult<Value> {
    let db = app.state::<AppState>().db.clone();
    let lock = lock_for(id);
    let _guard = lock.lock().await;
    let goal = mergeable(&db, id).await?;
    let files = merge_into(Path::new(&goal.folder), &goal.base_branch, &goal.goal_branch).await?;
    set_note(&db, id, Some(&format!("Merged into {} ({}). Nothing was pushed.", goal.base_branch, count(files as i64, "file")))).await;
    changed(app, id);
    Ok(json!({ "into": goal.base_branch, "from": goal.goal_branch, "files": files }))
}

/// When a goal that goes on checks in next: as its schedule was set, "every day at 9" included.
async fn next_checkin(db: &SqlitePool, goal: &Goal) -> i64 {
    let run = match &goal.schedule_id {
        Some(sid) => crate::schedule::get(db, sid).await.ok().flatten(),
        None => None,
    };
    run.and_then(|r| {
        let days: Vec<u32> = r.weekdays.and_then(|d| serde_json::from_str(&d).ok()).unwrap_or_default();
        crate::schedule::next_after(&r.repeat, r.interval_minutes, r.time_of_day.as_deref(), &days, chrono::Local::now())
    })
    .unwrap_or_else(|| now_ts() + goal.checkin_minutes * 60_000)
}

async fn enable_schedule(app: &AppHandle, goal: &Goal, on: bool) {
    let Some(sid) = &goal.schedule_id else { return };
    let db = app.state::<AppState>().db.clone();
    let next = if on { Some(next_checkin(&db, goal).await) } else { None };
    let _ = crate::schedule::set_clock(&db, sid, next).await;
    let _ = app.emit("schedules-changed", json!({ "id": sid }));
}

/// The user's answers the lead hasn't read, and failed items' cards it hasn't seen.
async fn new_feedback(db: &SqlitePool, id: &str) -> AppResult<Vec<GoalCard>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {CARD_COLS} FROM goal_cards WHERE goal_id = ?1 AND fed_back_at IS NULL
          AND (answered_at IS NOT NULL OR (kind = 'question' AND item_id IN (SELECT id FROM goal_items WHERE status = 'failed')))
          ORDER BY created_at"
    ))
    .bind(id)
    .fetch_all(db)
    .await?)
}

/// The lead has read these answers. One given again during its turn is not among them, and waits for the next.
async fn fed_back(db: &SqlitePool, cards: &[GoalCard]) -> AppResult<()> {
    let now = now_ts();
    for c in cards {
        sqlx::query("UPDATE goal_cards SET fed_back_at = ?2 WHERE id = ?1 AND answered_at IS ?3").bind(&c.id).bind(now).bind(c.answered_at).execute(db).await?;
    }
    Ok(())
}

/// A check-in: the lead reads the board and the user's new answers, may change the plan or ask,
/// and writes a short update that becomes a card (and a phone notice). Then the goal advances.
/// → the lead chat, and the turn's error if it failed (what `triggers::one_step` records).
/// `asked`: the user pressed Check in now, so it runs even when nothing happened, and a wait is cut short.
pub async fn check_in(app: &AppHandle, id: &str, asked: bool) -> AppResult<(String, Option<String>)> {
    let db = app.state::<AppState>().db.clone();
    results::as_goal_holder(&db, id, checked_in(app, id, asked)).await
}

async fn checked_in(app: &AppHandle, id: &str, asked: bool) -> AppResult<(String, Option<String>)> {
    let db = app.state::<AppState>().db.clone();
    let _held = results::hold_goal(&db, id).await?;
    let goal = get(&db, id).await?;
    let lead = goal.lead_chat_id.clone().ok_or_else(|| AppError::Invalid("the goal has no lead chat".into()))?;
    if !matches!(goal.status.as_str(), "planning" | "running") || results::goal_shut(&db, &goal).await {
        return Ok((lead, None));
    }
    if asked {
        goal_wait::try_now(id);
    } else if goal_wait::holding(id) {
        return Ok((lead, None));
    }
    let all = items(&db, id).await?;
    let feedback = new_feedback(&db, id).await?;
    // Nothing to tell the lead, or the user: no turn is paid for, and no notice sent.
    if all.is_empty() || folder_gone(&goal).is_some() || (!asked && nothing_new(&goal, &all, &feedback)) {
        kick(app, id);
        return Ok((lead, None));
    }
    let pressed = now_ts();
    let _busy = loop {
        if let Some(b) = Busy::take(&lead) {
            break b;
        }
        // The lead is planning or judging: the clock comes again, but what the user pressed isn't dropped.
        if !asked {
            return Ok((lead, None));
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    // Pressed twice: the first has read it all. Or the goal ended meanwhile.
    let goal = get(&db, id).await?;
    if goal.last_checkin_at.is_some_and(|at| at >= pressed) || !matches!(goal.status.as_str(), "planning" | "running") {
        return Ok((lead, None));
    }
    let (all, feedback) = (items(&db, id).await?, new_feedback(&db, id).await?);
    let start = now_ts();
    let spent = spend(&db, &goal).await;
    let mut note = board_note(&goal, &all, &feedback, &decided(&db, id).await?, spent);
    note.push_str(&crate::goal_estimate::lead_lines(&all, &crate::goal_estimate::for_goal(&db, &goal, &all, spent.usd()).await.0));
    let parts = vec![InputPart::HiddenText { text: note }, InputPart::Text { text: CHECKIN_PROMPT.into() }];
    let reply = match lead_turn(app, &goal, &lead, parts).await? {
        Lead::None(why) => {
            drop(_busy);
            if why.is_none() {
                kick(app, id);
            }
            return Ok((lead, why));
        }
        Lead::Failed(e) => {
            // The answers it was to read wait for a turn that works.
            let n = lead_missed(id);
            if n >= MAX_LEAD_MISSES {
                lead_misses().lock().unwrap().remove(id);
                stop_for(app, &goal, "The lead can't go on", &format!("Its last {n} check-ins failed. {}", failed_words("The lead", &e)), "Look at the lead's chat or its zone's model, then press Resume.").await?;
            } else if n == 1 {
                add_card(&db, id, None, "checkin", &check_in_title(), &failed_words("The lead", &e), None).await?;
            }
            drop(_busy);
            kick(app, id);
            return Ok((lead, Some(e)));
        }
        Lead::Said(reply) => reply,
    };
    fed_back(&db, &feedback).await?;
    sqlx::query("UPDATE goals SET last_checkin_at = ?2, updated_at = ?3 WHERE id = ?1").bind(id).bind(start).bind(now_ts()).execute(&db).await?;
    let all = items(&db, id).await?;
    let done = all.iter().filter(|i| matches!(i.status.as_str(), "merged" | "done")).count();
    let body = if reply.is_empty() { "The lead said nothing this time.".to_string() } else { reply };
    add_card(&db, id, None, "checkin", &check_in_title(), &body, None).await?;
    let first = body.lines().find(|l| !l.trim().is_empty()).unwrap_or("").to_string();
    let spent = spend(&db, &goal).await.words();
    announce(app, &db, &goal, Some((format!("{}: {done} of {} done", goal.title, all.len()), format!("{} ({spent} so far)", clip(&first, 160))))).await;
    drop(_busy);
    kick(app, id);
    Ok((lead, None))
}

fn check_in_title() -> String {
    format!("Check-in {}", chrono::Local::now().format("%b %-d %H:%M"))
}

/// Has nothing happened since the lead last looked: no item moved, nothing for it to read?
fn nothing_new(goal: &Goal, all: &[GoalItem], feedback: &[GoalCard]) -> bool {
    feedback.is_empty() && goal.last_checkin_at.is_some_and(|at| all.iter().all(|i| i.updated_at <= at && i.created_at <= at))
}

/// What the user said on cards at earlier check-ins, the latest 20, oldest first.
async fn decided(db: &SqlitePool, id: &str) -> AppResult<Vec<GoalCard>> {
    let mut l: Vec<GoalCard> = sqlx::query_as(&format!("SELECT {CARD_COLS} FROM goal_cards WHERE goal_id = ?1 AND fed_back_at IS NOT NULL AND TRIM(COALESCE(comment, '')) <> '' ORDER BY answered_at DESC LIMIT 20")).bind(id).fetch_all(db).await?;
    l.reverse();
    Ok(l)
}

pub async fn pause(app: &AppHandle, id: &str) -> AppResult<Goal> {
    let db = app.state::<AppState>().db.clone();
    let goal = get(&db, id).await?;
    if !matches!(goal.status.as_str(), "planning" | "running") {
        return Err(AppError::Invalid(format!("the goal is {}, so there is nothing to pause", goal.status)));
    }
    set_status(&db, id, "paused", Some(PAUSED_BY_USER)).await?;
    enable_schedule(app, &goal, false).await;
    changed(app, id);
    let mut goal = get(&db, id).await?;
    if results::goal_shut(&db, &goal).await {
        results::blank(&mut goal); // stopping what spends needs no password
    }
    Ok(goal)
}

/// Resume a paused goal, or one stopped at its cap (optionally with a new cap).
pub async fn resume(app: &AppHandle, id: &str, cap_usd: Option<f64>) -> AppResult<Goal> {
    let db = app.state::<AppState>().db.clone();
    let goal = get(&db, id).await?;
    if !matches!(goal.status.as_str(), "paused" | "capped") {
        return Err(AppError::Invalid(format!("the goal is {}, so there is nothing to resume", goal.status)));
    }
    if let Some(c) = cap_usd {
        if !(c.is_finite() && c > 0.0) {
            return Err(AppError::Invalid("`capUsd` must be more than 0".into()));
        }
        sqlx::query("UPDATE goals SET cap_usd = ?2 WHERE id = ?1").bind(id).bind(c).execute(&db).await?;
    }
    let status = if items(&db, id).await?.is_empty() { "planning" } else { "running" };
    settle_own(&db, id).await; // pressing Resume is the answer
    goal_wait::try_now(id);
    set_status(&db, id, status, None).await?;
    enable_schedule(app, &goal, true).await;
    changed(app, id);
    kick(app, id);
    get(&db, id).await
}

/// What a cancel does to the goal's files. A general goal keeps them all (its copy and scratch folders are the only place
/// the work is). A code goal's `items` (work folder, branch) are committed and removed. Gives the folders left because their
/// work couldn't be saved.
async fn cancel_files(general: bool, folder: &Path, root: &Path, items: &[(PathBuf, String)]) -> Vec<PathBuf> {
    let mut left = vec![];
    if general {
        return left;
    }
    for (d, branch) in items {
        if !retire_worktree(folder, d, branch, "goal: work cut off when the goal was cancelled").await {
            left.push(d.clone());
        }
    }
    // The goal worktree is the engine's, as `merge_item` has it.
    remove_worktree(folder, &root.join("goal")).await;
    drop_if_empty(root);
    left
}

/// What deleting a cancelled or finished goal does to its files: a general goal's copy or scratch folders go.
async fn delete_files(general: bool, has_copy: bool, folder: &Path, root: &Path) {
    if has_copy {
        remove_worktree(folder, &root.join("goal")).await;
    }
    if general {
        let _ = std::fs::remove_dir_all(root);
    }
    drop_if_empty(root);
}

/// Stop these chats' turns and wait for them to end. The ones still running after the limit are given back: their files
/// are not to be touched.
async fn stop_turns(app: &AppHandle, chats: &[String]) -> HashSet<String> {
    let state = app.state::<AppState>();
    for c in chats {
        crate::commands::messages::cancel_chat(app, &state.active_streams, &state.tool_approvals, c).await;
    }
    for _ in 0..150 {
        let map = state.active_streams.read().await;
        if !chats.iter().any(|c| map.contains_key(c)) {
            return HashSet::new();
        }
        drop(map);
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let map = state.active_streams.read().await;
    chats.iter().filter(|c| map.contains_key(*c)).cloned().collect()
}

/// The goal, for the one that ends it: waits for a cancel still saving its work. No guard: it has ended, and nothing is left
/// to save. An item still "working" in a cancelled goal is one that a cancel cut short (the app closed) never got to.
async fn to_end(db: &SqlitePool, id: &str) -> AppResult<(Goal, Option<tokio::sync::OwnedMutexGuard<()>>)> {
    let guard = lock_for(&format!("end {id}")).lock_owned().await;
    let goal = get(db, id).await?;
    let ended = goal.status == "done" || (goal.status == "cancelled" && !items(db, id).await?.iter().any(|i| i.status == "working"));
    Ok((goal, (!ended).then_some(guard)))
}

/// Cancel a goal, or wait for the cancel under way. In a task of its own: whoever asked may go before the work is saved (the
/// lead's own turn, which this stops, or a phone that loses its connection).
pub async fn cancel(app: &AppHandle, id: &str) -> AppResult<Goal> {
    let (app, id) = (app.clone(), id.to_string());
    tauri::async_runtime::spawn(async move { cancel_now(&app, &id).await }).await.map_err(|e| AppError::Other(e.to_string()))?
}

async fn cancel_now(app: &AppHandle, id: &str) -> AppResult<Goal> {
    let state = app.state::<AppState>();
    let db = state.db.clone();
    let _held = results::hold_goal(&db, id).await?;
    let (goal, Some(_ending)) = to_end(&db, id).await? else { return get(&db, id).await };
    let kept = if goal.has_copy() { "its copy is" } else if goal.general() { "its files are" } else { "its branches are" };
    set_status(&db, id, "cancelled", Some(&format!("Cancelled: {kept} kept."))).await?;
    if let Some(sid) = &goal.schedule_id {
        let _ = crate::schedule::delete(&db, sid).await;
        let _ = app.emit("schedules-changed", json!({ "id": sid }));
    }
    changed(app, id);
    // Stopped first, then waited for: nothing may still be writing when the files are touched. A merge under way ends first.
    let working = |all: &[GoalItem]| all.iter().filter(|i| i.status == "working").filter_map(|i| i.chat_id.clone()).collect::<Vec<_>>();
    let mut chats: Vec<String> = goal.lead_chat_id.iter().cloned().collect();
    chats.extend(working(&items(&db, id).await?));
    stop_turns(app, &chats).await;
    let lock = lock_for(id);
    let _guard = lock.lock().await;
    let all = items(&db, id).await?;
    chats.extend(working(&all)); // one that started while the lock was waited for
    chats.sort();
    chats.dedup();
    let running = stop_turns(app, &chats).await;
    let mut trees = vec![];
    let mut left = vec![];
    for it in &all {
        if let (Some(d), Some(b)) = (&it.work_dir, &it.branch) {
            if it.chat_id.as_ref().is_some_and(|c| running.contains(c)) {
                left.push(PathBuf::from(d));
            } else {
                trees.push((PathBuf::from(d), b.clone()));
            }
        }
    }
    forget_steps(&goal, &all);
    let root = goal_root(app, id)?;
    left.extend(cancel_files(goal.general(), Path::new(&goal.folder), &root, &trees).await);
    // Last: until then `to_end` knows that this isn't finished.
    for it in all.iter().filter(|i| i.status == "working") {
        // It spent money before the cancel; the status goes back to pending, so no estimate learns from it.
        snapshot(&db, &it.id, chat_spend(&db, it.chat_id.as_deref().unwrap_or("")).await).await;
        sqlx::query("UPDATE goal_items SET status = 'pending', updated_at = ?2 WHERE id = ?1").bind(&it.id).bind(now_ts()).execute(&db).await?;
    }
    let mut body = if goal.has_copy() {
        format!("Nothing more runs. The copy is kept until you delete the goal. {}", copy_summary(app, &goal).await)
    } else if goal.general() {
        format!("Nothing more runs. The files the workers made are kept in {} until you delete the goal.", root.display())
    } else {
        format!("Nothing more runs. The goal branch {} and the items' branches are kept, with work that wasn't committed yet committed on them.", goal.goal_branch)
    };
    if !left.is_empty() {
        let list = left.iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join("\n");
        body.push_str(&format!("\n\nThe work in these folders couldn't be committed, so they are left as they are:\n{list}"));
    }
    add_card(&db, id, None, "note", "Goal cancelled", &body, None).await?;
    changed(app, id);
    get(&db, id).await
}

/// The goal's row, and its check-ins: a goal that is done keeps those, switched off, and one that is gone leaves none to
/// switch on. Answers the schedule that went.
async fn forget(db: &SqlitePool, goal: &Goal) -> AppResult<Option<String>> {
    goal_wait::over(&goal.id);
    let checks = match &goal.schedule_id {
        Some(sid) if crate::schedule::delete(db, sid).await? => Some(sid.clone()),
        _ => None,
    };
    sqlx::query("DELETE FROM goals WHERE id = ?1").bind(&goal.id).execute(db).await?;
    Ok(checks)
}

/// Delete a goal's record (cancelling it first if it is live, or waiting for the cancel under way). Branches and chats are kept; the results board too unless
/// `with_board`. A general goal's copy or scratch folders are deleted, with anything not applied.
pub async fn delete(app: &AppHandle, id: &str, with_board: bool) -> AppResult<()> {
    let db = app.state::<AppState>().db.clone();
    let goal = get(&db, id).await?;
    let board = goal.board_id.clone();
    cancel(app, id).await?;
    if let Some(sid) = forget(&db, &goal).await? {
        let _ = app.emit("schedules-changed", json!({ "id": sid }));
    }
    if let Ok(root) = goal_root(app, id) {
        delete_files(goal.general(), goal.has_copy(), Path::new(&goal.folder), &root).await;
    }
    // The results board only on request: it holds the user's work, and they may have drawn on it.
    if let Some(b) = board.filter(|_| with_board) {
        if crate::commands::boards::delete(&db, &b).await.is_ok() {
            crate::commands::boards::announce(app, &b, true, None);
        }
    }
    changed(app, id);
    Ok(())
}

/// The user's answer on a card: a 1-10 rating, the "looks good" tick, a comment. It reaches the lead
/// at the next check-in (another answer is sent again).
pub async fn answer_card(app: &AppHandle, card_id: &str, rating: Option<i64>, ticked: Option<bool>, comment: Option<String>, waiting: bool) -> AppResult<GoalCard> {
    let db = app.state::<AppState>().db.clone();
    if rating.is_some_and(|r| !(1..=10).contains(&r)) {
        return Err(AppError::Invalid("`rating` is 1 to 10".into()));
    }
    let card: GoalCard = sqlx::query_as(&format!("SELECT {CARD_COLS} FROM goal_cards WHERE id = ?1"))
        .bind(card_id)
        .fetch_optional(&db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("goal card {card_id}")))?;
    if waiting {
        unanswer(&db, card_id).await?;
        changed(app, &card.goal_id);
        return Ok(sqlx::query_as(&format!("SELECT {CARD_COLS} FROM goal_cards WHERE id = ?1")).bind(card_id).fetch_one(&db).await?);
    }
    save_answer(&db, card_id, rating, ticked, comment).await?;
    // The goal has nothing left to do but read this: it doesn't sit until the next check-in. A minute, for the other cards.
    let goal = get(&db, &card.goal_id).await?;
    if let Some(sid) = goal.schedule_id.as_ref().filter(|_| goal.status == "running" && goal.note.as_deref().is_some_and(|n| n.starts_with("Waiting for you"))) {
        crate::schedule::set_clock(&db, sid, Some(now_ts() + 60_000)).await?;
        let _ = app.emit("schedules-changed", json!({ "id": sid }));
    }
    changed(app, &card.goal_id);
    Ok(sqlx::query_as(&format!("SELECT {CARD_COLS} FROM goal_cards WHERE id = ?1")).bind(card_id).fetch_one(&db).await?)
}

/// The same answer again (Send pressed twice) is no new one: the lead isn't told what it has read.
async fn save_answer(db: &SqlitePool, card_id: &str, rating: Option<i64>, ticked: Option<bool>, comment: Option<String>) -> AppResult<()> {
    sqlx::query(
        "UPDATE goal_cards SET rating = COALESCE(?2, rating), ticked = COALESCE(?3, ticked),
                comment = CASE WHEN ?4 IS NULL THEN comment ELSE NULLIF(?4, '') END,
                answered_at = ?5, fed_back_at = NULL
          WHERE id = ?1 AND (answered_at IS NULL OR rating IS NOT COALESCE(?2, rating) OR ticked IS NOT COALESCE(?3, ticked)
                OR (?4 IS NOT NULL AND comment IS NOT NULLIF(?4, '')))",
    )
    .bind(card_id)
    .bind(rating)
    .bind(ticked)
    .bind(comment.map(|c| c.trim().to_string()))
    .bind(now_ts())
    .execute(db)
    .await?;
    Ok(())
}

/// The user's edit of the plan: the same rules as the lead's `goal_plan`.
pub async fn set_items(app: &AppHandle, id: &str, raw: &[Value]) -> AppResult<Vec<GoalItem>> {
    let db = app.state::<AppState>().db.clone();
    let goal = get(&db, id).await?;
    if matches!(goal.status.as_str(), "done" | "cancelled") {
        return Err(AppError::Invalid(format!("the goal is {}, so its plan can't change", goal.status)));
    }
    let out = apply_plan(&db, id, raw).await?;
    changed(app, id);
    kick(app, id);
    Ok(out)
}

/// Undo of "Looks good": the card waits for a look again. A card rated or commented since keeps its answer.
async fn unanswer(db: &SqlitePool, card_id: &str) -> AppResult<()> {
    sqlx::query("UPDATE goal_cards SET ticked = 0, answered_at = NULL, fed_back_at = NULL WHERE id = ?1 AND rating IS NULL AND comment IS NULL")
        .bind(card_id)
        .execute(db)
        .await?;
    Ok(())
}

/// At start: workers that were mid-item when the app closed carry on from where they were (their turn,
/// or the merge after it), and live goals advance.
pub fn start(app: AppHandle) {
    let waits = app.clone();
    tauri::async_runtime::spawn(async move {
        // Waits end by the wall clock, which goes on while the computer sleeps.
        loop {
            tokio::time::sleep(LOOK_AGAIN).await;
            for id in goal_wait::due_now() {
                kick(&waits, &id);
            }
        }
    });
    tauri::async_runtime::spawn(async move {
        let db = app.state::<AppState>().db.clone();
        crate::goal_week::ensure_schedule(&db).await;
        let mut left: HashSet<String> = list(&db).await.unwrap_or_default().into_iter().map(|g| g.id).collect();
        loop {
            let freed = std::mem::take(&mut *results::freed());
            for g in list(&db).await.unwrap_or_default() {
                let id = g.id.clone();
                if left.contains(&id) || freed.contains(&id) || results::under_lock(&db, g.lead_chat_id.as_deref()).await {
                    if results::as_goal_holder(&db, &id, wake(&app, &db, g)).await { left.remove(&id); } else { left.insert(id); }
                }
            }
            results::OPENED.notified().await; // a chat was unlocked
        }
    });
}

/// One goal goes on from where it was left. Not (false) while its chat is locked.
async fn wake(app: &AppHandle, db: &SqlitePool, g: Goal) -> bool {
    if results::goal_shut(db, &g).await {
        return false;
    }
    let Ok(Some(held)) = results::hold_goal(db, &g.id).await else { return false };
    if let Err(e) = count_from_here(db, &g).await {
        tracing::warn!("goal {}: {e}", g.id);
    }
    let Ok(g) = get(db, &g.id).await else { return true };
    // Not one at work: its workers were not left.
    if held.alone() {
        let all = items(db, &g.id).await.unwrap_or_default();
        clear_leftovers(app, &g, &all).await;
        if g.status == "cancelled" && all.iter().any(|i| i.status == "working") {
            // The app closed before its cancel had saved the work.
            if let Err(e) = cancel(app, &g.id).await {
                tracing::warn!("goal {}: {e}", g.id);
            }
        }
        for (it, left) in take_up(db, &g, &all).await {
            match left {
                // Its turn was cut off: carry it on, rather than doing the item from the top again.
                LeftAt::MidTurn(chat) => {
                    add_active(db, &it.id, lost_ms(db, &chat).await).await;
                    spawn_worker_turn(app, &g, &it.id, &chat, None)
                }
                // Its turn had ended: only the merge (or the result) was left.
                LeftAt::TurnOver(error) => {
                    let (app, goal, item) = (app.clone(), g.id.clone(), it.id.clone());
                    let held = results::Held::new(g.lead_chat_id.as_deref().unwrap_or(&g.id));
                    tauri::async_runtime::spawn(async move {
                        let db = app.state::<AppState>().db.clone();
                        results::as_goal_holder(&db, &goal, settle_item(&app, &goal, &item, error)).await;
                        drop(held);
                    });
                }
            }
        }
    }
    if matches!(g.status.as_str(), "planning" | "running") {
        kick(app, &g.id);
    }
    true
}

/// The items a closed app left at work in a goal that hasn't ended, to go on with now. The others wait for a worker again: one that
/// never got going, and, in a goal stopped at its spending limit, one with a turn still to pay for.
async fn take_up(db: &SqlitePool, g: &Goal, all: &[GoalItem]) -> Vec<(GoalItem, LeftAt)> {
    let mut out = vec![];
    if matches!(g.status.as_str(), "done" | "cancelled") {
        return out;
    }
    for it in all.iter().filter(|i| i.status == "working") {
        match left_at(db, it).await.filter(|l| g.status != "capped" || !matches!(l, LeftAt::MidTurn(_))) {
            Some(left) => out.push((it.clone(), left)),
            // This start wasn't an attempt, and what it was waiting for then ("Waiting for …") is no reason to tell it.
            None => {
                let _ = sqlx::query("UPDATE goal_items SET status = 'pending', note = NULL, attempts = MAX(attempts - 1, 0) WHERE id = ?1").bind(&it.id).execute(db).await;
            }
        }
    }
    out
}

/// Where a closed app left a working item.
#[derive(Debug, PartialEq)]
enum LeftAt {
    MidTurn(String),
    TurnOver(Option<String>),
}

/// The running time a restart cut off: from the last turn's start to the last thing the chat logged.
/// shortcut: the last event stands in for the moment of the crash; fine to a few seconds, upgrade if a turn can sit silent for minutes.
async fn lost_ms(db: &SqlitePool, chat: &str) -> i64 {
    sqlx::query_scalar::<_, Option<i64>>(
        "SELECT MAX(created_at) - (SELECT MAX(created_at) FROM session_events WHERE chat_id = ?1 AND kind = 'turn_start' AND zone_id IS NULL)
           FROM session_events WHERE chat_id = ?1",
    )
    .bind(chat)
    .fetch_one(db)
    .await
    .ok()
    .flatten()
    .unwrap_or(0)
    .max(0)
}

async fn left_at(db: &SqlitePool, it: &GoalItem) -> Option<LeftAt> {
    let chat = it.chat_id.clone()?;
    let started: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM session_events WHERE chat_id = ?1 AND kind = 'turn_start' AND zone_id IS NULL AND created_at >= ?2")
        .bind(&chat)
        .bind(it.updated_at)
        .fetch_one(db)
        .await
        .ok()?;
    if started == 0 {
        return None;
    }
    Some(match crate::commands::messages::resume::interrupted_turn(db, &chat).await {
        Some(i) if matches!(i.reason, "crash" | "outage") => LeftAt::MidTurn(chat),
        _ => LeftAt::TurnOver(crate::events::turn_error_since(db, &chat, it.updated_at).await.ok().flatten()),
    })
}

/// Worktrees a close came between: a settled item's, and an ended goal's own.
async fn clear_leftovers(app: &AppHandle, g: &Goal, all: &[GoalItem]) {
    if g.general() {
        return;
    }
    for i in all.iter().filter(|i| matches!(i.status.as_str(), "merged" | "failed" | "skipped")) {
        if let Some(d) = i.work_dir.as_ref().map(Path::new).filter(|d| d.exists()) {
            unlock(d).await;
            tidy_item(&app.state::<AppState>().db, Path::new(&g.folder), i).await;
        }
    }
    if matches!(g.status.as_str(), "done" | "cancelled") {
        if let Ok(r) = goal_root(app, &g.id).map(|r| r.join("goal")) {
            if r.exists() {
                remove_worktree(Path::new(&g.folder), &r).await;
            }
        }
    }
    let own = all.iter().filter_map(|i| i.work_dir.clone().map(PathBuf::from)).chain(goal_root(app, &g.id).map(|r| r.join("goal")));
    for d in own.filter(|d| d.join(".git").exists()) {
        unlock(&d).await;
    }
}

/// A git command that died with the app leaves its lock behind, and every later commit there fails on it. These
/// worktrees are the goal's own, and nothing the last run started is still going (`util::children`).
async fn unlock(dir: &Path) {
    if let Ok(p) = git(dir, &["rev-parse", "--git-path", "index.lock"]).await {
        let _ = std::fs::remove_file(dir.join(p.trim()));
    }
}

#[cfg(test)]
mod tests {
    /// A script reads why a goal stands still from fields, not from the note's prose.
    #[test]
    fn a_standing_goal_says_why_in_fields() {
        goal_wait::hold("standstill", "the plan's usage limit is reached", Some(now_ts() + 3_600_000));
        let w = goal_wait::current("standstill");
        let v = standstill("running", Some("Waiting: …"), 0, w.clone(), None);
        assert_eq!((v["kind"].as_str(), v["why"].as_str()), (Some("retry"), Some("the plan's usage limit is reached")));
        assert!(v["until"].as_i64().unwrap() > now_ts());
        assert!(standstill("paused", None, 0, w, None).is_null(), "paused is said by the status");
        let v = standstill("running", Some("Waiting: it is spending the $5.00 evenly …"), 0, None, Some(42));
        assert_eq!((v["kind"].as_str(), v["until"].as_i64()), (Some("pace"), Some(42)));
        assert_eq!(standstill("running", Some("Waiting: the disk …"), 0, None, None)["kind"], "disk");
        assert_eq!(standstill("running", Some("Waiting for your answer: which?"), 1, None, None)["kind"], "you");
        assert_eq!(standstill("paused", Some("Paused: the model can't be used."), 1, None, None)["kind"], "you");
        assert!(standstill("paused", Some(PAUSED_BY_USER), 1, None, None).is_null(), "an answer doesn't start a goal the user paused");
        let paused: Goal = serde_json::from_value(json!({ "id": "g", "title": "t", "description": "d", "folder": "/f", "baseBranch": "main", "goalBranch": "goal/g", "status": "paused", "note": PAUSED_BY_USER, "createdAt": 0, "updatedAt": 0, "checkinMinutes": 60, "maxWorkers": 1, "sandboxed": false, "kind": "general", "finishChecks": 0 })).unwrap();
        assert_eq!(idle_pause(&paused, &[]), Some("Paused: nothing new starts."), "no worker is finishing anything");
        for (status, note) in [("running", None), ("done", Some("Waiting: the disk")), ("capped", Some("Stopped."))] {
            assert!(standstill(status, note, 0, None, Some(1)).is_null(), "{status}");
        }
        goal_wait::over("standstill");
    }

    #[tokio::test]
    async fn a_goals_results_leave_what_is_drawn_on_its_board_meanwhile() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let b = crate::commands::boards::create(&db, &json!({ "title": "G" })).await.unwrap();
        let (lines, ()) = crate::commands::boards::drawn_during(&db, &b.id, async {
            for n in 0..8 { put_note(&db, &b.id, &new_id(), &format!("Result {n}"), "#bfdbfe").await.unwrap(); }
        }).await;
        assert_eq!(lines.len(), 40);
        assert_eq!(crate::commands::boards::get(&db, &b.id).await.unwrap().items.unwrap().as_array().unwrap().len(), 48);
    }

    /// The lead's turn takes minutes; a comment added to a card meanwhile is one it hasn't read.
    #[tokio::test]
    async fn an_answer_changed_while_the_lead_reads_it_reaches_the_next_check_in() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, status, created_at, updated_at) VALUES ('g', 't', 'd', '/f', 'main', 'goal/g', 'running', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO goal_cards (id, goal_id, kind, title, rating, answered_at, created_at) VALUES ('a', 'g', 'item', 'A', 8, 5, 0), ('b', 'g', 'item', 'B', 7, 5, 0)").execute(&db).await.unwrap();
        let read = new_feedback(&db, "g").await.unwrap();
        assert_eq!(read.len(), 2);
        sqlx::query("UPDATE goal_cards SET comment = 'the button is too small', answered_at = 9, fed_back_at = NULL WHERE id = 'a'").execute(&db).await.unwrap();
        fed_back(&db, &read).await.unwrap();
        let next = new_feedback(&db, "g").await.unwrap();
        assert_eq!(next.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["a"]);
    }

    /// T419: a goal that is over asks nothing and expects nothing more.
    #[tokio::test]
    async fn a_finished_goal_has_no_open_question_and_no_estimate() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for status in ["done", "cancelled"] {
            sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, status, created_at, updated_at) VALUES (?1, 't', 'd', '/f', 'main', 'goal/g', 'running', 0, 0)").bind(status).execute(&db).await.unwrap();
            let its = apply_plan(&db, status, &[json!("A")]).await.unwrap();
            add_card(&db, status, Some(&its[0].id), "question", "Couldn't finish: A", "", Some("?")).await.unwrap();
            set_status(&db, status, status, None).await.unwrap();
            assert!(cards(&db, status).await.unwrap().iter().all(|c| c.answered_at.is_some()), "{status}");
            let (per, total) = crate::goal_estimate::for_goal(&db, &get(&db, status).await.unwrap(), &its, 0.0).await;
            assert!(per.iter().all(Option::is_none) && total.is_null(), "{status}");
        }
    }

    /// Send pressed twice, the second after the lead has read the first.
    #[tokio::test]
    async fn the_same_answer_again_is_not_told_the_lead_twice() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, status, created_at, updated_at) VALUES ('g', 't', 'd', '/f', 'main', 'goal/g', 'running', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO goal_cards (id, goal_id, kind, title, question, created_at) VALUES ('q', 'g', 'question', 'Q', 'Which one?', 0)").execute(&db).await.unwrap();
        let say = |c: &str| save_answer(&db, "q", None, None, Some(c.into()));
        say("the blue one").await.unwrap();
        let read = new_feedback(&db, "g").await.unwrap();
        assert_eq!(read.len(), 1);
        fed_back(&db, &read).await.unwrap();
        say("the blue one ").await.unwrap();
        assert!(new_feedback(&db, "g").await.unwrap().is_empty());
        say("no, the red one").await.unwrap();
        assert_eq!(new_feedback(&db, "g").await.unwrap()[0].comment.as_deref(), Some("no, the red one"));
    }

    #[tokio::test]
    async fn a_zone_that_goes_with_its_chat_is_refused() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, chat_id, created_at, updated_at) VALUES ('mine', 'Mine', 'm', NULL, 0, 0), ('its', 'qwen', 'm', 'c', 0, 0)").execute(&db).await.unwrap();
        assert!(check_zones(&db, "mine", Some("")).await.is_ok());
        for (lead, worker) in [("its", None), ("mine", Some("its"))] {
            let e = check_zones(&db, lead, worker).await.unwrap_err();
            assert!(matches!(&e, AppError::Invalid(m) if m.contains("\"qwen\" belongs to one")), "{e}");
        }
        crate::commands::zones::keep(&db, "its").await.unwrap();
        assert!(check_zones(&db, "its", None).await.is_ok(), "kept, it is the user's own");
    }

    #[tokio::test]
    async fn a_goal_is_led_by_a_zone_that_can_do_it_and_filed_in_its_project() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query(
            "INSERT INTO zones (id, name, model, tools_enabled, created_at, updated_at) VALUES
             ('talk', 'Talk', 'm', '[\"web_search\"]', 0, 0), ('code', 'Code', 'm', '[\"file_system\"]', 1, 1), ('own', 'Own', 'm', '[]', 2, 2)",
        ).execute(&db).await.unwrap();
        sqlx::query(
            "INSERT INTO projects (id, name, directory, default_zone_id, created_at, updated_at) VALUES
             ('p', 'P', '/work/tides/', NULL, 0, 0), ('q', 'Q', NULL, 'own', 0, 0)",
        ).execute(&db).await.unwrap();
        let lead = |p: Option<&'static str>, files| { let db = db.clone(); async move { default_lead(&db, p, files).await.unwrap().unwrap() } };
        assert_eq!(lead(None, false).await, "talk");
        assert_eq!(lead(Some("p"), true).await, "code");
        assert_eq!(lead(Some("q"), true).await, "own", "the project's own zone wins");
        sqlx::query("INSERT INTO zones (id, name, model, tools_enabled, created_at, updated_at) VALUES ('plans', 'Plans', 'm', '[\"plan\"]', 3, 3)").execute(&db).await.unwrap();
        assert_eq!(lead(None, false).await, "plans", "no folder: one that works in steps");
        assert_eq!(lead(None, true).await, "code");
        let at = Path::new("/work/tides");
        assert_eq!(project_of(&db, None, at).await.unwrap().as_deref(), Some("p"));
        assert_eq!(project_of(&db, Some("q"), at).await.unwrap().as_deref(), Some("q"));
        assert_eq!(project_of(&db, None, Path::new("")).await.unwrap(), None);
        assert!(project_of(&db, Some("gone"), at).await.is_err());
        // The same folder by another name, and of two projects on it the older; a folder inside it is not it.
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("Repo");
        std::fs::create_dir_all(repo.join("app")).unwrap();
        for (id, dir, at) in [("new", &repo, 6), ("old", &repo.join("app").join(".."), 5)] {
            sqlx::query("INSERT INTO projects (id, name, directory, created_at, updated_at) VALUES (?1, ?1, ?2, ?3, 0)").bind(id).bind(dir.to_string_lossy()).bind(at).execute(&db).await.unwrap();
        }
        assert_eq!(project_of(&db, None, &repo.canonicalize().unwrap()).await.unwrap().as_deref(), Some("old"));
        assert_eq!(project_of(&db, None, &repo.join("app")).await.unwrap(), None);
        // One that is archived only when no other is on the folder.
        sqlx::query("UPDATE projects SET archived_at = 9 WHERE id = 'old'").execute(&db).await.unwrap();
        assert_eq!(project_of(&db, None, &repo.canonicalize().unwrap()).await.unwrap().as_deref(), Some("new"));
        assert_eq!(crate::grants::path_context(&db, &repo.to_string_lossy()).await.unwrap().project.unwrap().project_id, "new");
        sqlx::query("UPDATE projects SET archived_at = 9 WHERE id = 'new'").execute(&db).await.unwrap();
        assert_eq!(project_of(&db, None, &repo.canonicalize().unwrap()).await.unwrap().as_deref(), Some("old"));
        // As git names it on Windows.
        #[cfg(windows)]
        assert_eq!(project_of(&db, None, Path::new(&repo.to_string_lossy().replace('\\', "/"))).await.unwrap().as_deref(), Some("old"));
    }

    #[test]
    fn what_an_item_changed_reads_as_the_app_says_it() {
        assert_eq!(plain_stat("2 files changed, 5 insertions(+), 1 deletion(-)"), "2 files changed (+5 −1)");
        assert_eq!(plain_stat("1 file changed, 1 insertion(+)"), "1 file changed (+1 −0)");
        assert_eq!(plain_stat(""), "no file changes");
    }

    #[test]
    fn a_deleted_goals_folder_goes_only_when_empty() {
        let dir = std::env::temp_dir().join(format!("mz-goal-root-{}", new_id()));
        let (empty, held) = (dir.join("empty"), dir.join("held"));
        std::fs::create_dir_all(&empty).unwrap();
        std::fs::create_dir_all(held.join("goal")).unwrap();
        drop_if_empty(&empty);
        drop_if_empty(&held);
        assert!(!empty.exists() && held.join("goal").is_dir());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A repository with one commit on `main`, and an item's worktree of it on branch `item`.
    fn item_tree(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("mz-goal-{tag}-{}", new_id()));
        let (repo, root) = (base.join("repo"), base.join("goals"));
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        sh(&repo, "git init -q -b main . && git config user.email t@example.invalid && git config user.name t && echo one > a.txt && echo '*.log' > .gitignore && git add -A && git commit -qm init && git branch goal");
        let item = root.join("item-1");
        sh(&repo, &format!("git worktree add -q -b item '{}' goal", item.display()));
        (base, repo, root)
    }

    fn out(dir: &Path, args: &[&str]) -> String {
        String::from_utf8(std::process::Command::new("git").args(args).current_dir(dir).output().unwrap().stdout).unwrap()
    }

    #[tokio::test]
    async fn a_goals_check_in_time_is_its_schedules() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let clock = |repeat: &str, minutes: Option<i64>, time: Option<&str>| crate::schedule::ScheduleInput {
            id: Some("s".into()), name: "n".into(), prompt: "p".into(), repeat: Some(repeat.into()),
            interval_minutes: minutes, time_of_day: time.map(Into::into), ..Default::default()
        };
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, schedule_id, checkin_minutes, status, created_at, updated_at) VALUES ('g', 'T', 'd', '/f', 'main', 'goal/t', 's', 60, 'running', 0, 0)")
            .execute(&db).await.unwrap();
        assert_eq!(get(&db, "g").await.unwrap().checkin_minutes, 60, "no schedule: what the goal was given");
        crate::schedule::upsert(&db, clock("interval", Some(90), None)).await.unwrap();
        assert_eq!(get(&db, "g").await.unwrap().checkin_minutes, 90);
        let every_90 = next_checkin(&db, &get(&db, "g").await.unwrap()).await - now_ts();
        assert!((89 * 60_000..=90 * 60_000).contains(&every_90), "{every_90}");
        crate::schedule::upsert(&db, clock("daily", None, Some("09:00"))).await.unwrap();
        assert_eq!(get(&db, "g").await.unwrap().checkin_minutes, 1440);
        let at = chrono::DateTime::from_timestamp_millis(next_checkin(&db, &get(&db, "g").await.unwrap()).await).unwrap().with_timezone(&chrono::Local);
        assert_eq!(at.format("%H:%M").to_string(), "09:00", "resumed at any hour, it checks in when it was told to");
    }

    /// A Mac's git keeps the "é" of a title copied from a file name as one character, not the two it is given.
    #[tokio::test]
    async fn work_is_saved_on_a_branch_named_in_two_characters() {
        let t = tempfile::tempdir().unwrap();
        let (repo, wt, branch) = (t.path().join("repo"), t.path().join("wt"), "goal/re\u{301}sume\u{301}");
        std::fs::create_dir(&repo).unwrap();
        sh(&repo, "git init -q -b main && git config user.email t@t && git config user.name t && git commit -q --allow-empty -m init");
        add_worktree(&repo, &wt, &["-b", branch, &wt.to_string_lossy(), "main"]).await.unwrap();
        std::fs::write(wt.join("a.txt"), "a").unwrap();
        assert!(commit_left(&wt, branch, "left").await.unwrap());
    }

    /// One an older version let a worker into: finishing it would reset the worker's edits, and tidying would delete them.
    #[tokio::test]
    async fn a_half_made_folder_that_was_worked_in_is_left_whole() {
        let (base, repo, root) = item_tree("halfwork");
        let dir = root.join("item-2");
        sh(&repo, &format!("git worktree add -q --no-checkout -b two '{}' goal", dir.display()));
        std::fs::write(dir.join("a.txt"), "the worker's edit").unwrap();
        std::fs::write(dir.join("new.txt"), "new").unwrap();
        assert!(!commit_left(&dir, "two", "left").await.unwrap(), "not to be removed");
        assert!(unfinished_worktree(&dir), "and asking changed nothing");
        step_round(&repo, &dir).await.unwrap();
        assert!(!dir.exists());
        add_worktree(&repo, &dir, &[&dir.to_string_lossy(), "two"]).await.unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "one\n");
        let aside = std::fs::read_dir(&root).unwrap().flatten().find(|e| e.file_name().to_string_lossy().starts_with("item-2-set-aside")).unwrap().path();
        assert_eq!(std::fs::read_to_string(aside.join("a.txt")).unwrap(), "the worker's edit");
        assert_eq!(std::fs::read_to_string(aside.join("new.txt")).unwrap(), "new");
        assert_eq!(moved_aside(&dir), vec![aside.clone()]);
        assert!(moved_aside(&root.join("item-1")).is_empty());
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// Killed while the files of a worker's folder were being written, its next commit deleted the whole project.
    #[tokio::test]
    async fn a_worktree_cut_off_half_way_is_finished_before_it_is_worked_in() {
        let (base, repo, root) = item_tree("cutoff");
        let dir = root.join("item-2");
        sh(&repo, &format!("git worktree add -q --no-checkout -b two '{}' goal", dir.display()));
        sh(&dir, "touch \"$(git rev-parse --git-path index.lock)\"");
        assert!(unfinished_worktree(&dir) && !unfinished_worktree(&root.join("item-1")) && !unfinished_worktree(&repo));
        assert!(commit_left(&dir, "two", "left").await.unwrap());
        assert_eq!(out(&repo, &["show", "two:a.txt"]), "one\n", "nothing was deleted");
        add_worktree(&repo, &dir, &[&dir.to_string_lossy(), "two"]).await.unwrap();
        assert!(!unfinished_worktree(&dir));
        std::fs::write(dir.join("b.txt"), "b").unwrap();
        assert!(commit_left(&dir, "two", "left").await.unwrap());
        assert_eq!(out(&repo, &["ls-tree", "--name-only", "two"]), ".gitignore\na.txt\nb.txt\n");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[tokio::test]
    async fn a_cancel_commits_what_an_item_had_not() {
        let (base, repo, root) = item_tree("cancel");
        let item = root.join("item-1");
        sh(&repo, &format!("git worktree add -q '{}' goal", root.join("goal").display()));
        sh(&item, "echo two >> a.txt && mkdir d && echo new > d/new.txt && echo noise > x.log");
        let left = cancel_files(false, &repo, &root, &[(item.clone(), "item".into())]).await;
        assert!(left.is_empty() && !root.exists(), "{left:?}");
        assert_eq!(out(&repo, &["show", "item:a.txt"]), "one\ntwo\n");
        assert_eq!(out(&repo, &["show", "item:d/new.txt"]), "new\n");
        assert!(out(&repo, &["log", "-1", "--format=%s", "item"]).contains("cut off"));
        assert!(!out(&repo, &["ls-tree", "--name-only", "item"]).contains("x.log"), "ignored stays out");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[tokio::test]
    async fn a_worktree_whose_work_cannot_be_committed_stays() {
        for spoil in ["git config commit.gpgsign true && git config gpg.program false", "git -C ../goals/item-1 checkout -q --detach", "git -C ../goals/item-1 init -q inner && echo x > ../goals/item-1/inner/f && git -C ../goals/item-1/inner add f && git -C ../goals/item-1/inner -c user.name=t -c user.email=t@example.invalid commit -qm i"] {
            let (base, repo, root) = item_tree("stays");
            let item = root.join("item-1");
            std::fs::write(item.join("new.txt"), "new").unwrap();
            sh(&repo, spoil);
            let left = cancel_files(false, &repo, &root, &[(item.clone(), "item".into())]).await;
            assert_eq!(left, vec![item.clone()], "{spoil}");
            assert_eq!(std::fs::read_to_string(item.join("new.txt")).unwrap(), "new");
            std::fs::remove_dir_all(&base).unwrap();
        }
    }

    #[tokio::test]
    async fn a_copy_survives_a_cancel_and_goes_with_delete() {
        let base = std::env::temp_dir().join(format!("mz-goal-copy-{}", new_id()));
        let (src, root) = (base.join("src"), base.join("goals"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a.md"), "one\n").unwrap();
        let copy = crate::compete::isolate(&src, &root.join("goal")).await.unwrap();
        std::fs::write(copy.dir.join("a.md"), "two\n").unwrap();
        std::fs::write(copy.dir.join("b.md"), "new\n").unwrap();
        cancel_files(true, &src, &root, &[(copy.dir.clone(), String::new())]).await;
        assert_eq!(crate::compete::diff_stat(&crate::compete::diff(&copy).await.unwrap()).files, ["a.md", "b.md"]);
        delete_files(true, true, &src, &root).await;
        assert!(!root.exists());
        assert_eq!(std::fs::read_to_string(src.join("a.md")).unwrap(), "one\n");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[tokio::test]
    async fn scratch_files_survive_a_cancel_and_go_with_delete() {
        let root = std::env::temp_dir().join(format!("mz-goal-scratch-{}", new_id()));
        let item = root.join("item-1");
        std::fs::create_dir_all(&item).unwrap();
        std::fs::write(item.join("notes.md"), "found").unwrap();
        cancel_files(true, Path::new(""), &root, &[(item.clone(), String::new())]).await;
        assert_eq!(std::fs::read_to_string(item.join("notes.md")).unwrap(), "found");
        assert_eq!(files_in(&root), ["item-1/notes.md"]);
        delete_files(true, false, Path::new(""), &root).await;
        assert!(!root.exists());
    }

    #[test]
    fn a_goal_folder_that_is_wrong_says_how() {
        assert!(folder_problem("  ").unwrap().starts_with("give `folder`"));
        assert!(folder_problem("/no/such/goal/folder").unwrap().contains("isn't a folder"));
        assert_eq!(folder_problem(&std::env::temp_dir().to_string_lossy()), None);
    }

    use super::*;
    use crate::util::program::sh;

    #[test]
    fn workers_follow_the_ceiling_and_a_low_disk_holds_new_ones() {
        assert_eq!(worker_limit(true, None, 3), 1, "a goal asks for one by default");
        assert_eq!(worker_limit(true, Some(9), 3), 3, "the ceiling is today's 3");
        assert_eq!(worker_limit(true, Some(9), 8), 8, "raised in Settings");
        assert_eq!(worker_limit(true, Some(0), 8), 1);
        assert_eq!(worker_limit(false, Some(9), 8), 2, "code stays at two");
        assert_eq!(worker_limit(true, Some(2), 0), 1, "a ceiling below 1 still lets one run");
        let gb = 1u64 << 30;
        assert!(disk_hold(Some(2 * gb), 5).unwrap().contains("2.0 GB free, below the 5 GB floor"));
        assert!(disk_hold(Some(5 * gb), 5).is_none(), "at the floor is enough");
        assert!(disk_hold(Some(0), 0).is_none(), "0 is no guard");
        assert!(disk_hold(None, 5).is_none(), "unknown free space holds nothing");
    }

    #[tokio::test]
    async fn a_folder_copy_changes_nothing_in_the_folder_until_applied() {
        let t = tempfile::tempdir().unwrap();
        let (src, dest) = (t.path().join("notes"), t.path().join("copy"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a.txt"), "one\ntwo\nthree\n").unwrap();
        let copy = crate::compete::isolate(&src, &dest).await.unwrap();
        assert!(crate::compete::diff(&copy).await.unwrap().trim().is_empty(), "no change yet");
        std::fs::write(dest.join("a.txt"), "one\nTWO\nthree\n").unwrap();
        std::fs::write(dest.join("b.txt"), "new\n").unwrap();
        let patch = crate::compete::diff(&copy).await.unwrap();
        let stat = crate::compete::diff_stat(&patch);
        assert_eq!((stat.files.len(), stat.added, stat.removed), (2, 2, 1));
        assert_eq!(std::fs::read_to_string(src.join("a.txt")).unwrap(), "one\ntwo\nthree\n", "the folder is untouched");
        assert!(!src.join("b.txt").exists());

        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        // The user edited the same line meanwhile: nothing is written, not even the new file.
        std::fs::write(src.join("a.txt"), "one\nmine\nthree\n").unwrap();
        let src_s = src.to_string_lossy();
        assert!(crate::compete::run::apply_diff(&db, "lead", "t1", None, &src_s, &patch, false).await.is_err());
        assert!(!src.join("b.txt").exists(), "all or none");
        std::fs::write(src.join("a.txt"), "one\ntwo\nthree\n").unwrap();
        let files = crate::compete::run::apply_diff(&db, "lead", "t2", None, &src_s, &patch, false).await.unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(std::fs::read_to_string(src.join("a.txt")).unwrap(), "one\nTWO\nthree\n");
        assert_eq!(std::fs::read_to_string(src.join("b.txt")).unwrap(), "new\n");
    }

    #[tokio::test]
    async fn apply_takes_what_was_read_and_what_comes_meanwhile_stays_a_change() {
        let t = tempfile::tempdir().unwrap();
        let (src, dest) = (t.path().join("notes"), t.path().join("copy"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a.txt"), "one\n").unwrap();
        let mut copy = crate::compete::isolate(&src, &dest).await.unwrap();
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let goal = Goal { folder: src.to_string_lossy().into_owned(), kind: "general".into(), ..goal() };
        std::fs::write(dest.join("b.txt"), "read\n").unwrap();
        let read = crate::compete::diff_now(&copy).await.unwrap().1;
        std::fs::write(dest.join("né.txt"), "not read\n").unwrap();
        let e = apply_copy(&db, &goal, &mut copy, Some(&read)).await.unwrap_err();
        assert!(matches!(&e, AppError::Conflict(m) if m.starts_with("stale:")), "{e}");
        assert!(!src.join("b.txt").exists() && !src.join("né.txt").exists());

        // A worker writes as soon as the first of it is in the folder: it isn't there, so it is still offered.
        let (seen, late) = (src.join("b.txt"), dest.join("late.txt"));
        let worker = std::thread::spawn(move || {
            while !seen.exists() {
                std::thread::yield_now();
            }
            std::fs::write(late, "late\n").unwrap();
        });
        let read = crate::compete::diff_now(&copy).await.unwrap().1;
        assert_eq!(apply_copy(&db, &goal, &mut copy, Some(&read)).await.unwrap(), ["b.txt", "né.txt"]);
        worker.join().unwrap();
        assert!(!src.join("late.txt").exists());
        assert_eq!(crate::compete::diff_stat(&crate::compete::diff(&copy).await.unwrap()).files, ["late.txt"]);
        // A script names no tree: what is there now is applied.
        assert_eq!(apply_copy(&db, &goal, &mut copy, None).await.unwrap(), ["late.txt"]);
        assert!(crate::compete::diff(&copy).await.unwrap().trim().is_empty());
    }

    #[tokio::test]
    async fn a_delete_waits_for_the_cancel_that_is_saving_the_work() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let id = new_id();
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, status, created_at, updated_at) VALUES (?1, 'T', 'd', '/f', 'main', 'goal/t', 'running', 0, 0)").bind(&id).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO goal_items (id, goal_id, position, title, status, created_at, updated_at) VALUES ('i', ?1, 1, 'I', 'working', 0, 0)").bind(&id).execute(&db).await.unwrap();
        let cancel = to_end(&db, &id).await.unwrap().1;
        assert!(cancel.is_some());
        set_status(&db, &id, "cancelled", None).await.unwrap();
        let mut delete = Box::pin(to_end(&db, &id));
        assert!(tokio::time::timeout(Duration::from_millis(100), &mut delete).await.is_err(), "it went on while the work was being saved");
        sqlx::query("UPDATE goal_items SET status = 'pending'").execute(&db).await.unwrap();
        drop(cancel);
        assert!(delete.await.unwrap().1.is_none(), "saved: nothing left to do");
        // A cancel the app closed on is finished by the next one to ask.
        sqlx::query("UPDATE goal_items SET status = 'working'").execute(&db).await.unwrap();
        assert!(to_end(&db, &id).await.unwrap().1.is_some());
    }

    #[test]
    fn pacing_follows_the_line_and_stops_before_the_cap() {
        assert_eq!(pace(1e9, None, 0, None, 5), Pace::Go, "no cap: always go");
        assert_eq!(pace(4.0, Some(10.0), 0, None, 5), Pace::Go);
        assert_eq!(pace(9.6, Some(10.0), 0, None, 5), Pace::Stop, "stops a little before the cap");
        // Halfway to the deadline the line is at $5.
        assert_eq!(pace(4.0, Some(10.0), 0, Some(100), 50), Pace::Go);
        assert_eq!(pace(6.0, Some(10.0), 0, Some(100), 50), Pace::Wait);
        assert_eq!(pace(0.0, Some(10.0), 0, Some(100), 0), Pace::Go, "nothing spent at the start");
        assert_eq!(pace(9.0, Some(10.0), 0, Some(100), 500), Pace::Go, "past the deadline the line is the cap");
        assert_eq!(pace(1.0, Some(0.0), 0, None, 5), Pace::Go, "a zero cap reads as none");
    }

    #[test]
    fn a_long_result_note_is_as_tall_as_its_words() {
        assert_eq!(note_height("short", 360.0), 90.0);
        // 3,000 characters of words wrap to ~80 lines of 38; the old guess gave ~70 lines of 44 with no word waste.
        let long = "word ".repeat(600);
        let h = note_height(&long, 360.0);
        assert!(h >= 16.0 + 75.0 * 20.0 && h <= 16.0 + 90.0 * 20.0, "{h}");
        // Blank lines and a long unbroken paragraph count too.
        assert!(note_height("a\n\nb\n\nc", 360.0) >= 16.0 + 5.0 * 20.0);
    }

    #[test]
    fn downloads_are_listed_with_their_paths() {
        assert_eq!(files_note(&[]), "");
        let t = files_note(&[("a.pdf".into(), "/x/1.pdf".into()), ("b.csv".into(), "/x/2.csv".into())]);
        assert!(t.contains("- a.pdf: /x/1.pdf") && t.contains("- b.csv: /x/2.csv"));
    }

    #[test]
    fn slugs_are_branch_safe() {
        assert_eq!(slug("검색 고치기 ✨", 30), "검색-고치기");
        assert_eq!(slug("Phone app: parity with Desktop!", 30), "phone-app-parity-with-desktop");
        assert_eq!(slug("   ", 10), "goal");
        assert_eq!(slug("a/b..c", 10), "a-b-c");
        assert!(slug("abcdefghijklmnopqrstuvwxyz", 8).len() <= 8);
    }

    fn goal() -> Goal {
        Goal {
            id: "g".into(), title: "T".into(), description: "d".into(), folder: "/f".into(), base_branch: "main".into(),
            goal_branch: "goal/t".into(), lead_zone_id: None, worker_zone_id: None, worker_model: None, lead_chat_id: None,
            test_command: None, cap_usd: Some(5.0), deadline_at: None, checkin_minutes: 60, schedule_id: None, max_workers: 1,
            sandboxed: true, status: "running".into(), note: None, last_checkin_at: None, created_at: 0, updated_at: 0,
            kind: "code".into(), finish_line: None, board_id: None, finish_checks: 0, uncounted_micros: Some(0),
        }
    }

    #[test]
    fn plan_items_take_steps_titles_and_strings() {
        let got = plan_items(&[
            json!({ "step": "Compare prices", "detail": "Three shops", "acceptance": "a table with links" }),
            json!({ "title": "Read reviews" }),
            json!("Pick one"),
            json!({ "detail": "no title" }),
            json!({ "step": "   " }),
        ]);
        assert_eq!(
            got,
            [
                ("Compare prices".to_string(), Some("Three shops\n\nDone when: a table with links".to_string())),
                ("Read reviews".to_string(), None),
                ("Pick one".to_string(), None),
            ]
        );
        assert!(plan_items(&[]).is_empty());
    }

    #[test]
    fn the_finish_line_verdict_is_read_strictly() {
        assert_eq!(finish_verdict(&json!({ "met": true, "summary": " Buy the X200. " })), Ok(Verdict::Met("Buy the X200.".into())));
        assert!(finish_verdict(&json!({ "met": true })).is_err(), "met needs a summary");
        assert!(finish_verdict(&json!({ "summary": "x" })).is_err(), "no verdict without `met`");
        assert!(finish_verdict(&json!({ "met": "maybe" })).is_err());
        assert_eq!(finish_verdict(&json!({ "met": "yes", "summary": "ok" })), Ok(Verdict::Met("ok".into())));
        assert_eq!(finish_verdict(&json!({ "met": false, "missing": ["prices", " ", "warranty"] })), Ok(Verdict::NotMet("- prices\n- warranty".into())));
        assert!(matches!(finish_verdict(&json!({ "met": false })), Ok(Verdict::NotMet(m)) if m.contains("didn't say")));
    }

    #[test]
    fn sources_are_the_links_once_each() {
        let text = "Cheapest at [Shop](https://shop.example/x200). See https://en.wikipedia.org/wiki/X_(camera), and \
                    <https://reviews.example/a>.\nSources:\n- https://shop.example/x200\n- http://old.example/p?q=1;\n- https://";
        assert_eq!(sources(text), ["https://shop.example/x200", "https://en.wikipedia.org/wiki/X_(camera)", "https://reviews.example/a", "http://old.example/p?q=1"]);
        assert!(sources("no links, just httpish words").is_empty());
    }

    #[test]
    fn a_general_goals_board_note_names_the_finish_line() {
        let g = Goal { kind: "general".into(), finish_line: Some("A shortlist of 3 cameras with prices".into()), ..goal() };
        let note = board_note(&g, &[], &[], &[], Cost { micros: 500_000, ..Default::default() });
        assert!(note.contains("Finish line: A shortlist of 3 cameras") && !note.contains("Goal branch"), "{note}");
        assert_eq!(Goal { finish_line: Some(" ".into()), ..g }.finish_text(), "d", "an empty finish line is the description");
    }

    #[test]
    fn a_goal_ahead_of_its_line_says_when_it_goes_on() {
        let start = now_ts();
        let g = Goal { cap_usd: Some(10.0), created_at: start, deadline_at: Some(start + 100 * 3_600_000), ..goal() };
        let note = pace_note(2.0, &g);
        assert!(note.contains("$10.00 evenly") && note.ends_with(&format!("at {}.", goal_wait::clock(start + 20 * 3_600_000))), "{note}");
    }

    #[test]
    fn goal_turns_are_autonomous_for_the_sandbox() {
        let on = goal_turn(&goal());
        assert!(on.autonomous && on.sandbox.is_none(), "the zone's or app's setting decides");
        assert!(crate::sandbox::decide(None, None, crate::sandbox::Run { explicit: on.sandbox, unattended: on.autonomous, ..Default::default() }));
        let off = goal_turn(&Goal { sandboxed: false, ..goal() });
        assert_eq!(off.sandbox, Some(false), "a goal that turned it off beats \"always\"");
        assert!(!crate::sandbox::decide(Some("always"), None, crate::sandbox::Run { explicit: off.sandbox, unattended: true, ..Default::default() }));
    }

    #[test]
    fn the_board_carries_the_users_feedback() {
        let card = GoalCard {
            id: "c".into(), goal_id: "g".into(), item_id: None, kind: "item".into(), title: "Done: add".into(), body: String::new(),
            question: None, rating: Some(3), ticked: false, comment: Some("use integers".into()), answered_at: Some(1), fed_back_at: None, created_at: 0,
        };
        let note = board_note(&goal(), &[], &[card], &[], Cost { micros: 1_250_000, ..Default::default() });
        assert!(note.contains("Spent $1.25 of a $5.00 cap"));
        assert!(note.contains("On \"Done: add\": rated 3/10, said \"use integers\""), "{note}");
        assert!(board_note(&goal(), &[], &[], &[], Cost::default()).contains("No new feedback"));
    }

    #[tokio::test]
    async fn retry_sends_only_a_failed_item_back_and_closes_its_question() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, status, created_at, updated_at) VALUES ('g', 't', 'd', '/f', 'main', 'goal/t', 'running', 0, 0)")
            .execute(&db).await.unwrap();
        let its = apply_plan(&db, "g", &[json!("A"), json!("B")]).await.unwrap();
        sqlx::query("UPDATE goal_items SET status = 'failed', note = 'tests failed', attempts = 1 WHERE id = ?1").bind(&its[0].id).execute(&db).await.unwrap();
        add_card(&db, "g", Some(&its[0].id), "question", "Couldn't finish: A", "", Some("?")).await.unwrap();
        assert!(retry_in(&db, "g", &its[1].id, None).await.is_err(), "a pending item is not retried");
        assert!(retry_in(&db, "other", &its[0].id, None).await.is_err(), "nor through another goal");
        retry_in(&db, "g", &its[0].id, None).await.unwrap();
        let a = item(&db, &its[0].id).await.unwrap();
        assert_eq!((a.status.as_str(), a.note.as_deref(), a.attempts), ("pending", None, 1), "back to pending; its tries are kept");
        assert!(cards(&db, "g").await.unwrap().iter().all(|c| c.answered_at.is_some()), "its question is closed");
        let g = get(&db, "g").await.unwrap();
        let v = items_with_spend(&db, &g).await.unwrap();
        assert_eq!(v[0]["spentUsd"], json!(0.0));
        sqlx::query("UPDATE goals SET status = 'done' WHERE id = 'g'").execute(&db).await.unwrap();
        sqlx::query("UPDATE goal_items SET status = 'failed' WHERE id = ?1").bind(&its[0].id).execute(&db).await.unwrap();
        // A finished goal opens again, unless its spending limit is in the way.
        sqlx::query("UPDATE goals SET lead_chat_id = 'lead', cap_usd = 1 WHERE id = 'g'").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('lead', 'L', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chat_usage (chat_id, reported_cost_micros, updated_at) VALUES ('lead', 2000000, 0)").execute(&db).await.unwrap();
        let why = retry_in(&db, "g", &its[0].id, None).await.unwrap_err().to_string();
        assert!(why.contains("spending limit") && why.contains("$2.00 spent of $1.00"), "{why}");
        assert_eq!(get(&db, "g").await.unwrap().status, "done", "nothing changed");
        retry_in(&db, "g", &its[0].id, Some(5.0)).await.unwrap();
        let g = get(&db, "g").await.unwrap();
        assert_eq!((g.status.as_str(), g.cap_usd), ("running", Some(5.0)));
        add_card(&db, "g", None, "question", "Which?", "", Some("Blue or red?")).await.unwrap();
        assert_eq!(summary(&db, &get(&db, "g").await.unwrap()).await.unwrap()["openQuestions"], 1);
        set_status(&db, "g", "cancelled", None).await.unwrap();
        assert_eq!(summary(&db, &get(&db, "g").await.unwrap()).await.unwrap()["openQuestions"], 0, "a cancelled goal asks nothing");
        sqlx::query("UPDATE goal_items SET status = 'failed' WHERE id = ?1").bind(&its[0].id).execute(&db).await.unwrap();
        assert!(retry_in(&db, "g", &its[0].id, None).await.is_err(), "a cancelled goal's items stay as they are");
    }

    #[tokio::test]
    async fn a_card_marked_good_can_wait_again() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, created_at, updated_at) VALUES ('g', 't', 'd', '/f', 'main', 'goal/t', 0, 0)").execute(&db).await.unwrap();
        let id = add_card(&db, "g", None, "item", "Done: A", "", None).await.unwrap();
        sqlx::query("UPDATE goal_cards SET ticked = 1, answered_at = 1").execute(&db).await.unwrap();
        unanswer(&db, &id).await.unwrap();
        let c = &cards(&db, "g").await.unwrap()[0];
        assert!(!c.ticked && c.answered_at.is_none());
        sqlx::query("UPDATE goal_cards SET rating = 3, answered_at = 1").execute(&db).await.unwrap();
        unanswer(&db, &id).await.unwrap();
        assert!(cards(&db, "g").await.unwrap()[0].answered_at.is_some(), "a rated card keeps its answer");
    }

    #[tokio::test]
    async fn merge_into_the_users_branch_or_leaves_the_folder_as_it_was() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        sh(d, "git init -q -b main && git config core.autocrlf false && git config user.email t@t && git config user.name t && echo one > a && echo two > b && git add -A && git commit -qm i && git checkout -q -b goal/x && echo goal > a && echo new > c && git add -A && git commit -qm g && git checkout -q main");
        let state = || async { (git(d, &["rev-parse", "HEAD"]).await.unwrap(), git(d, &["status", "--porcelain"]).await.unwrap(), std::fs::read_to_string(d.join("a")).unwrap()) };
        // A dirty file the merge would touch, a staged one, a file in the way, another branch.
        for spoil in ["echo mine > a", "echo mine > b && git add b", "echo mine > c", "git checkout -q -b other"] {
            sh(d, spoil);
            let before = state().await;
            let why = merge_into(d, "main", "goal/x").await.unwrap_err().to_string();
            assert!(why.contains("Nothing changed"), "{spoil}: {why}");
            assert_eq!(state().await, before, "{spoil}");
            sh(d, "git reset -q --hard && git clean -qfd && git checkout -q main");
        }
        // A conflict is undone.
        sh(d, "git checkout -q -b clash && echo theirs > a && git commit -qam c && git checkout -q main && echo keep > b");
        sh(d, "git merge -q clash");
        let before = state().await;
        let why = merge_into(d, "main", "goal/x").await.unwrap_err().to_string();
        assert!(why.contains("conflicts in a"), "{why}");
        assert_eq!(state().await, before);
        assert!(git(d, &["rev-parse", "--verify", "-q", "MERGE_HEAD"]).await.is_err());
        // Clean, with an unrelated edit left alone.
        sh(d, "git reset -q --hard HEAD~1 && echo keep > b");
        assert_eq!(merge_into(d, "main", "goal/x").await.unwrap(), 2);
        assert_eq!(std::fs::read_to_string(d.join("a")).unwrap(), "goal\n");
        assert_eq!(std::fs::read_to_string(d.join("b")).unwrap(), "keep\n");
        assert!(merge_into(d, "main", "goal/x").await.unwrap_err().to_string().contains("already"));
    }

    /// The page has no Merge button in any of these: the note must not ask for it.
    #[tokio::test]
    async fn a_note_asks_for_the_merge_only_while_it_can_be_done() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("shop");
        std::fs::create_dir(&d).unwrap();
        sh(&d, "git init -q -b main && git config user.email t@t && git config user.name t && git commit -q --allow-empty -m i && git checkout -q -b goal/x && echo new > c && git add -A && git commit -qm g && git checkout -q main");
        let asks = "2 of 2 items merged into goal/x. When you're happy, press **Merge into main** on the goal's page.";
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, status, note, created_at, updated_at) VALUES ('g', 't', 'd', ?1, 'main', 'goal/x', 'done', ?2, 0, 0)")
            .bind(d.to_str().unwrap()).bind(asks).execute(&db).await.unwrap();
        let note = || async { view(&db, &get(&db, "g").await.unwrap()).await.unwrap()["note"].as_str().unwrap().to_string() };
        assert_eq!(note().await, asks);
        for (spoil, says) in [
            ("git branch -qm main trunk", "The branch main isn't in"),
            ("git branch -qm trunk main && git merge -q goal/x", "in main already"),
            ("git branch -qD goal/x", "The branch goal/x isn't in"),
            ("rm -rf .git", "isn't a git folder any more"),
            ("rm -rf ../shop", "isn't there"),
        ] {
            sh(&d, spoil);
            let n = note().await;
            assert!(n.starts_with("2 of 2 items merged into goal/x. ") && n.contains(says) && !n.contains(PRESS), "{spoil}: {n}");
        }
    }

    #[tokio::test]
    async fn a_new_plan_replaces_pending_items_and_keeps_finished_ones() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, created_at, updated_at) VALUES ('g', 't', 'd', '/f', 'main', 'goal/t', 0, 0)")
            .execute(&db).await.unwrap();
        let first = apply_plan(&db, "g", &[json!({"step": "Add", "detail": "add()"}), json!("Docs"), json!({"title": "Tests"})]).await.unwrap();
        assert_eq!(first.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), ["Add", "Docs", "Tests"]);
        sqlx::query("UPDATE goal_items SET status = 'merged' WHERE title = 'Add'").execute(&db).await.unwrap();
        // The lead names the merged item again, drops Docs and adds Lint.
        let next = apply_plan(&db, "g", &[json!("add"), json!("Tests"), json!({"step": "Lint", "acceptance": "clean"})]).await.unwrap();
        let got: Vec<(i64, &str, &str)> = next.iter().map(|i| (i.position, i.title.as_str(), i.status.as_str())).collect();
        assert_eq!(got, [(1, "Add", "merged"), (2, "Tests", "pending"), (3, "Lint", "pending")]);
        assert_eq!(next[2].detail.as_deref(), Some("Done when: clean"));
        assert!(apply_plan(&db, "g", &[]).await.is_err(), "an empty plan is refused");
        // An item's own model is kept, and survives the lead naming the item again without one.
        let m = apply_plan(&db, "g", &[json!({"step": "Tests", "model": " small-model "}), json!("Lint")]).await.unwrap();
        assert_eq!(m.iter().map(|i| (i.title.as_str(), i.model.as_deref())).collect::<Vec<_>>(), [("Add", None), ("Tests", Some("small-model")), ("Lint", None)]);
        let m = apply_plan(&db, "g", &[json!("Tests"), json!("Lint")]).await.unwrap();
        assert_eq!(m[1].model.as_deref(), Some("small-model"));
        // The user clearing it (a blank `model`) does clear it.
        let m = apply_plan(&db, "g", &[json!({"step": "Tests", "model": ""}), json!("Lint")]).await.unwrap();
        assert_eq!(m[1].model, None);
    }

    async fn with_goal() -> SqlitePool {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('lead', 'l', 0, 0), ('w', 'w', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, status, lead_chat_id, created_at, updated_at, uncounted_micros) VALUES ('g', 't', 'd', '/f', 'main', 'goal/t', 'running', 'lead', 0, 0, 0)").execute(&db).await.unwrap();
        db
    }

    #[tokio::test]
    async fn a_goal_is_saved_whole_or_not_at_all() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Z', 'm', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("CREATE TRIGGER full BEFORE INSERT ON goals BEGIN SELECT RAISE(ABORT, 'full'); END").execute(&db).await.unwrap();
        let new = || NewGoal { id: "g", title: "Tea", description: "d", folder: Path::new(""), base: "", goal_branch: "", lead_zone: "z", project: None, dir: Path::new("/d"), kind: "general", checkin: 60, max_workers: 1, board_id: None, template_id: None };
        let left = || sqlx::query_scalar::<_, i64>("SELECT (SELECT COUNT(*) FROM chats) + (SELECT COUNT(*) FROM triggers) + (SELECT COUNT(*) FROM goals) + (SELECT COUNT(*) FROM goal_items)").fetch_one(&db);
        assert!(save_new(&db, GoalInput::default(), new(), &[json!("A")]).await.is_err());
        assert_eq!(left().await.unwrap(), 0);
        sqlx::query("DROP TRIGGER full").execute(&db).await.unwrap();
        save_new(&db, GoalInput::default(), new(), &[json!("A")]).await.unwrap();
        assert_eq!(left().await.unwrap(), 4);
    }

    #[tokio::test]
    async fn an_item_part_way_done_is_not_forgotten_by_a_new_plan() {
        let db = with_goal().await;
        apply_plan(&db, "g", &[json!("Add"), json!("Docs"), json!("Tests")]).await.unwrap();
        sqlx::query("UPDATE goal_items SET chat_id = 'w', attempts = 1 WHERE title = 'Add'").execute(&db).await.unwrap();
        let seen = |l: Vec<GoalItem>| l.iter().map(|i| (i.position, i.title.clone(), i.status.clone(), i.chat_id.is_some())).collect::<Vec<_>>();
        let row = |p, t: &str, s: &str, c| (p, t.to_string(), s.to_string(), c);
        // Named again: the same item, with its chat. Left out: kept, and its place (its worktree's name) isn't given away.
        assert_eq!(seen(apply_plan(&db, "g", &[json!("Lint"), json!("add")]).await.unwrap()), [row(1, "Add", "pending", true), row(2, "Lint", "pending", false)]);
        let left_out = seen(apply_plan(&db, "g", &[json!("Lint")]).await.unwrap());
        assert_eq!(left_out, [row(1, "Add", "skipped", true), row(2, "Lint", "pending", false)]);
        assert_eq!(summary(&db, &get(&db, "g").await.unwrap()).await.unwrap()["itemsTotal"], 1);
        assert_eq!(seen(apply_plan(&db, "g", &[json!("Add"), json!("Lint")]).await.unwrap())[0], row(1, "Add", "pending", true), "and taken up again");
    }

    #[tokio::test]
    async fn a_turn_stops_at_the_goals_limit_and_only_there() {
        let db = with_goal().await;
        apply_plan(&db, "g", &[json!("Add")]).await.unwrap();
        sqlx::query("UPDATE goal_items SET chat_id = 'w', status = 'working'").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chat_usage (chat_id, reported_cost_micros, updated_at) VALUES ('w', 960000, 0)").execute(&db).await.unwrap();
        assert!(over_cap(&db, "w").await.is_none(), "no limit");
        sqlx::query("UPDATE goals SET cap_usd = 1").execute(&db).await.unwrap();
        assert!(over_cap(&db, "w").await.unwrap().contains("$0.96 of $1.00"));
        assert!(over_cap(&db, "lead").await.is_some());
        assert!(over_cap(&db, "someone's").await.is_none());
        sqlx::query("UPDATE goals SET cap_usd = 2").execute(&db).await.unwrap();
        assert!(over_cap(&db, "w").await.is_none());
        // A step that would pass the limit isn't taken: the last one cost $0.60, and $0.44 is left.
        sqlx::query("UPDATE chat_usage SET reported_cost_micros = 1560000").execute(&db).await.unwrap();
        assert!(over_cap(&db, "w").await.unwrap().contains("the last cost $0.60"));
        assert!(over_cap(&db, "w").await.is_some(), "nor when it is tried again");
        assert!(over_cap(&db, "lead").await.is_none(), "the lead's own steps are cheaper");
    }

    /// A worker's sub-agents spend the goal's money too, at every depth; a branch the user made of a worker's chat doesn't.
    #[tokio::test]
    async fn a_workers_sub_agents_stop_at_the_goals_limit_too() {
        let db = with_goal().await;
        apply_plan(&db, "g", &[json!("Add")]).await.unwrap();
        sqlx::query("UPDATE goal_items SET chat_id = 'w', status = 'working'").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Z', 'm', 0, 0)").execute(&db).await.unwrap();
        for (id, parent, zone) in [("w-sub", "w", Some("z")), ("w-deep", "w-sub", Some("z")), ("w-branch", "w", None), ("lead-sub", "lead", Some("z"))] {
            sqlx::query("INSERT INTO chats (id, title, parent_chat_id, initiated_by_zone_id, created_at, updated_at) VALUES (?1, 't', ?2, ?3, 0, 0)").bind(id).bind(parent).bind(zone).execute(&db).await.unwrap();
        }
        sqlx::query("INSERT INTO chat_usage (chat_id, reported_cost_micros, updated_at) VALUES ('w-deep', 1100000, 0)").execute(&db).await.unwrap();
        sqlx::query("UPDATE goals SET cap_usd = 1").execute(&db).await.unwrap();
        for c in ["lead", "lead-sub", "w", "w-sub", "w-deep"] {
            assert!(over_cap(&db, c).await.is_some_and(|w| w.contains("$1.10 of $1.00")), "{c}");
        }
        assert_eq!(over_cap(&db, "w-branch").await, None);
        // The item cost what its sub-agents did, and the lead only what its own did, also when the worker is a chat under it.
        sqlx::query("INSERT INTO chat_usage (chat_id, reported_cost_micros, updated_at) VALUES ('lead-sub', 200000, 0)").execute(&db).await.unwrap();
        sqlx::query("UPDATE chats SET parent_chat_id = 'lead', initiated_by_zone_id = 'z' WHERE id = 'w'").execute(&db).await.unwrap();
        assert_eq!((chat_spend(&db, "w").await.micros, chat_spend(&db, "lead").await.micros), (1_100_000, 200_000));
        sqlx::query("DELETE FROM chat_usage WHERE chat_id = 'lead-sub'").execute(&db).await.unwrap();
        // Some of it without a price: the least it cost, and it says so.
        unreported(&db, "w-sub").await;
        assert!(over_cap(&db, "w-deep").await.is_some_and(|w| w.contains("$1.10+ of $1.00")));
        sqlx::query("UPDATE goal_items SET status = 'failed'").execute(&db).await.unwrap();
        let it: String = sqlx::query_scalar("SELECT id FROM goal_items").fetch_one(&db).await.unwrap();
        assert!(retry_check(&db, "g", &it, None).await.unwrap_err().to_string().contains("$1.10+ spent of $1.00"));
    }

    /// A lead of its own: what a chat's last step cost is kept by its id, for every test at once.
    async fn led_by(db: &SqlitePool, chat: &str) {
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES (?1, 'l', 0, 0)").bind(chat).execute(db).await.unwrap();
        sqlx::query("UPDATE goals SET lead_chat_id = ?1").bind(chat).execute(db).await.unwrap();
    }

    /// A provider's reply without a cost: 1M tokens in, 100k out, on a zone's model at $3 and $15.
    async fn unreported(db: &SqlitePool, chat: &str) {
        sqlx::query("INSERT OR IGNORE INTO providers (id, name, base_url, created_at) VALUES ('p', 'P', 'https://api.example.com/v1', 0)").execute(db).await.unwrap();
        sqlx::query("INSERT OR IGNORE INTO zones (id, name, provider_id, model, created_at, updated_at) VALUES ('z', 'Z', 'p', 'big-model', 0, 0)").execute(db).await.unwrap();
        sqlx::query("UPDATE chats SET zone_id = 'z' WHERE id = ?1").bind(chat).execute(db).await.unwrap();
        sqlx::query("INSERT INTO chat_usage (chat_id, input_tokens, output_tokens, updated_at) VALUES (?1, 1000000, 100000, 0)").bind(chat).execute(db).await.unwrap();
    }

    async fn price(db: &SqlitePool) {
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"modelPrices\":{\"big-model\":{\"input\":3,\"output\":15}}}')").execute(db).await.unwrap();
    }

    #[tokio::test]
    async fn a_goals_limit_counts_what_has_only_a_price() {
        let db = with_goal().await;
        led_by(&db, "lead-priced").await;
        sqlx::query("UPDATE goals SET cap_usd = 4").execute(&db).await.unwrap();
        unreported(&db, "lead-priced").await;
        price(&db).await;
        assert_eq!(view(&db, &get(&db, "g").await.unwrap()).await.unwrap()["spentUsd"], json!(4.5));
        assert!(over_cap(&db, "lead-priced").await.is_some_and(|w| w.contains("$4.50 of $4.00")));
    }

    #[tokio::test]
    async fn a_new_price_stops_a_live_goal_it_puts_at_its_limit() {
        let db = with_goal().await;
        led_by(&db, "lead-new-price").await;
        sqlx::query("UPDATE goals SET cap_usd = 4, status = 'planning'").execute(&db).await.unwrap();
        unreported(&db, "lead-new-price").await;
        assert!(at_cap(&db, "g").await.is_none(), "nothing has a price yet");
        price(&db).await;
        assert!(at_cap(&db, "g").await.is_some());
        for sql in ["UPDATE goals SET status = 'paused'", "UPDATE goals SET status = 'running', cap_usd = 5", "UPDATE goals SET cap_usd = NULL"] {
            sqlx::query(sql).execute(&db).await.unwrap();
            assert!(at_cap(&db, "g").await.is_none(), "{sql}");
        }
    }

    #[tokio::test]
    async fn a_goal_from_before_the_update_goes_on_and_says_why() {
        let db = with_goal().await;
        led_by(&db, "lead-before").await;
        sqlx::query("UPDATE goals SET cap_usd = 4, uncounted_micros = NULL").execute(&db).await.unwrap();
        apply_plan(&db, "g", &[json!("Add")]).await.unwrap();
        sqlx::query("UPDATE goal_items SET chat_id = 'w', status = 'merged', cost_micros = 0, tokens = 1100000").execute(&db).await.unwrap();
        for c in ["lead-before", "w"] {
            unreported(&db, c).await;
        }
        price(&db).await;
        // Before anything has looked at it, its limit counts as it did.
        assert_eq!((spend(&db, &get(&db, "g").await.unwrap()).await.micros, over_cap(&db, "lead-before").await), (0, None));
        for _ in 0..2 {
            count_from_here(&db, &get(&db, "g").await.unwrap()).await.unwrap();
        }
        let g = get(&db, "g").await.unwrap();
        assert_eq!((g.uncounted_micros, spend(&db, &g).await.micros, over_cap(&db, "lead-before").await), (Some(9_000_000), 0, None));
        let cards = cards(&db, "g").await.unwrap();
        assert!(cards.len() == 1 && cards[0].body.contains("About $9.00 spent before") && cards[0].body.contains("limit of $4.00"), "{cards:?}");
        assert_eq!(items(&db, "g").await.unwrap()[0].cost_micros, Some(4_500_000), "what the estimates learn from");
        // From here on it counts, and stops there.
        sqlx::query("UPDATE chat_usage SET input_tokens = 2400000 WHERE chat_id = 'lead-before'").execute(&db).await.unwrap();
        assert!(over_cap(&db, "lead-before").await.is_some_and(|w| w.contains("$4.20 of $4.00")));
        // A provider that reports by now is counted as it was before the update.
        sqlx::query("UPDATE chat_usage SET reported_cost_micros = 4100000 WHERE chat_id = 'lead-before'").execute(&db).await.unwrap();
        assert_eq!(spend(&db, &get(&db, "g").await.unwrap()).await.micros, 4_100_000);
        sqlx::query("UPDATE chat_usage SET reported_cost_micros = NULL").execute(&db).await.unwrap();
        // Over, it says all it cost.
        sqlx::query("UPDATE goals SET status = 'done'").execute(&db).await.unwrap();
        assert_eq!(spend(&db, &get(&db, "g").await.unwrap()).await.micros, 13_200_000);
    }

    #[tokio::test]
    async fn a_cost_nobody_knows_is_not_nothing() {
        let db = with_goal().await;
        apply_plan(&db, "g", &[json!("Add")]).await.unwrap();
        sqlx::query("UPDATE goal_items SET chat_id = 'w', status = 'working'").execute(&db).await.unwrap();
        unreported(&db, "w").await;
        let g = get(&db, "g").await.unwrap();
        let v = view(&db, &g).await.unwrap();
        assert_eq!((&v["unpriced"], &v["items"][0]["spentUsd"]), (&json!(true), &Value::Null));
        assert!(board_note(&g, &[], &[], &[], spend(&db, &g).await).contains("Spent not priced"));
        let it = items(&db, "g").await.unwrap().remove(0);
        assert!(settle(&db, &it, "merged", "", ("item", "Done", "", None)).await.unwrap());
        let now = item(&db, &it.id).await.unwrap();
        assert_eq!((now.cost_micros, now.tokens), (None, Some(1_100_000)), "no estimate learns that it was free");
        sqlx::query("INSERT INTO chat_usage (chat_id, reported_cost_micros, updated_at) VALUES ('lead', 1200000, 0)").execute(&db).await.unwrap();
        assert_eq!(spend(&db, &g).await.words(), "$1.20+");
        // On the user's own computer it is free.
        sqlx::query("UPDATE providers SET base_url = 'http://localhost:1234/v1'").execute(&db).await.unwrap();
        assert_eq!(spend(&db, &g).await.words(), "$1.20");
    }

    #[tokio::test]
    async fn a_check_in_with_nothing_new_is_not_paid_for() {
        let db = with_goal().await;
        let all = apply_plan(&db, "g", &[json!("Add")]).await.unwrap();
        let mut g = get(&db, "g").await.unwrap();
        assert!(!nothing_new(&g, &all, &[]), "the first one always runs");
        g.last_checkin_at = Some(now_ts() + 5);
        assert!(nothing_new(&g, &all, &[]));
        g.last_checkin_at = Some(all[0].updated_at - 5);
        assert!(!nothing_new(&g, &all, &[]), "an item moved since");
        add_card(&db, "g", None, "question", "Which colour?", "", Some("Red or blue?")).await.unwrap();
        sqlx::query("UPDATE goal_cards SET comment = 'blue', answered_at = 5").execute(&db).await.unwrap();
        let said = new_feedback(&db, "g").await.unwrap();
        g.last_checkin_at = Some(now_ts() + 5);
        assert!(!nothing_new(&g, &all, &said), "the user answered");
        // What was decided stays in every later note, with the goal itself: the lead's chat may have been condensed since.
        assert!(decided(&db, "g").await.unwrap().is_empty());
        fed_back(&db, &said).await.unwrap();
        let note = board_note(&g, &all, &[], &decided(&db, "g").await.unwrap(), Cost::default());
        assert!(note.contains("in the user's words: d") && note.contains("Which colour?") && note.contains("\"blue\""), "{note}");
    }

    #[tokio::test]
    async fn an_answer_from_an_earlier_turn_is_not_this_turns() {
        let db = with_goal().await;
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m', 'lead', 'assistant', '[{\"type\":\"text\",\"text\":\"Planned.\"}]', 10)").execute(&db).await.unwrap();
        assert_eq!(crate::tools::subchat::last_response(&db, "lead").await.unwrap(), "Planned.");
        assert_eq!(crate::tools::subchat::response_since(&db, "lead", 11).await.unwrap(), "");
        // Nor where a device with a clock far ahead wrote the message before it.
        let from = message_time(&db, "lead", 5).await.unwrap();
        assert_eq!(crate::tools::subchat::response_since(&db, "lead", from).await.unwrap(), "");
        // Nor is what the lead answered to a message the user wrote while it worked, run in the same go.
        let text = |t: &str| json!([{ "type": "text", "text": t }]).to_string();
        for (id, role, content, calls, at) in [("p", "user", text("Goal check-in."), None, 20), ("a", "assistant", text("Looking."), Some("[{}]"), 21), ("b", "assistant", text("Two are done."), None, 22), ("u", "user", text("how is it?"), None, 23), ("c", "assistant", text("Fine."), None, 24)] {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, tool_calls, created_at) VALUES (?1, 'lead', ?2, ?3, ?4, ?5)").bind(id).bind(role).bind(content).bind(calls).bind(at).execute(&db).await.unwrap();
        }
        assert_eq!(crate::tools::subchat::response_since(&db, "lead", 20).await.unwrap(), "Two are done.");
    }

    #[tokio::test]
    async fn items_that_fail_one_after_another_are_counted() {
        let db = with_goal().await;
        let mut l = apply_plan(&db, "g", &[json!("A"), json!("B"), json!("C"), json!("D")]).await.unwrap();
        for (i, (status, at)) in [("failed", 1), ("merged", 2), ("failed", 3), ("failed", 4)].into_iter().enumerate() {
            (l[i].status, l[i].finished_at) = (status.into(), Some(at));
        }
        assert_eq!(failed_in_a_row(&l), 2);
        l[1].status = "failed".into();
        assert_eq!(failed_in_a_row(&l), 4);
        assert_eq!(failed_words("The worker", "it went round in circles (x)"), "The worker was stopped: it went round in circles (x).");
        assert_eq!(failed_words("The lead", "503"), "The lead's turn failed: 503");
    }

    #[tokio::test]
    async fn the_end_says_what_was_not_done_and_why() {
        let db = with_goal().await;
        let mut l = apply_plan(&db, "g", &[json!("Add"), json!("Docs"), json!("Lint")]).await.unwrap();
        l[0].status = "merged".into();
        (l[1].status, l[1].note) = ("failed".into(), Some("The check failed:\nlong output".into()));
        (l[2].status, l[2].note) = ("skipped".into(), Some("Left out of the plan".into()));
        assert_eq!(account(&l, Cost { micros: 4_200_000, ..Default::default() }, 183_600_000), "1 of 2 items done · $4.20 · 2 days 3 h from start to end\n\nNot done:\n- Docs: The check failed\n- Lint: Left out of the plan");
        assert_eq!((long_time(20_000), long_time(5_400_000), long_time(86_400_000)), ("1 min".into(), "1 h 30 min".into(), "1 day".into()));
    }

    #[tokio::test]
    async fn merging_is_gated_by_the_check() {
        let t = tempfile::tempdir().unwrap();
        let repo = t.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        sh(&repo, "git init -q -b main && git config core.autocrlf false && git config user.email t@t && git config user.name t && \
                   printf 'a\\n' > a.txt && git add -A && git commit -qm init && git branch goal/x");
        let gdir = t.path().join("goal");
        sh(&repo, &format!("git worktree add -q '{}' goal/x", gdir.display()));
        let item = |name: &str, file: &str, text: &str| {
            sh(&repo, &format!("git checkout -q -b {name} goal/x && printf '{text}' > '{file}' && git add -A && git commit -qm {name} && git checkout -q main"));
        };
        let check = Some("git grep --no-index -q ok a.txt"); // the same in sh and cmd
        let limit = Duration::from_secs(30);

        sh(&gdir, "touch $(git rev-parse --git-path index.lock) && ! git commit -q --allow-empty -m locked 2>/dev/null");
        unlock(&gdir).await;
        sh(&gdir, "git add -A");

        sh(&repo, "git branch empty goal/x");
        assert_eq!(merge_item(&gdir, "empty", check, limit, &Value::Null).await.unwrap(), Merge::NoChange);

        item("good", "a.txt", "ok\\n");
        item("bad", "a.txt", "broken\\n");
        assert!(matches!(merge_item(&gdir, "good", check, limit, &Value::Null).await.unwrap(), Merge::Merged(s) if s.contains("1 file changed")));
        assert_eq!(std::fs::read_to_string(gdir.join("a.txt")).unwrap(), "ok\n");

        let head = |d: &Path| String::from_utf8(std::process::Command::new("git").args(["rev-parse", "HEAD"]).current_dir(d).output().unwrap().stdout).unwrap();
        let before = head(&gdir);
        // "bad" branched before "good" merged, so it conflicts on a.txt.
        assert_eq!(merge_item(&gdir, "bad", check, limit, &Value::Null).await.unwrap(), Merge::Conflict("a.txt".into()));
        assert_eq!(head(&gdir), before, "a conflict leaves the goal branch as it was");
        // A name git would write in escapes and a space would split in two.
        item("theirs", "日本 語.txt", "one\\n");
        item("ours", "日本 語.txt", "two\\n");
        assert!(matches!(merge_item(&gdir, "theirs", check, limit, &Value::Null).await.unwrap(), Merge::Merged(_)));
        assert_eq!(merge_item(&gdir, "ours", check, limit, &Value::Null).await.unwrap(), Merge::Conflict("日本 語.txt".into()));
        let before = head(&gdir);

        sh(&repo, "git checkout -q -b breaks goal/x && printf 'nope\\n' > a.txt && git commit -qam breaks && git checkout -q main");
        assert!(matches!(merge_item(&gdir, "breaks", check, limit, &Value::Null).await.unwrap(), Merge::TestsFailed(_)));
        assert_eq!(merge_item(&gdir, "breaks", Some("exit 3"), limit, &Value::Null).await.unwrap(), Merge::TestsFailed("It printed nothing and ended with exit code 3.".into()), "a silent check still says why");
        assert_eq!(head(&gdir), before, "a failed check undoes the merge");
        assert_eq!(std::fs::read_to_string(gdir.join("a.txt")).unwrap(), "ok\n");

        // A check that never ran isn't one that failed: nothing merged, and the user reads why.
        sh(&repo, "git checkout -q -b unchecked goal/x && printf 'x\\n' > u.txt && git add u.txt && git commit -qm unchecked && git checkout -q main");
        let e = merge_item(&gdir, "unchecked", Some("a\0b"), limit, &Value::Null).await.unwrap_err();
        assert!(e.to_string().contains(CANT_CHECK), "{e}");
        assert_eq!(head(&gdir), before);
        assert_eq!(cant_check(&AppError::Other(format!("{CANT_CHECK}it is off. Ask the user to delete x"))).1, "It is off. Delete x. The goal then goes on by itself.");

        // The check sees the merge before the goal branch does, so a crash during it leaves the branch alone, …
        item("slow", "c.txt", "c\\n");
        let unmoved = format!("git ls-files --error-unmatch c.txt && git merge-base --is-ancestor HEAD {}", head(&gdir).trim());
        sh(&gdir, "git merge -q --no-ff --no-commit slow"); // as a kill mid-check leaves it
        let Merge::Merged(stat) = merge_item(&gdir, "slow", Some(&unmoved), limit, &Value::Null).await.unwrap() else { panic!("picked up again") };
        // … and one merged just before the close is known as merged, not as a worker that did nothing.
        let after = head(&gdir);
        assert_eq!(merge_item(&gdir, "slow", check, limit, &Value::Null).await.unwrap(), Merge::Merged(stat));
        assert_eq!(head(&gdir), after);

        // Junk left in the goal worktree doesn't block the next merge.
        std::fs::write(gdir.join("junk.txt"), "x").unwrap();
        item("more", "b.txt", "b\\n");
        assert!(matches!(merge_item(&gdir, "more", check, limit, &Value::Null).await.unwrap(), Merge::Merged(_)));
        assert!(!gdir.join("junk.txt").exists());
    }

    /// A plan saved while the app writes elsewhere waits for the lock; it was refused at once ("database is locked").
    #[tokio::test]
    async fn a_plan_is_saved_while_others_write() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::init(dir.path()).await.unwrap();
        sqlx::query("INSERT INTO goals (id, title, description, folder, goal_branch, base_branch, created_at, updated_at) VALUES ('g', 't', '', '', '', '', 0, 0)").execute(&db).await.unwrap();
        let writer = {
            let db = db.clone();
            tokio::spawn(async move {
                for i in 0.. {
                    let _ = sqlx::query("INSERT INTO settings (key, value) VALUES (?1, '1')").bind(format!("w{i}")).execute(&db).await;
                }
            })
        };
        for _ in 0..200 {
            apply_plan(&db, "g", &[json!({ "step": "a" }), json!({ "step": "b" })]).await.unwrap();
        }
        writer.abort();
    }

    /// After a kill: a turn cut off is carried on, one that ended goes to the merge, one that never began starts over.
    #[tokio::test]
    async fn a_worker_is_picked_up_where_the_close_left_it() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('w', 't', 0, 0)").execute(&db).await.unwrap();
        let mut it = GoalItem {
            id: "i".into(), goal_id: "g".into(), position: 1, title: "t".into(), detail: None, status: "working".into(), branch: None, work_dir: None,
            chat_id: None, attempts: 1, note: None, created_at: 0, updated_at: now_ts(), finished_at: None, model: None,
            started_at: None, active_ms: 0, cost_micros: None, tokens: None, model_used: None, est_low_ms: None, est_high_ms: None, est_cost_micros: None, backfilled: false,
        };
        assert_eq!(left_at(&db, &it).await, None);
        it.chat_id = Some("w".into());
        assert_eq!(left_at(&db, &it).await, None, "no turn began");
        let say = |id: &'static str, role: &'static str, at: i64| {
            let db = db.clone();
            async move { sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, 'w', ?2, '[]', ?3)").bind(id).bind(role).bind(at).execute(&db).await.unwrap() }
        };
        say("m1", "user", 1).await;
        crate::events::record(&db, "w", Some("t1"), None, "turn_start", "", None).await;
        assert_eq!(left_at(&db, &it).await, Some(LeftAt::MidTurn("w".into())));
        say("m2", "assistant", 2).await;
        crate::events::record(&db, "w", Some("t1"), None, "turn_end", "", None).await;
        assert_eq!(left_at(&db, &it).await, Some(LeftAt::TurnOver(None)));
        it.updated_at = now_ts() + 60_000;
        assert_eq!(left_at(&db, &it).await, None, "sent back for a fix round that never began");
    }

    async fn db_with_item() -> SqlitePool {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, status, worker_model, created_at, updated_at) VALUES ('g', 't', 'd', '/f', 'main', 'goal/t', 'running', 'gm', 0, 0)")
            .execute(&db).await.unwrap();
        apply_plan(&db, "g", &[json!("A")]).await.unwrap();
        db
    }

    /// `db_with_item` with its item at work in chat `w`, which has cost `micros`.
    async fn at_work(micros: i64) -> (SqlitePool, String) {
        let db = db_with_item().await;
        let id: String = sqlx::query_scalar("SELECT id FROM goal_items").fetch_one(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Z', 'm', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('lead', 'l', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, parent_chat_id, initiated_by_zone_id, created_at, updated_at) VALUES ('w', 't', 'lead', 'z', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chat_usage (chat_id, reported_cost_micros, updated_at) VALUES ('w', ?1, 0)").bind(micros).execute(&db).await.unwrap();
        sqlx::query("UPDATE goals SET lead_chat_id = 'lead', cap_usd = 5").execute(&db).await.unwrap();
        sqlx::query("UPDATE goal_items SET chat_id = 'w', status = 'working', attempts = 1").execute(&db).await.unwrap();
        (db, id)
    }

    /// Deleted with Undo still on offer: no turn may run there, and it can't be made again under its id yet.
    #[tokio::test]
    async fn a_chat_that_may_come_back_is_neither_there_nor_gone() {
        let (db, _) = at_work(0).await;
        assert!(chat_exists(&db, "w").await && chat_exists(&db, "lead").await && going(&db, "g").await.is_empty());
        sqlx::query("UPDATE chats SET deleting_at = 5").execute(&db).await.unwrap();
        assert!(!chat_exists(&db, "w").await && !chat_exists(&db, "lead").await);
        assert_eq!(going(&db, "g").await, HashSet::from(["w".to_string(), "lead".into()]));
        sqlx::query("DELETE FROM chats").execute(&db).await.unwrap();
        assert!(!chat_exists(&db, "lead").await && going(&db, "g").await.is_empty());
    }

    /// A goal that was done and then deleted left its check-ins among the automations, for a goal that is no more.
    #[tokio::test]
    async fn a_goal_that_is_deleted_takes_its_check_ins_with_it() {
        let (db, _) = at_work(0).await;
        let input = crate::schedule::ScheduleInput { name: "Goal check-in: t".into(), prompt: "p".into(), target: Some("chat".into()), chat_id: Some("lead".into()), repeat: Some("interval".into()), interval_minutes: Some(60), ..Default::default() };
        let sid = crate::schedule::upsert(&db, input).await.unwrap().id;
        sqlx::query("UPDATE goals SET schedule_id = ?1, status = 'done'").bind(&sid).execute(&db).await.unwrap();
        assert_eq!(forget(&db, &get(&db, "g").await.unwrap()).await.unwrap(), Some(sid));
        let left: i64 = sqlx::query_scalar("SELECT (SELECT COUNT(*) FROM triggers) + (SELECT COUNT(*) FROM goals)").fetch_one(&db).await.unwrap();
        assert_eq!(left, 0);
    }

    /// Two workers, and the goal stopped at its limit while one was still at it when the app closed: after a raise it stayed "working" for good.
    #[tokio::test]
    async fn a_worker_left_in_a_goal_stopped_at_its_limit_goes_on_when_that_is_raised() {
        let (db, id) = at_work(5_000_000).await;
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m', 'w', 'user', '[]', 1)").execute(&db).await.unwrap();
        crate::events::record(&db, "w", Some("t1"), None, "turn_start", "", None).await;
        sqlx::query("UPDATE goal_items SET note = 'Waiting for Garden'").execute(&db).await.unwrap();
        set_status(&db, "g", "capped", None).await.unwrap();
        let g = get(&db, "g").await.unwrap();
        assert!(take_up(&db, &g, &items(&db, "g").await.unwrap()).await.is_empty(), "nothing is spent past the limit");
        let it = item(&db, &id).await.unwrap();
        assert_eq!((it.status.as_str(), it.attempts, it.chat_id.as_deref()), ("pending", 0, Some("w")), "a raise starts it again, in its chat");
        assert!(!item_text(&it).contains("Garden"), "no try of its was turned down");
        // Paused or running, it is carried on at once; one whose turn had ended is taken in, also at the limit.
        sqlx::query("UPDATE goal_items SET status = 'working'").execute(&db).await.unwrap();
        set_status(&db, "g", "paused", None).await.unwrap();
        let g = get(&db, "g").await.unwrap();
        assert!(matches!(&take_up(&db, &g, &items(&db, "g").await.unwrap()).await[..], [(_, LeftAt::MidTurn(_))]));
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m2', 'w', 'assistant', '[]', 2)").execute(&db).await.unwrap();
        crate::events::record(&db, "w", Some("t1"), None, "turn_end", "", None).await;
        set_status(&db, "g", "capped", None).await.unwrap();
        let g = get(&db, "g").await.unwrap();
        assert!(matches!(&take_up(&db, &g, &items(&db, "g").await.unwrap()).await[..], [(_, LeftAt::TurnOver(None))]));
    }

    #[tokio::test]
    async fn a_stopped_goal_keeps_words_that_fit_it() {
        let (db, _) = at_work(1_000_000).await;
        own_question(&db, "g", "No plan yet", "why", "Check in now to try again.").await.unwrap();
        set_live_note(&db, "g", "Check in now to go on.").await;
        set_status(&db, "g", "paused", Some("press Resume")).await.unwrap();
        set_live_note(&db, "g", "Check in now to go on.").await;
        assert_eq!(get(&db, "g").await.unwrap().note.as_deref(), Some("press Resume"));
        let open: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM goal_cards WHERE answered_at IS NULL AND id LIKE 'own-%'").fetch_one(&db).await.unwrap();
        assert_eq!(open, 0);
    }

    #[tokio::test]
    async fn a_worker_is_not_sent_back_past_the_spending_limit() {
        let (db, id) = at_work(1_000_000).await;
        let (g, it) = (get(&db, "g").await.unwrap(), item(&db, &id).await.unwrap());
        assert!(!held_at_cap(&db, &g, &it, "the check failed").await.unwrap());
        assert_eq!(item(&db, &id).await.unwrap().status, "working");
        sqlx::query("UPDATE chat_usage SET reported_cost_micros = 5000000").execute(&db).await.unwrap();
        assert!(held_at_cap(&db, &g, &it, "the check failed").await.unwrap());
        let it = item(&db, &id).await.unwrap();
        assert_eq!((it.status.as_str(), it.note.as_deref()), ("pending", Some("the check failed")));
        assert!(item_text(&it).contains("wasn't taken: the check failed"), "it hears why once the limit is raised");
        // The plan written anew without it: what it cost is still spent.
        apply_plan(&db, "g", &[json!("B")]).await.unwrap();
        assert_eq!(spend(&db, &g).await.usd(), 5.0);
    }

    /// Its reason was cleared by the next step of the goal, and it was "working" until the next start.
    #[tokio::test]
    async fn an_item_that_cannot_be_taken_in_fails_and_says_why() {
        let (db, id) = at_work(0).await;
        let (goal, title) = give_up(&db, &id, "the index is locked").await.unwrap().unwrap();
        assert_eq!((goal.id.as_str(), title.as_str(), item(&db, &id).await.unwrap().status.as_str()), ("g", "A", "failed"));
        let card = cards(&db, "g").await.unwrap().remove(0);
        assert!(card.kind == "question" && card.body.contains("the index is locked"), "{card:?}");
        assert!(give_up(&db, &id, "again").await.unwrap().is_none(), "said once");
        assert!(retry_check(&db, "g", &id, None).await.is_ok(), "Try again is offered");
    }

    /// The app closed after an item was settled and before its card was written: merged, and no card, for good.
    #[tokio::test]
    async fn an_item_is_settled_with_its_card_or_not_at_all() {
        let (db, id) = at_work(2_000_000).await;
        let it = item(&db, &id).await.unwrap();
        sqlx::query("CREATE TRIGGER closed BEFORE INSERT ON goal_cards BEGIN SELECT RAISE(ABORT, 'closed'); END").execute(&db).await.unwrap();
        assert!(settle(&db, &it, "merged", "1 file", ("item", "Done", "hi", None)).await.is_err() && give_up(&db, &id, "why").await.is_err());
        assert_eq!(item(&db, &id).await.unwrap().status, "working", "so the next start takes it in again");
        sqlx::query("DROP TRIGGER closed").execute(&db).await.unwrap();
        assert!(settle(&db, &it, "merged", "1 file", ("item", "Done", "hi", None)).await.unwrap());
        assert!(!settle(&db, &it, "merged", "1 file", ("item", "Done", "hi", None)).await.unwrap(), "once");
        let (now, cards) = (item(&db, &id).await.unwrap(), cards(&db, "g").await.unwrap());
        assert_eq!((now.status.as_str(), now.cost_micros, cards.len(), cards[0].title.as_str()), ("merged", Some(2_000_000), 1, "Done: A"));
    }

    /// Closed before the worktree was seen to: the next start does it, and work it can't commit is told on the card, once.
    #[tokio::test]
    async fn work_left_in_a_settled_items_folder_is_told_on_its_card() {
        let (db, id) = at_work(0).await;
        let (base, repo, root) = item_tree("told");
        let dir = root.join("item-1");
        sqlx::query("UPDATE goal_items SET branch = 'item', work_dir = ?1").bind(dir.to_string_lossy().as_ref()).execute(&db).await.unwrap();
        let it = item(&db, &id).await.unwrap();
        settle(&db, &it, "merged", "1 file", ("item", "Done", "hi", None)).await.unwrap();
        std::fs::write(dir.join("new.txt"), "new").unwrap();
        sh(&dir, "git checkout -q --detach");
        for _ in 0..2 { tidy_item(&db, &repo, &it).await; }
        assert_eq!(cards(&db, "g").await.unwrap()[0].body, format!("hi\n\nSome of its work couldn't be committed; it is left in {}.", dir.display()));
        sh(&dir, "git checkout -q item");
        tidy_item(&db, &repo, &it).await;
        assert!(!dir.exists() && out(&repo, &["show", "item:new.txt"]) == "new");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[tokio::test]
    async fn worker_turns_are_timed_and_the_end_is_snapshotted() {
        let db = db_with_item().await;
        let id: String = sqlx::query_scalar("SELECT id FROM goal_items").fetch_one(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('w', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("UPDATE goal_items SET chat_id = 'w' WHERE id = ?1").bind(&id).execute(&db).await.unwrap();
        begin_turn(&db, &id).await;
        let first = item(&db, &id).await.unwrap().started_at.expect("start set");
        add_active(&db, &id, 1500).await;
        begin_turn(&db, &id).await;
        add_active(&db, &id, 500).await;
        let it = item(&db, &id).await.unwrap();
        assert_eq!(it.started_at, Some(first), "the first turn's start stays");
        assert_eq!((it.active_ms, it.model_used.as_deref(), it.backfilled), (2000, Some("gm"), false));
        sqlx::query("INSERT INTO chat_usage (chat_id, input_tokens, output_tokens, reported_cost_micros, updated_at) VALUES ('w', 100, 20, 2500000, 0)").execute(&db).await.unwrap();
        snapshot(&db, &id, chat_spend(&db, "w").await).await;
        sqlx::query("DELETE FROM chat_usage").execute(&db).await.unwrap();
        let it = item(&db, &id).await.unwrap();
        assert_eq!((it.cost_micros, it.tokens), (Some(2_500_000), Some(120)), "kept after the usage is gone");
    }

    #[tokio::test]
    async fn a_restart_settles_the_time_the_cut_off_turn_ran() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        assert_eq!(lost_ms(&db, "w").await, 0);
        for (kind, at) in [("turn_start", 1000), ("tool", 4500)] {
            sqlx::query("INSERT INTO session_events (id, chat_id, kind, label, created_at) VALUES (?1, 'w', ?2, '', ?3)").bind(kind).bind(kind).bind(at).execute(&db).await.unwrap();
        }
        assert_eq!(lost_ms(&db, "w").await, 3500);
    }

    #[tokio::test]
    async fn old_finished_items_are_backfilled_once() {
        let db = db_with_item().await;
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('w', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m', 'w', 'user', '[]', 1000)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chat_usage (chat_id, input_tokens, output_tokens, reported_cost_micros, updated_at) VALUES ('w', 10, 5, 700000, 0)").execute(&db).await.unwrap();
        sqlx::query("UPDATE goal_items SET chat_id = 'w', status = 'merged', finished_at = 61000").execute(&db).await.unwrap();
        let sql = include_str!("../migrations/410_goal_learning.sql");
        let tail = &sql[sql.find("-- backfill").unwrap()..];
        sqlx::raw_sql(tail).execute(&db).await.unwrap();
        sqlx::raw_sql(tail).execute(&db).await.unwrap();
        let it = items(&db, "g").await.unwrap().remove(0);
        assert_eq!((it.started_at, it.active_ms, it.cost_micros, it.tokens, it.backfilled), (Some(1000), 60_000, Some(700_000), Some(15), true));
    }
}
