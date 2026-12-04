//! A compete run: armed by `/agents compete`, run by the lead's `compete`
//! call, held open until the lead picks.
//!
//! While a run is open the lead's file-writing tools are held back (as
//! `agent_gate` holds the spawn tools): the benchmark's teams failed because
//! the lead wrote the fix itself. The lead chooses how many candidates; no
//! cap beyond the session's spend limit, which counts every candidate (they
//! are its sub-agents), and Stop.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use tokio::sync::Mutex;

use super::{Copy, DiffStat, TestRun, Verdict};
use crate::commands::messages::{EngineCtx, InputPart, StreamSink};
use crate::commands::{new_id, now_ts};
use crate::error::{AppError, AppResult};
use crate::llm::types::{Tool, ToolFunction};

pub const TOOL: &str = "compete";

/// The lead's tools that change files, held back while a run is open.
pub const HELD: [&str; 5] = ["write", "edit", "move_file", "copy_file", "delete_file"];

/// A test command's time limit when the lead gives none.
const DEFAULT_TEST_SECS: u64 = 900;

/// What the lead sees of each candidate's reply.
const SUMMARY_CHARS: usize = 1500;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Diagnosis {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub hypothesis: String,
    #[serde(default, rename = "where")]
    pub place: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub k: usize,
    /// None: told to find a cause other than the listed ones.
    pub diagnosis: Option<Diagnosis>,
    pub subchat_id: String,
    pub copy: Option<Copy>,
    /// working | testing | done | failed | stopped
    pub status: String,
    pub tokens: i64,
    pub cost_usd: Option<f64>,
    pub tests: Option<Verdict>,
    pub test_tail: String,
    pub repro_command: Option<String>,
    pub repro_files: Vec<String>,
    pub cross_passed: usize,
    pub own_repro: bool,
    pub diff_stat: DiffStat,
    pub diff: String,
    pub summary: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub id: String,
    pub chat_id: String,
    pub turn_id: Option<String>,
    pub status: String,
    pub task: String,
    pub test_command: Option<String>,
    pub n: Option<i64>,
    pub project_dir: Option<String>,
    pub root: Option<String>,
    pub baseline: Option<TestRun>,
    pub candidates: Vec<Candidate>,
    pub ranking: Vec<usize>,
    pub winner: Option<i64>,
    pub reason: Option<String>,
    pub tokens: i64,
    pub cost_usd: Option<f64>,
    pub error: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: String,
    chat_id: String,
    turn_id: Option<String>,
    status: String,
    task: String,
    test_command: Option<String>,
    n: Option<i64>,
    project_dir: Option<String>,
    root: Option<String>,
    baseline: Option<String>,
    candidates: String,
    ranking: Option<String>,
    winner: Option<i64>,
    reason: Option<String>,
    tokens: i64,
    cost_usd: Option<f64>,
    error: Option<String>,
    created_at: i64,
    updated_at: i64,
}

const COLUMNS: &str = "id, chat_id, turn_id, status, task, test_command, n, project_dir, root, baseline, candidates, \
                       ranking, winner, reason, tokens, cost_usd, error, created_at, updated_at";

fn from_row(r: Row) -> Run {
    Run {
        id: r.id,
        chat_id: r.chat_id,
        turn_id: r.turn_id,
        status: r.status,
        task: r.task,
        test_command: r.test_command,
        n: r.n,
        project_dir: r.project_dir,
        root: r.root,
        baseline: r.baseline.and_then(|b| serde_json::from_str(&b).ok()),
        candidates: serde_json::from_str(&r.candidates).unwrap_or_default(),
        ranking: r.ranking.and_then(|b| serde_json::from_str(&b).ok()).unwrap_or_default(),
        winner: r.winner,
        reason: r.reason,
        tokens: r.tokens,
        cost_usd: r.cost_usd,
        error: r.error,
        created_at: r.created_at,
        updated_at: r.updated_at,
    }
}

pub async fn get(db: &SqlitePool, id: &str) -> AppResult<Run> {
    let row: Option<Row> = sqlx::query_as(&format!("SELECT {COLUMNS} FROM compete_runs WHERE id = ?1"))
        .bind(id)
        .fetch_optional(db)
        .await?;
    row.map(from_row).ok_or_else(|| AppError::NotFound(format!("compete run {id}")))
}

/// A chat's runs, newest first.
pub async fn list(db: &SqlitePool, chat_id: &str) -> AppResult<Vec<Run>> {
    let rows: Vec<Row> =
        sqlx::query_as(&format!("SELECT {COLUMNS} FROM compete_runs WHERE chat_id = ?1 ORDER BY created_at DESC, rowid DESC"))
            .bind(chat_id)
            .fetch_all(db)
            .await?;
    Ok(rows.into_iter().map(from_row).collect())
}

/// The chat's open run: armed, running, or ranked and waiting for a pick.
pub async fn open(db: &SqlitePool, chat_id: &str) -> Option<Run> {
    let id: Option<String> = sqlx::query_scalar(
        "SELECT id FROM compete_runs WHERE chat_id = ?1 AND status IN ('armed', 'running', 'ranked')
         ORDER BY created_at DESC, rowid DESC LIMIT 1",
    )
    .bind(chat_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten();
    get(db, &id?).await.ok()
}

/// `/agents compete <task>`: the task, with the words taken out. `None`
/// without them. A bare `/agents` is left for `agent_gate::take_command`.
pub fn take_command(text: &mut String) -> bool {
    let Some(rest) = crate::research::take_word(text, "/agents") else { return false };
    let (first, task) = rest.split_once(char::is_whitespace).unwrap_or((rest.as_str(), ""));
    if !first.eq_ignore_ascii_case("compete") {
        return false;
    }
    if !task.trim().is_empty() {
        *text = task.trim().to_string();
    }
    true
}

/// Arm a run for the chat's next turn. An earlier run still open is stopped:
/// one run at a time.
pub async fn arm(db: &SqlitePool, chat_id: &str, task: &str) -> AppResult<Run> {
    if let Some(old) = open(db, chat_id).await {
        stop(db, &old.id).await?;
    }
    let id = new_id();
    let now = now_ts();
    sqlx::query("INSERT INTO compete_runs (id, chat_id, status, task, created_at, updated_at) VALUES (?1, ?2, 'armed', ?3, ?4, ?4)")
        .bind(&id)
        .bind(chat_id)
        .bind(task)
        .bind(now)
        .execute(db)
        .await?;
    get(db, &id).await
}

/// The lead turn about to run takes the chat's armed run.
pub async fn begin(db: &SqlitePool, chat_id: &str, turn_id: &str) {
    let _ = sqlx::query("UPDATE compete_runs SET turn_id = ?2, updated_at = ?3 WHERE chat_id = ?1 AND status = 'armed' AND turn_id IS NULL")
        .bind(chat_id)
        .bind(turn_id)
        .bind(now_ts())
        .execute(db)
        .await;
}

/// The lead turn ended. A run it armed but never started ends with it (or the
/// chat's edits would stay held); one still running was cut off by Stop. A
/// ranked run stays open for the pick.
pub async fn end_turn(db: &SqlitePool, turn_id: &str) {
    let ids: Vec<String> =
        sqlx::query_scalar("SELECT id FROM compete_runs WHERE turn_id = ?1 AND status IN ('armed', 'running')")
            .bind(turn_id)
            .fetch_all(db)
            .await
            .unwrap_or_default();
    for id in ids {
        let _ = stop(db, &id).await;
    }
}

/// Stop a run: it ends, and its copies go. Its candidates' diffs stay.
pub async fn stop(db: &SqlitePool, id: &str) -> AppResult<Run> {
    let run = get(db, id).await?;
    if matches!(run.status.as_str(), "armed" | "running" | "ranked") {
        sqlx::query("UPDATE compete_runs SET status = 'stopped', updated_at = ?2 WHERE id = ?1")
            .bind(id)
            .bind(now_ts())
            .execute(db)
            .await?;
        discard_copies(&run).await;
    }
    get(db, id).await
}

/// Copies no open run owns: a run whose chat was deleted, or one a quit cut off.
async fn sweep_orphans(db: &SqlitePool, all: &Path) {
    let Ok(entries) = std::fs::read_dir(all) else { return };
    for e in entries.flatten() {
        let id = e.file_name().to_string_lossy().into_owned();
        let open: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM compete_runs WHERE id = ?1 AND status IN ('armed', 'running', 'ranked'))")
            .bind(&id)
            .fetch_one(db)
            .await
            .unwrap_or(true);
        if open {
            continue;
        }
        match get(db, &id).await {
            Ok(run) => discard_copies(&run).await,
            // Its row went with its chat: the copies' worktrees, if any, are pruned from their repository on its next run.
            Err(_) => {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
}

async fn discard_copies(run: &Run) {
    for c in run.candidates.iter().filter_map(|c| c.copy.as_ref()) {
        super::remove(c).await;
    }
    if let Some(root) = &run.root {
        // The baseline's copy, and anything a crash left.
        if let Ok(entries) = std::fs::read_dir(root) {
            for e in entries.flatten() {
                if let Some(dir) = e.path().to_str() {
                    if let Some(p) = &run.project_dir {
                        let _ = tokio::process::Command::new("git").args(["-C", p, "worktree", "remove", "--force", dir]).output().await;
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(root);
        if let Some(p) = &run.project_dir {
            let _ = tokio::process::Command::new("git").args(["-C", p, "worktree", "prune"]).output().await;
        }
    }
}

/// The lead's tools while a run is open: the writing ones held back, and
/// `compete` offered while the run waits for it.
pub async fn apply(db: &SqlitePool, chat_id: &str, tools: &mut Vec<Tool>) {
    let Some(run) = open(db, chat_id).await else { return };
    tools.retain(|t| !HELD.contains(&t.function.name.as_str()));
    if run.status == "armed" {
        tools.push(definition());
    }
}

/// Why a held tool was not run, when a run holds it.
pub async fn refusal(db: &SqlitePool, chat_id: &str, name: &str) -> Option<String> {
    if !HELD.contains(&name) {
        return None;
    }
    let run = open(db, chat_id).await?;
    let next = if run.status == "armed" { "Call `compete` with your diagnoses" } else { "Wait for the run and pick a candidate" };
    Some(json!({
        "error": format!("`{name}` is held while a compete run is open: the candidates write the fix, in their own copies. {next}."),
        "error_kind": "not_offered",
    }).to_string())
}

pub fn definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: TOOL.into(),
            description: "Hand the fix to candidates that each work alone, in their own copy of the project, then \
                get back a comparison ranked by tests. Read the issue and the code first, then give one diagnosis \
                per candidate: each a different root cause or place. Every candidate writes a failing repro test \
                first, then its fix. The app runs `test_command` in every copy and in an untouched one (the \
                baseline), runs each candidate's repro test against every other copy, and ranks them: no new \
                failures, then the most repro tests passed, then the smaller change. You choose how many \
                candidates; `n` above the number of diagnoses adds candidates that look for a cause you didn't \
                list. Your own file-writing tools are held until you pick."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "diagnoses": {
                        "type": "array",
                        "minItems": 1,
                        "items": {
                            "type": "object",
                            "properties": {
                                "title": { "type": "string", "description": "A few words naming the cause." },
                                "hypothesis": { "type": "string", "description": "What is wrong, and why it gives the issue's behaviour." },
                                "where": { "type": "string", "description": "The files or functions to look at." }
                            },
                            "required": ["title", "hypothesis"]
                        }
                    },
                    "test_command": {
                        "type": "string",
                        "description": "The shell command, run from the project root, whose tests the fix must keep passing (and make pass), e.g. `python -m pytest tests/test_x.py`."
                    },
                    "n": { "type": "integer", "description": "How many candidates, when more than the diagnoses." },
                    "test_timeout_secs": { "type": "integer", "description": "The test command's time limit. Default 900." }
                },
                "required": ["diagnoses", "test_command"]
            }),
        },
    }
}

fn diagnoses(args: &Value) -> Vec<Diagnosis> {
    args.get("diagnoses")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|d| match d {
                    Value::String(s) => Some(Diagnosis { title: s.clone(), ..Default::default() }),
                    o => serde_json::from_value::<Diagnosis>(o.clone()).ok(),
                })
                .filter(|d| !d.title.trim().is_empty() || !d.hypothesis.trim().is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// The brief a candidate works to: its system prompt.
fn brief(run: &Run, k: usize, n: usize, own: Option<&Diagnosis>, all: &[Diagnosis], dir: &Path, test_command: &str) -> String {
    let lead = match own {
        Some(d) => format!(
            "Your diagnosis: {}. {}{}",
            d.title.trim(),
            d.hypothesis.trim(),
            if d.place.trim().is_empty() { String::new() } else { format!(" (look at: {})", d.place.trim()) }
        ),
        None => format!(
            "Find a root cause other than these, which other candidates are working on:\n{}",
            all.iter().map(|d| format!("- {}: {}", d.title.trim(), d.hypothesis.trim())).collect::<Vec<_>>().join("\n")
        ),
    };
    format!(
        "You are candidate {k} of {n} in a compete run: each candidate fixes the same issue alone, in its own copy \
         of the project, and the app's tests choose between them. No candidate sees another's work.\n\n\
         The issue:\n{task}\n\n{lead}\n\n\
         Your copy of the project is {dir}; work only there. Do this:\n\
         1. Write a test that reproduces the issue, and run it to see it fail.\n\
         2. Fix the code so it passes. If your diagnosis turns out wrong, say so and fix the real cause.\n\
         3. Run the test command, `{test_command}`. An existing test your change makes fail is a regression: fix \
         it, unless the issue asks for that change in behaviour.\n\
         Don't commit. End your reply with the cause and the fix in a few lines, then one last line:\n\
         Repro: <the shell command, run from the project root, that runs only your repro test>",
        task = run.task.trim(),
        dir = dir.display(),
    )
}

/// The `Repro:` line a candidate ended its reply with.
pub fn repro_line(reply: &str) -> Option<String> {
    reply
        .lines()
        .rev()
        .find_map(|l| l.trim().trim_start_matches(['*', '-', ' ']).strip_prefix("Repro:").map(str::trim))
        .map(|c| c.trim_matches(['`', '*', ' ']).to_string())
        .filter(|c| !c.is_empty())
}

/// The test files in a patch: new or changed files with "test" in their path.
pub fn test_files(stat: &DiffStat) -> Vec<String> {
    stat.files.iter().filter(|f| f.to_ascii_lowercase().contains("test")).cloned().collect()
}

async fn save(db: &SqlitePool, id: &str, cands: &[Candidate]) {
    let _ = sqlx::query("UPDATE compete_runs SET candidates = ?2, updated_at = ?3 WHERE id = ?1")
        .bind(id)
        .bind(serde_json::to_string(cands).unwrap_or_else(|_| "[]".into()))
        .bind(now_ts())
        .execute(db)
        .await;
}

/// What a chat has cost: tokens, and dollars where the provider says.
async fn usage_of(db: &SqlitePool, chat_id: &str) -> (i64, Option<f64>) {
    sqlx::query_as::<_, (i64, Option<i64>)>(
        "SELECT input_tokens + output_tokens, reported_cost_micros FROM chat_usage WHERE chat_id = ?1",
    )
    .bind(chat_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
    .map_or((0, None), |(t, c)| (t, c.map(|m| m as f64 / 1e6)))
}

fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        return s.to_string();
    }
    format!("{}…", s.chars().take(max).collect::<String>())
}

fn refuse(why: &str) -> AppResult<String> {
    Ok(json!({ "error": why }).to_string())
}

/// Serve the lead's `compete` call.
pub async fn run_tool(args: &Value, ctx: &EngineCtx, sink: &StreamSink, caller_zone_id: Option<&str>, chat_id: &str) -> AppResult<String> {
    let db = &ctx.db;
    let Some(run) = open(db, chat_id).await.filter(|r| r.status == "armed") else {
        return refuse("No compete run is armed in this chat. The user starts one with /agents compete.");
    };
    let ds = diagnoses(args);
    let test_command = args.get("test_command").and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
    // shortcut: no test command is refused, not handed to the LLM Verifier (design, step 5); add that path if leads often lack one.
    if test_command.is_empty() {
        return refuse("Give `test_command`: the tests are what choose between the candidates.");
    }
    let n = (args.get("n").and_then(Value::as_u64).unwrap_or(0) as usize).max(ds.len());
    if n < 2 {
        return refuse("A compete run needs at least 2 candidates: give 2 or more diagnoses, or set `n`.");
    }
    let limit = Duration::from_secs(args.get("test_timeout_secs").and_then(Value::as_u64).unwrap_or(DEFAULT_TEST_SECS).max(10));
    let Some(project) = crate::commands::messages::resolve_working_dir(db, chat_id).await?.filter(|d| Path::new(d).is_dir()) else {
        return refuse("This chat has no project folder to copy. Open the chat on a folder or project first.");
    };
    let all = crate::util::data_dir(sink.app()).map_err(|e| AppError::Other(e.to_string()))?.join("compete");
    sweep_orphans(db, &all).await;
    let root = all.join(&run.id);
    sqlx::query("UPDATE compete_runs SET status = 'running', test_command = ?2, n = ?3, project_dir = ?4, root = ?5, updated_at = ?6 WHERE id = ?1")
        .bind(&run.id)
        .bind(&test_command)
        .bind(n as i64)
        .bind(&project)
        .bind(root.to_string_lossy().as_ref())
        .bind(now_ts())
        .execute(db)
        .await?;
    match compete(ctx, sink, caller_zone_id, &run, &ds, n, &test_command, Path::new(&project), &root, limit).await {
        Ok(out) => Ok(out),
        Err(e) => {
            let _ = sqlx::query("UPDATE compete_runs SET status = 'failed', error = ?2, updated_at = ?3 WHERE id = ?1")
                .bind(&run.id)
                .bind(e.to_string())
                .bind(now_ts())
                .execute(db)
                .await;
            if let Ok(r) = get(db, &run.id).await {
                discard_copies(&r).await;
            }
            refuse(&format!("The compete run failed: {e}. Fix it yourself, or ask the user to start another."))
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn compete(
    ctx: &EngineCtx,
    sink: &StreamSink,
    caller_zone_id: Option<&str>,
    run: &Run,
    ds: &[Diagnosis],
    n: usize,
    test_command: &str,
    project: &Path,
    root: &Path,
    limit: Duration,
) -> AppResult<String> {
    let db = &ctx.db;
    // One at a time: worktrees of one repository lock it while they're added.
    let base = super::isolate(project, &root.join("base")).await?;
    let mut copies = Vec::new();
    for k in 1..=n {
        copies.push(super::isolate(project, &root.join(k.to_string())).await?);
    }

    // The candidates' sub-chats: one-off specs on the lead's zone, each in its copy.
    let (zone, _) = crate::commands::messages::effective_zone_and_provider(db, &run.chat_id).await?;
    let tools: Vec<String> = serde_json::from_str::<Vec<String>>(&zone.tools_enabled)
        .unwrap_or_default()
        .into_iter()
        .filter(|t| !matches!(t.as_str(), "subchat" | "teamwork"))
        .collect();
    let (chat_zone, project_id): (Option<String>, Option<String>) =
        sqlx::query_as("SELECT zone_id, project_id FROM chats WHERE id = ?1").bind(&run.chat_id).fetch_one(db).await?;
    let owner = match caller_zone_id.map(String::from).or(chat_zone.clone()) {
        Some(z) => z,
        None => sqlx::query_scalar("SELECT id FROM zones ORDER BY created_at LIMIT 1")
            .fetch_optional(db)
            .await?
            .ok_or_else(|| AppError::Invalid("there is no zone to run the candidates on".into()))?,
    };
    let mut cands = Vec::new();
    for (i, copy) in copies.into_iter().enumerate() {
        let k = i + 1;
        let own = ds.get(i);
        let title = own.map_or_else(|| "another cause".to_string(), |d| clip(&d.title, 40));
        let spec = json!({
            "name": format!("Candidate {k}: {title}"),
            "instructions": brief(run, k, n, own, ds, &copy.dir, test_command),
            "tools": tools,
        });
        let sub = new_id();
        let now = now_ts();
        sqlx::query(
            "INSERT INTO chats (id, title, zone_id, project_id, parent_chat_id, initiated_by_zone_id, created_at, updated_at, agent_spec, work_dir)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8, ?9)",
        )
        .bind(&sub)
        .bind(format!("↳ Candidate {k}: {title}"))
        .bind(chat_zone.as_deref().unwrap_or(&owner))
        .bind(&project_id)
        .bind(&run.chat_id)
        .bind(&owner)
        .bind(now)
        .bind(spec.to_string())
        .bind(copy.dir.to_string_lossy().as_ref())
        .execute(db)
        .await?;
        cands.push(Candidate { k, diagnosis: own.cloned(), subchat_id: sub, copy: Some(copy), status: "working".into(), ..Default::default() });
    }
    save(db, &run.id, &cands).await;
    sink.notify_chats_changed();

    // Every candidate at once, and the baseline beside them.
    let state = Arc::new(Mutex::new(cands.clone()));
    let jobs = cands.iter().map(|c| {
        let state = state.clone();
        let (sub, copy, k, task) = (c.subchat_id.clone(), c.copy.clone().expect("made above"), c.k, run.task.clone());
        async move {
            let parts = vec![InputPart::Text { text: format!("Fix this issue in your copy of the project:\n\n{task}") }];
            let turn = crate::tools::subchat::run_turn_boxed(ctx, sink, &sub, parts).await;
            set(db, &run.id, &state, k, |c| c.status = "testing".into()).await;
            let diff = super::diff(&copy).await.unwrap_or_default();
            let tests = super::run_tests(&copy.dir, test_command, limit).await;
            let reply = crate::tools::subchat::last_response(db, &sub).await.unwrap_or_default();
            let (tokens, cost) = usage_of(db, &sub).await;
            set(db, &run.id, &state, k, |c| {
                c.diff_stat = super::diff_stat(&diff);
                c.repro_files = test_files(&c.diff_stat);
                c.diff = diff;
                c.repro_command = repro_line(&reply);
                c.summary = clip(&reply, SUMMARY_CHARS);
                c.test_tail = tests.tail.clone();
                c.tokens = tokens;
                c.cost_usd = cost;
                c.status = if turn.is_ok() { "done".into() } else { "failed".into() };
                c.error = turn.err().map(|e| e.to_string());
            })
            .await;
            tests
        }
    });
    let baseline = async { super::run_tests(&base.dir, test_command, limit).await };
    let (runs, baseline) = tokio::join!(futures_util::future::join_all(jobs), baseline);
    super::remove(&base).await;
    let mut cands = state.lock().await.clone();
    for (c, r) in cands.iter_mut().zip(&runs) {
        c.tests = Some(super::verdict(&baseline, r));
    }

    // Each candidate's repro test against every copy, one copy's checks in turn.
    let repros: Vec<(usize, String, String)> = cands
        .iter()
        .filter_map(|c| Some((c.k, super::only_files(&c.diff, &c.repro_files), c.repro_command.clone()?)))
        .filter(|(_, patch, _)| !patch.trim().is_empty())
        .collect();
    let checks = cands.iter().map(|c| {
        let repros = &repros;
        async move {
            let mut passed = Vec::new();
            for (j, patch, cmd) in repros {
                if super::cross_check(c.copy.as_ref()?, patch, cmd, limit).await.unwrap_or(false) {
                    passed.push(*j);
                }
            }
            Some(passed)
        }
    });
    let passed = futures_util::future::join_all(checks).await;
    for (c, p) in cands.iter_mut().zip(passed) {
        let p = p.unwrap_or_default();
        c.own_repro = p.contains(&c.k);
        c.cross_passed = p.iter().filter(|j| **j != c.k).count();
    }

    let scores: Vec<super::Score> = cands
        .iter()
        .map(|c| super::Score {
            regressions: c.tests.as_ref().map_or(0, |t| t.regressions.len()),
            cross_passed: c.cross_passed,
            own_repro_passed: c.own_repro,
            diff_lines: c.diff_stat.added + c.diff_stat.removed,
            empty: c.diff.trim().is_empty(),
        })
        .collect();
    let ranking: Vec<usize> = super::rank(&scores).into_iter().map(|i| cands[i].k).collect();
    let tokens: i64 = cands.iter().map(|c| c.tokens).sum();
    let cost: Option<f64> = cands.iter().filter_map(|c| c.cost_usd).reduce(|a, b| a + b);
    save(db, &run.id, &cands).await;
    sqlx::query("UPDATE compete_runs SET status = 'ranked', baseline = ?2, ranking = ?3, tokens = ?4, cost_usd = ?5, updated_at = ?6 WHERE id = ?1")
        .bind(&run.id)
        .bind(serde_json::to_string(&baseline)?)
        .bind(serde_json::to_string(&ranking)?)
        .bind(tokens)
        .bind(cost)
        .bind(now_ts())
        .execute(db)
        .await?;
    Ok(report(&get(db, &run.id).await?))
}

async fn set(db: &SqlitePool, id: &str, state: &Mutex<Vec<Candidate>>, k: usize, f: impl FnOnce(&mut Candidate)) {
    let mut all = state.lock().await;
    if let Some(c) = all.iter_mut().find(|c| c.k == k) {
        f(c);
    }
    save(db, id, &all).await;
}

/// The lead's view of a ranked run: the tool's result.
pub fn report(run: &Run) -> String {
    let baseline = run.baseline.as_ref();
    let candidates: Vec<Value> = run
        .ranking
        .iter()
        .filter_map(|k| run.candidates.iter().find(|c| c.k == *k))
        .map(|c| {
            json!({
                "candidate": c.k,
                "diagnosis": c.diagnosis.as_ref().map_or("(found its own)".to_string(), |d| d.title.clone()),
                "status": c.status,
                "changed": c.diff_stat,
                "regressions": c.tests.as_ref().map(|t| &t.regressions),
                "fixed": c.tests.as_ref().map(|t| &t.fixed),
                "testsPass": c.tests.as_ref().map(|t| t.passed),
                "ownReproPasses": c.own_repro,
                "othersReprosPassed": c.cross_passed,
                "tokens": c.tokens,
                "costUsd": c.cost_usd,
                "summary": c.summary,
            })
        })
        .collect();
    json!({
        "run": run.id,
        "candidates": run.n,
        "baselineFailing": baseline.map(|b| &b.failing),
        "ranked": candidates,
        "recommended": run.ranking.first(),
        "next": "Read the diffs that matter (read_subchat on a candidate, or its copy), then pick one. Best first above.",
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&pool).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('lead','t',0,0)").execute(&pool).await.unwrap();
        pool
    }

    fn tool(name: &str) -> Tool {
        Tool { tool_type: "function".into(), function: ToolFunction { name: name.into(), description: String::new(), parameters: json!({}) } }
    }

    #[test]
    fn agents_compete_arms_and_leaves_the_task() {
        let mut t = "/agents compete fix the off-by-one in calc".to_string();
        assert!(take_command(&mut t));
        assert_eq!(t, "fix the off-by-one in calc");
        let mut plain = "/agents look at this".to_string();
        assert!(!take_command(&mut plain), "a bare /agents is agent_gate's");
        assert_eq!(plain, "/agents look at this");
        let mut word = "we compete with /agents".to_string();
        assert!(!take_command(&mut word));
    }

    #[tokio::test]
    async fn an_open_run_holds_the_leads_writing_tools_and_offers_compete_until_it_starts() {
        let db = pool().await;
        let names = |ts: &[Tool]| ts.iter().map(|t| t.function.name.clone()).collect::<Vec<_>>();
        let mut tools: Vec<Tool> = ["read", "edit", "write", "bash", "delete_file"].map(tool).into();
        apply(&db, "lead", &mut tools).await;
        assert_eq!(names(&tools), ["read", "edit", "write", "bash", "delete_file"], "no run, nothing changes");

        let run = arm(&db, "lead", "fix it").await.unwrap();
        apply(&db, "lead", &mut tools).await;
        assert_eq!(names(&tools), ["read", "bash", "compete"]);
        assert!(refusal(&db, "lead", "edit").await.unwrap().contains("Call `compete`"));
        assert!(refusal(&db, "lead", "read").await.is_none());

        // Running: held, and compete no longer offered.
        sqlx::query("UPDATE compete_runs SET status = 'ranked' WHERE id = ?1").bind(&run.id).execute(&db).await.unwrap();
        let mut tools: Vec<Tool> = ["read", "edit"].map(tool).into();
        apply(&db, "lead", &mut tools).await;
        assert_eq!(names(&tools), ["read"]);
        assert!(refusal(&db, "lead", "edit").await.unwrap().contains("pick"));

        stop(&db, &run.id).await.unwrap();
        let mut tools: Vec<Tool> = ["read", "edit"].map(tool).into();
        apply(&db, "lead", &mut tools).await;
        assert_eq!(names(&tools), ["read", "edit"], "a stopped run holds nothing");
    }

    #[tokio::test]
    async fn a_lead_turn_that_never_competes_ends_its_run_and_a_ranked_one_waits() {
        let db = pool().await;
        let a = arm(&db, "lead", "x").await.unwrap();
        begin(&db, "lead", "t1").await;
        end_turn(&db, "t1").await;
        assert_eq!(get(&db, &a.id).await.unwrap().status, "stopped");

        let b = arm(&db, "lead", "y").await.unwrap();
        begin(&db, "lead", "t2").await;
        sqlx::query("UPDATE compete_runs SET status = 'ranked' WHERE id = ?1").bind(&b.id).execute(&db).await.unwrap();
        end_turn(&db, "t2").await;
        assert_eq!(get(&db, &b.id).await.unwrap().status, "ranked", "waits for the pick");

        // Arming again replaces it.
        let c = arm(&db, "lead", "z").await.unwrap();
        assert_eq!(get(&db, &b.id).await.unwrap().status, "stopped");
        assert_eq!(list(&db, "lead").await.unwrap().iter().map(|r| r.id.clone()).collect::<Vec<_>>(), [c.id, b.id, a.id]);
    }

    #[test]
    fn the_repro_line_and_test_files_are_read_from_a_candidates_work() {
        assert_eq!(repro_line("Fixed it.\n\nRepro: `python -m pytest tests/test_add.py::test_two`\n").as_deref(), Some("python -m pytest tests/test_add.py::test_two"));
        assert_eq!(repro_line("**Repro:** `x`").as_deref(), Some("x"), "bold markers round the label");
        assert_eq!(repro_line("- Repro: go test ./calc -run TestAdd").as_deref(), Some("go test ./calc -run TestAdd"));
        assert!(repro_line("no line").is_none());
        let stat = DiffStat { files: vec!["calc.py".into(), "tests/test_add.py".into(), "Calc_TEST.go".into()], ..Default::default() };
        assert_eq!(test_files(&stat), ["tests/test_add.py", "Calc_TEST.go"]);
    }

    #[test]
    fn diagnoses_are_read_as_objects_or_titles() {
        let ds = diagnoses(&json!({ "diagnoses": [{ "title": "sign", "hypothesis": "minus", "where": "calc.py" }, "rounding", {}] }));
        assert_eq!(ds.len(), 2);
        assert_eq!(ds[0].place, "calc.py");
        assert_eq!(ds[1].title, "rounding");
    }

    #[test]
    fn the_brief_names_the_copy_the_test_command_and_for_an_extra_candidate_the_causes_taken() {
        let run = Run {
            id: "r".into(), chat_id: "c".into(), turn_id: None, status: "running".into(), task: "add() subtracts".into(),
            test_command: None, n: None, project_dir: None, root: None, baseline: None, candidates: vec![], ranking: vec![],
            winner: None, reason: None, tokens: 0, cost_usd: None, error: None, created_at: 0, updated_at: 0,
        };
        let ds = vec![Diagnosis { title: "sign".into(), hypothesis: "a - b".into(), place: "calc.py".into() }];
        let own = brief(&run, 1, 2, ds.first(), &ds, Path::new("/copies/1"), "pytest");
        assert!(own.contains("candidate 1 of 2") && own.contains("/copies/1") && own.contains("`pytest`") && own.contains("look at: calc.py"));
        let extra = brief(&run, 2, 2, None, &ds, Path::new("/copies/2"), "pytest");
        assert!(extra.contains("other than these") && extra.contains("- sign: a - b"));
    }
}
