//! A compete run: armed by `/agents compete`, run by the lead's `compete`
//! call, held open until the lead picks.
//!
//! While a run is open the lead's file-writing tools are held back (as
//! `agent_gate` holds the spawn tools): the benchmark's teams failed because
//! the lead wrote the fix itself. The lead chooses how many candidates, up to
//! [`MAX_CANDIDATES`]; the session's spend limit counts every one of them (they
//! are its sub-agents), and Stop ends them.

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

/// The most candidates of one run: each is a copy of the project with a model and its tests at work, all at once.
const MAX_CANDIDATES: usize = 8;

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
    /// Where its time goes (BZ 6), for the strip and the lead's straggler report: when it
    /// started and ended its turn (ms), its tool calls so far, the latest one, and the most
    /// repeated one with its count once one repeats.
    #[serde(default)]
    pub started_at: i64,
    #[serde(default)]
    pub ended_at: Option<i64>,
    #[serde(default)]
    pub steps: usize,
    #[serde(default)]
    pub activity: String,
    #[serde(default)]
    pub repeated: Option<(String, usize)>,
    /// Its own test run passed as its turn ended (before the baseline is known).
    #[serde(default)]
    pub passed: Option<bool>,
    /// Stopped by the lead while the others went on: tested and ranked as it stands.
    #[serde(default)]
    pub stopped_by_lead: bool,
}

impl Candidate {
    /// Whether its own test passes; `None` when it wrote none (no test file, or no command to run it).
    fn own_test(&self) -> Option<bool> {
        (self.repro_command.is_some() && !self.repro_files.is_empty()).then_some(self.own_repro)
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub id: String,
    pub chat_id: String,
    pub turn_id: Option<String>,
    pub status: String,
    pub task: String,
    pub test_command: Option<String>,
    pub test_timeout_secs: Option<i64>,
    pub n: Option<i64>,
    pub project_dir: Option<String>,
    pub root: Option<String>,
    pub baseline: Option<TestRun>,
    pub candidates: Vec<Candidate>,
    pub ranking: Vec<usize>,
    pub winner: Option<i64>,
    pub reason: Option<String>,
    /// The final review of the winner, once it ran: `{findings, fixed}`.
    pub review: Option<Value>,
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
    test_timeout_secs: Option<i64>,
    n: Option<i64>,
    project_dir: Option<String>,
    root: Option<String>,
    baseline: Option<String>,
    candidates: String,
    ranking: Option<String>,
    winner: Option<i64>,
    reason: Option<String>,
    review: Option<String>,
    tokens: i64,
    cost_usd: Option<f64>,
    error: Option<String>,
    created_at: i64,
    updated_at: i64,
}

const COLUMNS: &str = "id, chat_id, turn_id, status, task, test_command, test_timeout_secs, n, project_dir, root, baseline, \
                       candidates, ranking, winner, reason, review, tokens, cost_usd, error, created_at, updated_at";

fn from_row(r: Row) -> Run {
    Run {
        id: r.id,
        chat_id: r.chat_id,
        turn_id: r.turn_id,
        status: r.status,
        task: r.task,
        test_command: r.test_command,
        test_timeout_secs: r.test_timeout_secs,
        n: r.n,
        project_dir: r.project_dir,
        root: r.root,
        baseline: r.baseline.and_then(|b| serde_json::from_str(&b).ok()),
        candidates: serde_json::from_str(&r.candidates).unwrap_or_default(),
        ranking: r.ranking.and_then(|b| serde_json::from_str(&b).ok()).unwrap_or_default(),
        winner: r.winner,
        reason: r.reason,
        review: r.review.and_then(|v| serde_json::from_str(&v).ok()),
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

/// What the window and the API see of a run: the candidates without their
/// diff text, which `GET /api/compete/:id/candidates/:k/diff` serves.
pub fn view(run: &Run) -> Value {
    let mut v = serde_json::to_value(run).unwrap_or(Value::Null);
    for c in v.get_mut("candidates").and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(o) = c.as_object_mut() {
            o.remove("diff");
        }
    }
    v
}

/// Tell the window a run moved, on the channel the turn reports on.
pub fn announce(app: &tauri::AppHandle, run: &Run) {
    use tauri::Emitter;
    let _ = app.emit("stream", json!({ "chatId": run.chat_id, "event": { "type": "compete", "run": view(run) } }));
}

async fn announce_id(app: &tauri::AppHandle, db: &SqlitePool, id: &str) {
    if let Ok(run) = get(db, id).await {
        announce(app, &run);
    }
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
pub async fn end_turn(db: &SqlitePool, turn_id: &str) -> Vec<Run> {
    let ids: Vec<String> =
        sqlx::query_scalar("SELECT id FROM compete_runs WHERE turn_id = ?1 AND status IN ('armed', 'running')")
            .bind(turn_id)
            .fetch_all(db)
            .await
            .unwrap_or_default();
    let mut out = Vec::new();
    for id in ids {
        out.extend(stop(db, &id).await.ok());
    }
    out
}

/// The lead's turn could not start: the armed run fails with the error.
pub async fn fail(db: &SqlitePool, chat_id: &str, error: &str) -> Option<Run> {
    let id: Option<String> = sqlx::query_scalar(
        "UPDATE compete_runs SET status = 'failed', error = ?2, updated_at = ?3
         WHERE chat_id = ?1 AND status IN ('armed', 'running') RETURNING id",
    )
    .bind(chat_id)
    .bind(error)
    .bind(now_ts())
    .fetch_optional(db)
    .await
    .ok()
    .flatten();
    get(db, &id?).await.ok()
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

async fn is(db: &SqlitePool, id: &str, status: &str) -> bool {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM compete_runs WHERE id = ?1 AND status = ?2)").bind(id).bind(status).fetch_one(db).await.unwrap_or(true)
}

/// Returns once the run is no longer `status`: stopped, or gone with its chat.
async fn left(db: &SqlitePool, id: &str, status: &str) {
    while is(db, id, status).await {
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// `work` for a run that is `status`; `None`, with the work dropped (and what it started stopped) or never begun, once the run has left it.
async fn while_it_is<T>(db: &SqlitePool, id: &str, status: &str, work: impl std::future::Future<Output = T>) -> Option<T> {
    if !is(db, id, status).await {
        return None;
    }
    tokio::select! {
        _ = left(db, id, status) => None,
        out = work => Some(out),
    }
}

/// A candidate's turn, for a run that is `status`: not begun once the run has left it, and stopped if it leaves it
/// meanwhile. It is waited for all the same, for what it spent.
async fn candidate_turn(ctx: &EngineCtx, sink: &StreamSink, run_id: &str, status: &str, sub: &str, text: String) -> AppResult<()> {
    if !is(&ctx.db, run_id, status).await {
        return Err(AppError::Other("the run was stopped".into()));
    }
    // Asked again until it ends: a Stop can come in the moment before the turn can be stopped.
    let stop = async {
        left(&ctx.db, run_id, status).await;
        loop {
            crate::commands::messages::cancel_chat(sink.app(), &ctx.active_streams, &ctx.tool_approvals, sub).await;
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    };
    tokio::select! {
        out = crate::tools::subchat::run_turn_boxed(ctx, sink, sub, vec![InputPart::Text { text }]) => out,
        () = stop => unreachable!("it only ends with the turn"),
    }
}

/// Held while a pick is applied: of two at once, the second finds the first applied, and not both changes go in.
static PICKING: Mutex<()> = Mutex::const_new(());

/// Stop from the window or the API: the run ends and candidates still at work are stopped.
pub async fn stop_by_user(app: &tauri::AppHandle, id: &str) -> AppResult<Run> {
    let st = tauri::Manager::state::<crate::state::AppState>(app);
    let run = stop(&st.db, id).await?;
    for c in &run.candidates {
        crate::commands::messages::cancel_chat(app, &st.active_streams, &st.tool_approvals, &c.subchat_id).await;
    }
    announce(app, &run);
    Ok(run)
}

/// A lead's compete chats (candidates and the reviewer: the sub-chats that worked in a copy),
/// deleted with it; they are disposable. Ordinary sub-agents have no `work_dir` and stay, and so do the user's own
/// branches, which no zone started. A branch of a candidate keeps the lock it was under, as with any deleted chat.
pub async fn delete_chats_of(db: &SqlitePool, lead: &str) -> Vec<String> {
    let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM chats WHERE parent_chat_id = ?1 AND work_dir IS NOT NULL AND initiated_by_zone_id IS NOT NULL")
        .bind(lead)
        .fetch_all(db)
        .await
        .unwrap_or_default();
    let mut gone = Vec::new();
    for id in ids {
        if crate::chat_lock::hand_down(db, &id).await.is_ok() && crate::commands::chats::delete_row(db, &id).await.unwrap_or(false) {
            gone.push(id);
        }
    }
    gone
}

/// At start: compete chats whose lead was deleted before `delete_chats_of` (the lead's
/// delete set their parent to null), found by the copy they worked in and their title.
pub async fn delete_orphaned_chats(db: &SqlitePool) -> Vec<String> {
    sqlx::query_scalar(
        "DELETE FROM chats WHERE parent_chat_id IS NULL AND work_dir IS NOT NULL
           AND (title LIKE '↳ Candidate %' OR title = '↳ Reviewer (compete)') AND title NOT LIKE '% (branch)' RETURNING id",
    )
    .fetch_all(db)
    .await
    .unwrap_or_default()
}

/// At start: a run the last close cut off has nothing working on it any more. It ends, so the chat's
/// file tools come back; a ranked one still waits for its pick. Its copies go with [`sweep_orphans`].
pub async fn end_cut_off(db: &SqlitePool) {
    let ids: Vec<String> = sqlx::query_scalar("UPDATE compete_runs SET status = 'stopped', updated_at = ?1 WHERE status IN ('armed', 'running') RETURNING id")
        .bind(now_ts())
        .fetch_all(db)
        .await
        .unwrap_or_default();
    for id in ids {
        let Ok(mut run) = get(db, &id).await else { continue };
        for c in &mut run.candidates {
            (c.tokens, c.cost_usd) = usage_of(db, &c.subchat_id).await;
        }
        save(db, &id, &run.candidates).await;
    }
}

/// Copies no open run owns: a run whose chat was deleted, or one a quit cut off.
pub async fn sweep_orphans(db: &SqlitePool, all: &Path) {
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
                        let _ = super::git(Path::new(p), &["worktree", "remove", "--force", dir]).await;
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(root);
        if let Some(p) = &run.project_dir {
            let _ = super::git(Path::new(p), &["worktree", "prune"]).await;
        }
    }
}

/// The lead's tools while a run is open: the writing ones held back, and
/// `compete` offered while the run waits for it.
pub async fn apply(db: &SqlitePool, chat_id: &str, tools: &mut Vec<Tool>) {
    let Some(run) = open(db, chat_id).await else { return };
    tools.retain(|t| !HELD.contains(&t.function.name.as_str()));
    match run.status.as_str() {
        "armed" => tools.push(definition()),
        "ranked" => tools.push(pick_definition()),
        "running" => tools.push(wait_definition()),
        _ => {}
    }
}

/// What the lead is told while its run is open. The shell is named because a
/// lead with no file tools reached for it (Claude Code, 4 Dec).
pub fn preamble(status: &str) -> Option<&'static str> {
    match status {
        "armed" => Some(
            "A compete run is armed for this task (the user asked for `/agents compete`). You do not write the fix. \
             Read the issue and the code, reproduce the bug if you can, then call `compete` with one diagnosis per \
             candidate and the test command. The candidates each fix it in their own copy of the project, and you \
             then pick one with `compete_pick`. Until then the file tools are held. Use the shell to reproduce the bug, \
             but don't change the project's files before calling `compete`: the copies are made from them, so a \
             change now (a shell command, a script) spoils the comparison.",
        ),
        "running" => Some(
            "The compete run's candidates are still working. Call `compete_wait` to wait for the ranking; with a \
             candidate, it can first message that candidate or stop it. Don't end your turn while they work: that \
             stops them. Don't change the project's files yourself.",
        ),
        "ranked" => Some(
            "The compete run is ranked and waits for your pick. Read the comparison, look at a candidate's copy if \
             you need to, then call `compete_pick`. Don't change the project's files yourself, with the file tools or \
             the shell: the picked candidate's change is applied for you.",
        ),
        _ => None,
    }
}

/// Why a held tool was not run, when a run holds it.
pub async fn refusal(db: &SqlitePool, chat_id: &str, name: &str) -> Option<String> {
    if !HELD.contains(&name) {
        return None;
    }
    let run = open(db, chat_id).await?;
    let next = match run.status.as_str() {
        "armed" => "Call `compete` with your diagnoses",
        "running" => "Wait for them with `compete_wait`",
        _ => "Pick a candidate with `compete_pick`",
    };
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
                candidates, 2 to 8; `n` above the number of diagnoses adds candidates that look for a cause you didn't \
                list. Your own file-writing tools are held until you pick."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "diagnoses": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": MAX_CANDIDATES,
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
                    "n": { "type": "integer", "maximum": MAX_CANDIDATES, "description": "How many candidates, when more than the diagnoses. At most 8." },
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
         it, unless the issue asks for that change in behaviour. Give each test run a timeout near what it should take \
         (a few test files: a minute or two): a change can make a test loop, and a loop runs until the timeout.\n\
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

/// The test files in a patch: new or changed files with "test" in their path, as more than a part of another word: a fix in
/// `latest.py` laid on another copy with the test would be judged there too.
pub fn test_files(stat: &DiffStat) -> Vec<String> {
    const OTHER: [&str; 7] = ["latest", "greatest", "fastest", "shortest", "contest", "attest", "protest"];
    stat.files.iter().filter(|f| OTHER.iter().fold(f.to_ascii_lowercase(), |f, w| f.replace(w, "")).contains("test")).cloned().collect()
}

/// The candidates and what they spent together, so a stopped run's header counts it too.
/// Once the run is stopped, a candidate still working or testing is stored as stopped.
async fn save(db: &SqlitePool, id: &str, cands: &[Candidate]) {
    let stopped = get(db, id).await.is_ok_and(|r| r.status == "stopped");
    let stored: Vec<Candidate> = cands
        .iter()
        .cloned()
        .map(|mut c| {
            if stopped && matches!(c.status.as_str(), "working" | "testing") {
                c.status = "stopped".into();
            }
            c
        })
        .collect();
    // Encrypted under a closed lock, they read as none: writing that back would lose them.
    let _ = sqlx::query(&format!("UPDATE compete_runs SET candidates = ?2, updated_at = ?3, tokens = ?4, cost_usd = ?5 WHERE id = ?1 AND NOT {}", crate::chat_lock::seal::sealed_sql("candidates")))
        .bind(id)
        .bind(serde_json::to_string(&stored).unwrap_or_else(|_| "[]".into()))
        .bind(now_ts())
        .bind(cands.iter().map(|c| c.tokens).sum::<i64>())
        .bind(cands.iter().filter_map(|c| c.cost_usd).reduce(|a, b| a + b))
        .execute(db)
        .await;
}

/// What a chat has cost: tokens, and dollars where the provider or a price says.
async fn usage_of(db: &SqlitePool, chat_id: &str) -> (i64, Option<f64>) {
    let c = crate::usage_history::cost_of(db, &[chat_id.to_string()]).await;
    (c.tokens, c.known().map(|_| c.usd()))
}

fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        return s.to_string();
    }
    format!("{}…", s.chars().take(max).collect::<String>())
}

/// How many candidates the call asks for, or why not that many.
fn count(args: &Value, diagnoses: usize) -> Result<usize, String> {
    match (args.get("n").and_then(Value::as_u64).unwrap_or(0) as usize).max(diagnoses) {
        0 | 1 => Err("A compete run needs at least 2 candidates: give 2 or more diagnoses, or set `n`.".into()),
        n if n > MAX_CANDIDATES => Err(format!("A compete run has at most {MAX_CANDIDATES} candidates, and this asks for {n}. Nothing was started. Call `compete` again with your {MAX_CANDIDATES} likeliest diagnoses or fewer.")),
        n => Ok(n),
    }
}

fn refuse(why: &str) -> AppResult<String> {
    Ok(json!({ "error": why }).to_string())
}

/// Serve the lead's `compete` call.
pub async fn run_tool(args: &Value, ctx: &EngineCtx, sink: &StreamSink, caller_zone_id: Option<&str>, chat_id: &str) -> AppResult<String> {
    let db = &ctx.db;
    let Some(mut run) = open(db, chat_id).await.filter(|r| r.status == "armed") else {
        return refuse("No compete run is armed in this chat. The user starts one with /agents compete.");
    };
    let ds = diagnoses(args);
    let test_command = args.get("test_command").and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
    // shortcut: no test command is refused, not handed to the LLM Verifier (design, step 5); add that path if leads often lack one.
    if test_command.is_empty() {
        return refuse("Give `test_command`: the tests are what choose between the candidates.");
    }
    let n = match count(args, ds.len()) {
        Ok(n) => n,
        Err(why) => return refuse(&why),
    };
    let limit = Duration::from_secs(args.get("test_timeout_secs").and_then(Value::as_u64).unwrap_or(DEFAULT_TEST_SECS).max(10));
    let Some(project) = crate::commands::messages::resolve_working_dir(db, chat_id).await?.filter(|d| Path::new(d).is_dir()) else {
        return refuse("This chat has no project folder to copy. Open the chat on a folder or project first.");
    };
    let all = crate::util::data_dir(sink.app()).map_err(|e| AppError::Other(e.to_string()))?.join("compete");
    sweep_orphans(db, &all).await;
    let root = all.join(&run.id);
    if let Some(why) = crate::goals::no_room(db, &root).await {
        return refuse(&format!("Not started: {why}, and each candidate needs its own copy of the project. Nothing was copied. Tell the user: they can free some space, or lower the floor in Settings, Chat, and then start the run again."));
    }
    sqlx::query("UPDATE compete_runs SET status = 'running', test_command = ?2, n = ?3, project_dir = ?4, root = ?5, updated_at = ?6, test_timeout_secs = ?7 WHERE id = ?1")
        .bind(&run.id)
        .bind(&test_command)
        .bind(n as i64)
        .bind(&project)
        .bind(root.to_string_lossy().as_ref())
        .bind(now_ts())
        .bind(limit.as_secs() as i64)
        .execute(db)
        .await?;
    (run.project_dir, run.root) = (Some(project.clone()), Some(root.to_string_lossy().into_owned()));
    announce_id(sink.app(), db, &run.id).await;
    // The run goes on by itself, so the lead can hear about stragglers while it does (BZ 6).
    let (tx, rx) = tokio::sync::watch::channel(None);
    forget_waiters(db).await;
    waiters().lock().unwrap().insert(run.id.clone(), rx);
    let (ctx, sink, zone, id) = (ctx.clone(), sink.clone(), caller_zone_id.map(String::from), run.id.clone());
    tokio::spawn(async move {
        let db = &ctx.db;
        let out = compete(&ctx, &sink, zone.as_deref(), &run, &ds, n, &test_command, Path::new(&project), &root, limit).await;
        let stopped = !get(db, &run.id).await.is_ok_and(|r| r.status != "stopped");
        let out = match out {
            // Stopped before it was ranked: what was measured is not a result, and a copy made or written to since the Stop goes too.
            _ if stopped => {
                discard_copies(&run).await;
                // Marked as a Stop, which the step summary shows as stopped, not failed.
                json!({
                    "error": "The compete run was stopped before it was ranked, so there is nothing to pick. Tell the user, and don't change the project's files.",
                    "error_kind": "stopped",
                })
                .to_string()
            }
            Ok(out) => out,
            Err(e) => {
                let _ = sqlx::query("UPDATE compete_runs SET status = 'failed', error = ?2, updated_at = ?3 WHERE id = ?1 AND status = 'running'")
                    .bind(&run.id)
                    .bind(e.to_string())
                    .bind(now_ts())
                    .execute(db)
                    .await;
                if let Ok(r) = get(db, &run.id).await {
                    discard_copies(&r).await;
                    announce(sink.app(), &r);
                }
                json!({ "error": format!("The compete run failed: {e}. Fix it yourself, or ask the user to start another.") }).to_string()
            }
        };
        let _ = tx.send(Some(out));
    });
    wait(db, &id).await
}

// ── Stragglers (BZ 6): the run goes on; the lead hears where the slow ones are ──

/// How often a candidate's activity is read while it works.
const TICK: Duration = Duration::from_secs(10);

type Waiter = tokio::sync::watch::Receiver<Option<String>>;

/// Each running run's result, once it has one.
fn waiters() -> &'static std::sync::Mutex<std::collections::HashMap<String, Waiter>> {
    static W: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Waiter>>> = std::sync::OnceLock::new();
    W.get_or_init(Default::default)
}

/// Drop the results nobody collected and nobody can any more: `compete_wait` reads only those of a running or ranked run.
async fn forget_waiters(db: &SqlitePool) {
    if let Ok(open) = sqlx::query_scalar::<_, String>("SELECT id FROM compete_runs WHERE status IN ('running', 'ranked')").fetch_all(db).await {
        waiters().lock().unwrap().retain(|id, _| open.contains(id));
    }
}

/// Seconds between straggler reports, from app setting `competeStragglerReportSecs`
/// (default 120; 0 waits for every candidate silently, as before 0.23.3).
async fn report_secs(db: &SqlitePool) -> u64 {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'").fetch_optional(db).await.ok().flatten();
    raw.and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("competeStragglerReportSecs").and_then(Value::as_u64))
        .unwrap_or(120)
}

/// Wait for the run's result, or, once a candidate has passed and others still work, for the
/// next straggler report, whichever comes first.
async fn wait(db: &SqlitePool, id: &str) -> AppResult<String> {
    let Some(mut rx) = waiters().lock().unwrap().get(id).cloned() else {
        return refuse("This compete run is not running.");
    };
    let every = report_secs(db).await;
    let start = std::time::Instant::now();
    loop {
        let done = rx.borrow().clone();
        if let Some(out) = done {
            waiters().lock().unwrap().remove(id);
            return Ok(out);
        }
        tokio::select! {
            r = rx.changed() => if r.is_err() && rx.borrow().is_none() {
                waiters().lock().unwrap().remove(id);
                return refuse("The compete run ended without a result.");
            },
            _ = tokio::time::sleep(Duration::from_secs(5)) => if every > 0 && start.elapsed().as_secs() >= every {
                if let Some(report) = stragglers(&get(db, id).await?) {
                    return Ok(report);
                }
            },
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Activity {
    pub steps: usize,
    /// The last few calls, oldest first, one line each.
    pub last: Vec<String>,
    /// The call made most often, when it was made more than twice.
    pub repeated: Option<(String, usize)>,
}

/// One line for a tool call: its name and the argument that says what it did.
fn call_line(name: &str, args: &str) -> String {
    let v: Value = serde_json::from_str(args).unwrap_or(Value::Null);
    let what = ["command", "path", "pattern", "query", "url"].iter().find_map(|k| v.get(*k).and_then(Value::as_str)).unwrap_or("");
    clip(&format!("{name} {}", what.split_whitespace().collect::<Vec<_>>().join(" ")), 120)
}

/// Where a candidate's turn has been, from its tool calls in order.
pub fn activity_of(calls: &[(String, String)]) -> Activity {
    let lines: Vec<String> = calls.iter().map(|(n, a)| call_line(n, a)).collect();
    let mut counts: std::collections::BTreeMap<&str, usize> = Default::default();
    for l in &lines {
        *counts.entry(l).or_default() += 1;
    }
    let repeated = counts.into_iter().filter(|(_, n)| *n > 2).max_by_key(|(_, n)| *n).map(|(l, n)| (l.to_string(), n));
    Activity { steps: lines.len(), last: lines[lines.len().saturating_sub(5)..].to_vec(), repeated }
}

async fn activity(db: &SqlitePool, chat_id: &str) -> Activity {
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT tool_calls FROM messages WHERE chat_id = ?1 AND tool_calls IS NOT NULL ORDER BY created_at, rowid",
    )
    .bind(chat_id)
    .fetch_all(db)
    .await
    .unwrap_or_default();
    let calls: Vec<(String, String)> = rows
        .iter()
        .filter_map(|r| serde_json::from_str::<Vec<Value>>(r).ok())
        .flatten()
        .map(|c| {
            let f = &c["function"];
            (f["name"].as_str().unwrap_or("").to_string(), f["arguments"].as_str().unwrap_or("").to_string())
        })
        .collect();
    activity_of(&calls)
}

/// The lead's report on the candidates still working once one has passed; None before then.
pub fn stragglers(run: &Run) -> Option<String> {
    let passed: Vec<usize> = run.candidates.iter().filter(|c| c.passed == Some(true)).map(|c| c.k).collect();
    let working: Vec<Value> = run
        .candidates
        .iter()
        .filter(|c| c.status == "working")
        .map(|c| {
            json!({
                "candidate": c.k,
                "diagnosis": c.diagnosis.as_ref().map_or("(finding its own)".to_string(), |d| d.title.clone()),
                "secs": (now_ts() - c.started_at) / 1000,
                "steps": c.steps,
                "latest": c.activity,
                "repeated": c.repeated.as_ref().map(|(l, n)| format!("{l} (×{n})")),
                "subchat": c.subchat_id,
            })
        })
        .collect();
    if run.status != "running" || passed.is_empty() || working.is_empty() {
        return None;
    }
    let done: Vec<Value> = run
        .candidates
        .iter()
        .filter(|c| c.status != "working")
        .map(|c| json!({ "candidate": c.k, "status": c.status, "testsPass": c.passed, "secs": (c.ended_at.unwrap_or_else(now_ts) - c.started_at) / 1000 }))
        .collect();
    Some(
        json!({
            "status": "running",
            "passed": passed,
            "finished": done,
            "stillWorking": working,
            "next": "Candidates above passed their tests; the ones still working are not cut off. Read where their \
                     time goes (read_subchat on one for more): real progress is worth waiting for, a loop (the same \
                     command again and again, a test that hangs) is not. Then call compete_wait: alone to keep \
                     waiting, with `candidate` and `message` to tell one what to fix (it reads it at its next step), \
                     or with `candidate` and `stop: true` to stop one, whose work so far is tested and ranked as it \
                     stands. The ranking comes back when every candidate is done.",
        })
        .to_string(),
    )
}

pub const WAIT: &str = "compete_wait";

/// Candidates the lead stopped, until their job records it (the run's candidates live in its job).
fn lead_stopped() -> &'static std::sync::Mutex<std::collections::HashSet<(String, usize)>> {
    static S: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<(String, usize)>>> = std::sync::OnceLock::new();
    S.get_or_init(Default::default)
}

pub fn wait_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: WAIT.into(),
            description: "While the compete run's candidates work: keep waiting for the ranking (or the next report \
                on the ones still working). First, optionally, send one candidate a message, or stop it."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "candidate": { "type": "integer", "description": "The candidate to message or stop." },
                    "message": { "type": "string", "description": "What to tell it, e.g. that its test loops and how to break out." },
                    "stop": { "type": "boolean", "description": "Stop this candidate; its work so far is tested and ranked." }
                }
            }),
        },
    }
}

/// Serve the lead's `compete_wait`: a message or a stop for one candidate, then the wait.
pub async fn wait_tool(args: &Value, ctx: &EngineCtx, sink: &StreamSink, chat_id: &str) -> AppResult<String> {
    let db = &ctx.db;
    // A run that finished since the last report is "ranked": its result is still waiting to be read.
    let Some(run) = open(db, chat_id).await.filter(|r| matches!(r.status.as_str(), "running" | "ranked")) else {
        return refuse("No compete run is running in this chat.");
    };
    if let Some(k) = args.get("candidate").and_then(Value::as_u64).map(|k| k as usize).filter(|_| run.status == "running") {
        let Some(c) = run.candidates.iter().find(|c| c.k == k && c.status == "working") else {
            return refuse(&format!("Candidate {k} is not working any more (or there is none): only a working one can be messaged or stopped."));
        };
        if args.get("stop").and_then(Value::as_bool) == Some(true) {
            lead_stopped().lock().unwrap().insert((run.id.clone(), k));
            crate::commands::messages::cancel_chat(sink.app(), &ctx.active_streams, &ctx.tool_approvals, &c.subchat_id).await;
        } else if let Some(text) = args.get("message").and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()) {
            let stops = crate::commands::messages::stops_so_far();
            let asks = crate::triggers::restart::asks_first(db, chat_id).await;
            if asks {
                crate::triggers::restart::ask_for_now(db, &c.subchat_id).await?;
            }
            crate::commands::pending::push_as(&c.subchat_id, None, format!("From the lead: {text}"), vec![], crate::commands::pending::Mode::Steer, Default::default(), asks, true, Some(stops));
        } else {
            return refuse("With `candidate`, give `message` or `stop: true`.");
        }
    }
    wait(db, &run.id).await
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
    // What a stopped run says is `run_tool`'s.
    let stopped = || Err(AppError::Other("the run was stopped".into()));
    // One at a time: worktrees of one repository lock it while they're added.
    let base = super::isolate(project, &root.join("base")).await?;
    let mut copies = Vec::new();
    for k in 1..=n {
        // A big project takes a while to copy: Stop in that time makes no more, and starts nobody.
        if !is(db, &run.id, "running").await {
            return stopped();
        }
        // The copies before it, or other work, may have filled the disk meanwhile.
        if let Some(why) = crate::goals::no_room(db, root).await {
            return Err(AppError::Other(format!("{why}, so the copy for candidate {k} wasn't made")));
        }
        copies.push(super::isolate(project, &root.join(k.to_string())).await?);
    }
    if !is(db, &run.id, "running").await {
        return stopped();
    }

    // The candidates' sub-chats: one-off specs on the zone that started them, each in its copy.
    let (zone, _) = crate::commands::messages::answering_zone(db, &run.chat_id, caller_zone_id).await?;
    let tools: Vec<String> = serde_json::from_str::<Vec<String>>(&zone.tools_enabled)
        .unwrap_or_default()
        .into_iter()
        .filter(|t| !matches!(t.as_str(), "subchat" | "teamwork"))
        .collect();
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
        let now = now_ts();
        let sub = crate::tools::subchat::helper_chat(db, &run.chat_id, caller_zone_id, &format!("Candidate {k}: {title}"), &spec, Some(&copy.dir.to_string_lossy())).await?;
        cands.push(Candidate { k, diagnosis: own.cloned(), subchat_id: sub, copy: Some(copy), status: "working".into(), started_at: now, ..Default::default() });
    }
    let cfg = &fence(db, &run.chat_id, &cands[0].subchat_id).await;
    save(db, &run.id, &cands).await;
    announce_id(sink.app(), db, &run.id).await;
    sink.notify_chats_changed();

    // Every candidate at once, and the baseline beside them.
    let state = Arc::new(Mutex::new(cands.clone()));
    let jobs = cands.iter().map(|c| {
        let state = state.clone();
        let (sub, copy, k, task) = (c.subchat_id.clone(), c.copy.clone().expect("made above"), c.k, run.task.clone());
        async move {
            let turn = candidate_turn(ctx, sink, &run.id, "running", &sub, format!("Fix this issue in your copy of the project:\n\n{task}")).await;
            let act = activity(db, &sub).await;
            set(sink.app(), db, &run.id, &state, k, |c| {
                c.status = "testing".into();
                c.ended_at = Some(now_ts());
                c.activity = "running the tests".into();
                (c.steps, c.repeated) = (act.steps, act.repeated);
            })
            .await;
            let diff = super::diff(&copy).await;
            let tests = while_it_is(db, &run.id, "running", super::run_tests(&copy.dir, test_command, limit, cfg)).await.unwrap_or_default();
            // With the run already stopped, the turn or its tests were cut off by the Stop, not finished.
            let cut = !is(db, &run.id, "running").await;
            let reply = crate::tools::subchat::last_response(db, &sub).await.unwrap_or_default();
            let (tokens, cost) = usage_of(db, &sub).await;
            set(sink.app(), db, &run.id, &state, k, |c| {
                let unread = diff.as_ref().err().map(|e| format!("its change could not be read: {e}"));
                c.diff = diff.unwrap_or_default();
                c.diff_stat = super::diff_stat(&c.diff);
                c.repro_files = test_files(&c.diff_stat);
                c.repro_command = repro_line(&reply);
                c.summary = clip(&reply, SUMMARY_CHARS);
                c.test_tail = tests.tail.clone();
                c.tokens = tokens;
                c.cost_usd = cost;
                c.passed = Some(tests.passed());
                c.stopped_by_lead = lead_stopped().lock().unwrap().remove(&(run.id.clone(), k));
                c.activity.clear();
                c.status = if cut || c.stopped_by_lead { "stopped".into() } else if turn.is_ok() { "done".into() } else { "failed".into() };
                c.error = turn.err().map(|e| e.to_string()).or(unread);
            })
            .await;
            tests
        }
    });
    let baseline = async { while_it_is(db, &run.id, "running", super::run_tests(&base.dir, test_command, limit, cfg)).await.unwrap_or_default() };
    // Where each candidate still at work is, every few seconds, for the strip and the lead (BZ 6).
    let ticker = async {
        loop {
            tokio::time::sleep(TICK).await;
            let working: Vec<(usize, String)> =
                state.lock().await.iter().filter(|c| c.status == "working").map(|c| (c.k, c.subchat_id.clone())).collect();
            let mut acts = Vec::new();
            for (k, sub) in working {
                acts.push((k, activity(db, &sub).await));
            }
            let mut all = state.lock().await;
            for (k, a) in acts {
                if let Some(c) = all.iter_mut().find(|c| c.k == k && c.status == "working") {
                    (c.steps, c.activity, c.repeated) = (a.steps, a.last.last().cloned().unwrap_or_default(), a.repeated);
                }
            }
            save(db, &run.id, &all).await;
            drop(all);
            announce_id(sink.app(), db, &run.id).await;
        }
    };
    let (runs, baseline) = tokio::select! {
        r = async { tokio::join!(futures_util::future::join_all(jobs), baseline) } => r,
        _ = ticker => unreachable!("the ticker never ends"),
    };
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
            let own = repros.iter().find(|r| r.0 == c.k).map_or("", |r| &r.1);
            let mut passed = Vec::new();
            for (j, patch, cmd) in repros {
                if while_it_is(db, &run.id, "running", super::cross_check(c.copy.as_ref()?, own, patch, cmd, limit, cfg)).await?.unwrap_or(false) {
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
            own_repro_passed: c.own_test(),
            diff_lines: c.diff_stat.added + c.diff_stat.removed,
            empty: c.diff.trim().is_empty(),
        })
        .collect();
    let ranking: Vec<usize> = super::rank(&scores).into_iter().map(|i| cands[i].k).collect();
    if !is(db, &run.id, "running").await {
        return stopped();
    }
    save(db, &run.id, &cands).await;
    sqlx::query("UPDATE compete_runs SET status = 'ranked', baseline = ?2, ranking = ?3, updated_at = ?4 WHERE id = ?1 AND status = 'running'")
        .bind(&run.id)
        .bind(serde_json::to_string(&baseline)?)
        .bind(serde_json::to_string(&ranking)?)
        .bind(now_ts())
        .execute(db)
        .await?;
    let ranked = get(db, &run.id).await?;
    announce(sink.app(), &ranked);
    Ok(report(&ranked))
}

async fn set(app: &tauri::AppHandle, db: &SqlitePool, id: &str, state: &Mutex<Vec<Candidate>>, k: usize, f: impl FnOnce(&mut Candidate)) {
    let mut all = state.lock().await;
    if let Some(c) = all.iter_mut().find(|c| c.k == k) {
        f(c);
    }
    save(db, id, &all).await;
    announce_id(app, db, id).await;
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
                "workDir": c.copy.as_ref().map(|c| c.dir.clone()),
                "diagnosis": c.diagnosis.as_ref().map_or("(found its own)".to_string(), |d| d.title.clone()),
                "status": c.status,
                "changed": c.diff_stat,
                "regressions": c.tests.as_ref().map(|t| &t.regressions),
                "fixed": c.tests.as_ref().map(|t| &t.fixed),
                "testsPass": c.tests.as_ref().map(|t| t.passed),
                "ownReproPasses": c.own_test(),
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
        "next": "Best first above. Read what you need (read_subchat on a candidate; its copy is its workDir), then call \
                 compete_pick with the candidate and your reason. Picking applies its change to the project.",
    })
    .to_string()
}

// ── The pick (phase c) and the final review (phase d) ─────────────────────────

pub const PICK: &str = "compete_pick";

/// The copy a candidate's chat works in: approvals don't ask about edits inside it.
pub async fn copy_of(db: &SqlitePool, chat_id: &str) -> Option<String> {
    sqlx::query_scalar("SELECT work_dir FROM chats WHERE id = ?1")
        .bind(chat_id)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .flatten()
}

/// Stop the chat's open run, if it has one: Stop on the chat releases the hold.
pub async fn stop_open(db: &SqlitePool, chat_id: &str) -> Option<Run> {
    stop(db, &open(db, chat_id).await?.id).await.ok()
}

pub fn pick_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: PICK.into(),
            description: "Choose the compete run's winner. Its change is applied to the project as part of this \
                turn (Restore undoes it), the copies are removed, and your file tools come back. Merging two \
                candidates is not offered: when another candidate had one good idea the winner lacks, pass it as \
                `fix_round` and the winner adds it in its copy, with the tests run again, before anything is \
                applied. A reviewer then reads the winner's change once and the winner fixes what it finds."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "candidate": { "type": "integer", "description": "The candidate's number." },
                    "reason": { "type": "string", "description": "Why this one: it goes on the run's record." },
                    "fix_round": { "type": "string", "description": "Optional: what the winner should add first, such as another candidate's idea, said plainly." },
                    "review": { "type": "boolean", "description": "The final review. Default true." }
                },
                "required": ["candidate", "reason"]
            }),
        },
    }
}

/// Decision 8: the review runs while a quarter of the session's spend limit is left (always, with no limit).
async fn budget_left(db: &SqlitePool, chat_id: &str) -> bool {
    let cap = crate::commands::messages::max_session_tokens(db, chat_id).await;
    cap <= 0 || crate::commands::usage::session_spent_tokens(db, chat_id).await.map_or(true, |spent| spent * 4 <= cap * 3)
}

/// Serve the lead's `compete_pick`: a fix round if asked, the review, then the winner applied.
pub async fn pick_tool(args: &Value, ctx: &EngineCtx, sink: &StreamSink, zone_id: Option<&str>, chat_id: &str, turn_id: &str) -> AppResult<String> {
    let db = &ctx.db;
    let Some(run) = open(db, chat_id).await.filter(|r| r.status == "ranked") else {
        return refuse("No compete run is waiting for a pick in this chat.");
    };
    let numbers: Vec<String> = run.candidates.iter().map(|c| c.k.to_string()).collect();
    let Some(k) = args.get("candidate").and_then(Value::as_u64).map(|k| k as usize).filter(|k| run.candidates.iter().any(|c| c.k == *k)) else {
        return refuse(&format!("Pick one of the candidates: {}.", numbers.join(", ")));
    };
    let reason = args.get("reason").and_then(Value::as_str).map(str::trim).unwrap_or("");
    if reason.is_empty() {
        return refuse("Say why in `reason`: it goes on the run's record.");
    }
    let limit = Duration::from_secs(run.test_timeout_secs.map_or(DEFAULT_TEST_SECS, |s| s.max(10) as u64));
    // A fix round and the review take minutes; a Stop in that time has already removed the copies.
    let stopped = || refuse(STOPPED);
    let mut rounds: Vec<&str> = Vec::new();
    if let Some(idea) = args.get("fix_round").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        let text = format!(
            "You were picked. Before your change is applied, add this if it is right (say so if it isn't), run the \
             test command again, and end with the Repro line as before:\n\n{idea}"
        );
        fix_round(ctx, sink, &run.id, k, &text, limit).await?;
        rounds.push("fix_round");
    }
    if !is(db, &run.id, "ranked").await {
        return stopped();
    }
    if get(db, &run.id).await?.candidates.iter().any(|c| c.k == k && c.diff.trim().is_empty()) {
        return refuse(&changed_nothing(k));
    }
    let mut review = None;
    if args.get("review").and_then(Value::as_bool) != Some(false) && budget_left(db, chat_id).await {
        let now = get(db, &run.id).await?;
        let c = now.candidates.iter().find(|c| c.k == k).cloned().unwrap_or_default();
        let dir = c.copy.as_ref().map(|c| c.dir.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(said) = while_it_is(db, &run.id, "ranked", crate::reviewer::review_patch(ctx, sink, chat_id, &dir, &run.task, &c.summary, &c.diff)).await else {
            return stopped();
        };
        review = Some(match said {
            Ok((_, Ok((issues, findings)))) => {
                if issues {
                    fix_round(ctx, sink, &run.id, k, &crate::reviewer::fix_prompt(&findings), limit).await?;
                    rounds.push("review");
                }
                json!({ "findings": findings, "fixed": issues })
            }
            Ok((_, Err(e))) => json!({ "error": e }),
            Err(e) => json!({ "error": e.to_string() }),
        });
    }
    let c = match apply_pick(db, &run.id, k, turn_id, zone_id, reason, review.as_ref()).await? {
        Ok(c) => c,
        Err(why) => return refuse(&why),
    };
    announce_id(sink.app(), db, &run.id).await;
    Ok(json!({
        "applied": true,
        "candidate": k,
        "changed": c.diff_stat,
        "tests": c.tests,
        "ownReproPasses": c.own_test(),
        "fixRounds": rounds,
        "review": review,
        "note": "Applied to the project as part of this turn. Your file tools are back.",
    })
    .to_string())
}

const STOPPED: &str = "The compete run was stopped while you were choosing, so nothing was applied. Tell the user.";

fn changed_nothing(k: usize) -> String {
    format!("Candidate {k} changed nothing, so there is nothing to apply. The run is still open: pick another, or stop.")
}

/// The lead's pick goes in, as its fix rounds left it. `Err` says why it doesn't: nothing is applied.
async fn apply_pick(db: &SqlitePool, id: &str, k: usize, turn_id: &str, zone_id: Option<&str>, reason: &str, review: Option<&Value>) -> AppResult<Result<Candidate, String>> {
    let _one = PICKING.lock().await;
    let run = get(db, id).await?;
    if run.status != "ranked" {
        return Ok(Err(STOPPED.into()));
    }
    let c = run.candidates.iter().find(|c| c.k == k).cloned().unwrap_or_default();
    if c.diff.trim().is_empty() {
        return Ok(Err(changed_nothing(k)));
    }
    let project = run.project_dir.clone().unwrap_or_default();
    if let Err(e) = apply_diff(db, &run.chat_id, turn_id, zone_id, &project, &c.diff, false).await {
        return Ok(Err(format!("Candidate {k}'s change could not be applied to the project: {e}. The run is still open: pick another, or stop.")));
    }
    sqlx::query("UPDATE compete_runs SET status = 'applied', winner = ?2, reason = ?3, review = ?4, updated_at = ?5, turn_id = ?6 WHERE id = ?1")
        .bind(&run.id)
        .bind(k as i64)
        .bind(reason)
        .bind(review.map(Value::to_string))
        .bind(now_ts())
        .bind(turn_id)
        .execute(db)
        .await?;
    discard_copies(&run).await;
    Ok(Ok(c))
}

/// The window's or the API's pick: a ranked run's candidate applied as it
/// stands (no fix round, no review), or an applied run's winner swapped for
/// another (the applied change taken off, the new one put on; if the new one
/// does not apply, the old one goes back). Each change is checkpointed, so
/// Restore undoes it. `turn_live`: the lead's turn is going, and choosing.
pub async fn repick(db: &SqlitePool, id: &str, k: usize, reason: Option<&str>, turn_live: bool) -> AppResult<Run> {
    let _one = PICKING.lock().await;
    let run = get(db, id).await?;
    let pick = run.candidates.iter().find(|c| c.k == k).ok_or_else(|| AppError::Invalid(format!("the run has no candidate {k}")))?;
    if pick.diff.trim().is_empty() && matches!(run.status.as_str(), "ranked" | "applied") {
        return Err(AppError::Invalid(format!("candidate {k} changed nothing, so there is nothing to apply; the run is still open for another pick")));
    }
    let project = run.project_dir.clone().ok_or_else(|| AppError::Invalid("the run never started".into()))?;
    // A swap is tied to the turn that applied what it swaps out, so that turn's Undo still knows the app wrote the files.
    let turn = match run.turn_id.as_deref().filter(|_| run.status == "applied") {
        Some(applied) => format!("{applied}{}{}", crate::checkpoints::SWAP, new_id()),
        None => format!("compete-pick-{}", new_id()),
    };
    // What the run remembers as that turn.
    let applied_by = turn.split(crate::checkpoints::SWAP).next().unwrap_or_default().to_string();
    match run.status.as_str() {
        "ranked" if turn_live => return Err(AppError::Invalid("the lead is still choosing: wait for its pick, or stop its turn first".into())),
        "ranked" => {
            apply_diff(db, &run.chat_id, &turn, None, &project, &pick.diff, false).await?;
            discard_copies(&run).await;
        }
        "applied" if run.winner == Some(k as i64) => return Ok(run),
        "applied" => {
            let old = run.winner.and_then(|w| run.candidates.iter().find(|c| c.k as i64 == w));
            if let Some(old) = old {
                apply_diff(db, &run.chat_id, &turn, None, &project, &old.diff, true).await.map_err(|e| {
                    AppError::Invalid(format!("the applied change could not be taken off (its files changed since?): {e}"))
                })?;
            }
            if let Err(e) = apply_diff(db, &run.chat_id, &turn, None, &project, &pick.diff, false).await {
                if let Some(old) = old {
                    let _ = apply_diff(db, &run.chat_id, &turn, None, &project, &old.diff, false).await;
                }
                return Err(AppError::Invalid(format!("candidate {k}'s change does not apply: {e}. The earlier pick is back")));
            }
        }
        s => return Err(AppError::Invalid(format!("this run is {s}: only a ranked or applied run can be picked from"))),
    }
    sqlx::query("UPDATE compete_runs SET status = 'applied', winner = ?2, reason = ?3, updated_at = ?4, turn_id = ?5 WHERE id = ?1")
        .bind(id)
        .bind(k as i64)
        .bind(reason.map(str::trim).filter(|r| !r.is_empty()).unwrap_or("picked by the user"))
        .bind(now_ts())
        .bind(applied_by)
        .execute(db)
        .await?;
    get(db, id).await
}

/// How the tests are sandboxed: as the candidates themselves are (a sub-agent in its own copy, `sandbox::inherited`).
async fn fence(db: &SqlitePool, lead_chat: &str, candidate: &str) -> Value {
    crate::sandbox::own_run(db, candidate, crate::sandbox::Run { unattended: true, ..crate::sandbox::following(lead_chat) }).await
}

/// One more turn for candidate `k` in its copy, then its diff and tests read again.
async fn fix_round(ctx: &EngineCtx, sink: &StreamSink, run_id: &str, k: usize, text: &str, limit: Duration) -> AppResult<()> {
    let db = &ctx.db;
    let run = get(db, run_id).await?;
    let Some(mut c) = run.candidates.iter().find(|c| c.k == k).cloned() else { return Ok(()) };
    let Some(copy) = c.copy.clone() else { return Ok(()) };
    let turn = candidate_turn(ctx, sink, run_id, "ranked", &c.subchat_id, text.into()).await;
    (c.tokens, c.cost_usd) = usage_of(db, &c.subchat_id).await;
    let work = async {
        let mut c = c.clone();
        let diff = super::diff(&copy).await?;
        let cfg = &fence(db, &run.chat_id, &c.subchat_id).await;
        let tests = super::run_tests(&copy.dir, run.test_command.as_deref().unwrap_or("true"), limit, cfg).await;
        let reply = crate::tools::subchat::last_response(db, &c.subchat_id).await.unwrap_or_default();
        c.diff_stat = super::diff_stat(&diff);
        c.repro_files = test_files(&c.diff_stat);
        c.diff = diff;
        c.repro_command = repro_line(&reply).or(c.repro_command);
        c.summary = clip(&reply, SUMMARY_CHARS);
        c.test_tail = tests.tail.clone();
        if let Some(b) = &run.baseline {
            c.tests = Some(super::verdict(b, &tests));
        }
        c.own_repro = match &c.repro_command {
            Some(cmd) => super::cross_check(&copy, "", &super::only_files(&c.diff, &c.repro_files), cmd, limit, cfg).await.unwrap_or(false),
            None => false,
        };
        c.error = turn.err().map(|e| e.to_string());
        AppResult::Ok(c)
    };
    // Stopped meanwhile: its copy is gone, so its change stays as it was ranked.
    if let Some(again) = while_it_is(db, run_id, "ranked", work).await {
        c = again?;
    }
    let mut all = run.candidates.clone();
    if let Some(slot) = all.iter_mut().find(|x| x.k == k) {
        *slot = c;
    }
    save(db, run_id, &all).await;
    announce_id(sink.app(), db, run_id).await;
    Ok(())
}

/// Apply a candidate's patch to the real tree (or, `reverse`, take an applied
/// one off) as a checkpointed change of `turn_id`: Restore undoes it and the
/// turn's changed files list it. All or nothing: `git apply` checks every hunk first.
pub async fn apply_diff(db: &SqlitePool, chat_id: &str, turn_id: &str, zone_id: Option<&str>, project: &str, patch: &str, reverse: bool) -> AppResult<Vec<String>> {
    if patch.trim().is_empty() {
        return Ok(Vec::new());
    }
    let files = super::diff_stat(patch).files;
    // To the letter: a name may begin or end with a space.
    let targets: Vec<_> = files.iter().map(|f| (f.clone(), crate::checkpoints::key(&Path::new(project).join(f)))).collect();
    for t in &targets {
        if let Err(e) = crate::checkpoints::capture_files(db, chat_id, turn_id, zone_id, "write", std::slice::from_ref(t)).await {
            tracing::warn!("checkpoint before applying {}: {e}", t.0);
        }
    }
    let applied = git_apply(project, patch, reverse).await;
    // Also when it didn't go in: a file that is as it was leaves the turn's record, and one git had written stays in it.
    for t in &targets {
        if let Err(e) = crate::checkpoints::record_files(db, chat_id, turn_id, zone_id, std::slice::from_ref(t)).await {
            tracing::warn!("checkpoint after applying {}: {e}", t.0);
        }
    }
    applied.map(|()| files)
}

async fn git_apply(project: &str, patch: &str, reverse: bool) -> AppResult<()> {
    let call = ["apply", "--binary", "--whitespace=nowarn"];
    let off = super::look(Path::new(project), &call).await?;
    let file = std::env::temp_dir().join(format!("multizone-compete-{}.patch", new_id()));
    std::fs::write(&file, patch)?;
    // Paths are the project's own: a repository above it must not make them the repository's.
    let ceiling = Path::new(project).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let apply = |ends: &[&str]| {
        let mut cmd = crate::util::program::quiet("git");
        cmd.args(ends).args(off.args(&call, true)).args(reverse.then_some("-R")).arg(&file).current_dir(project).env("GIT_CEILING_DIRECTORIES", &ceiling);
        cmd.output()
    };
    // Outside git the files go in as they were written, without the line ends Git for Windows would give them.
    let outside = !super::is_repo(Path::new(project)).await;
    let mut out = apply(if outside { &["-c", "core.autocrlf=false"] } else { &[] }).await;
    if outside && !out.as_ref().is_ok_and(|o| o.status.success()) {
        out = apply(&[]).await; // a copy from before 0.23.13 has git's line ends
    }
    let _ = std::fs::remove_file(&file);
    let out = out.map_err(|e| AppError::Other(format!("git apply: {e}")))?;
    if !out.status.success() {
        return Err(AppError::Other(String::from_utf8_lossy(&out.stderr).trim().to_string()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::program::sh;

    async fn pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&pool).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('lead','t',0,0)").execute(&pool).await.unwrap();
        pool
    }

    fn tool(name: &str) -> Tool {
        Tool { tool_type: "function".into(), function: ToolFunction { name: name.into(), description: String::new(), parameters: json!({}) } }
    }

    #[tokio::test]
    async fn a_lead_turn_that_cannot_start_fails_the_armed_run() {
        let db = pool().await;
        let run = arm(&db, "lead", "task").await.unwrap();
        let failed = fail(&db, "lead", "no model").await.unwrap();
        assert_eq!((failed.id, failed.status.as_str(), failed.error.as_deref()), (run.id, "failed", Some("no model")));
        assert!(fail(&db, "lead", "x").await.is_none());
    }

    #[test]
    fn a_candidates_activity_names_its_latest_calls_and_a_repeated_one() {
        let bash = |c: &str| ("bash".to_string(), json!({ "command": c }).to_string());
        let mut calls = vec![("read".to_string(), json!({ "path": "calc.py" }).to_string())];
        calls.extend(std::iter::repeat_with(|| bash("python3  test_calc.py")).take(4));
        calls.push(bash("ls"));
        let a = activity_of(&calls);
        assert_eq!(a.steps, 6);
        assert_eq!(a.last.len(), 5);
        assert_eq!(a.last.last().unwrap(), "bash ls");
        assert_eq!(a.repeated, Some(("bash python3 test_calc.py".to_string(), 4)), "spacing folded, counted");
        assert_eq!(activity_of(&calls[..3]).repeated, None, "twice is not a loop");
        assert_eq!(activity_of(&[]), Activity::default());
    }

    #[test]
    fn stragglers_are_reported_only_once_a_candidate_has_passed() {
        let cand = |k, status: &str, passed| Candidate { k, status: status.into(), passed, started_at: now_ts() - 300_000, ..Default::default() };
        let mut run = Run { status: "running".into(), ..Default::default() };
        run.candidates = vec![cand(1, "working", None), cand(2, "testing", None)];
        assert!(stragglers(&run).is_none(), "nobody has passed");
        run.candidates[1] = cand(2, "done", Some(true));
        run.candidates[0].repeated = Some(("bash pytest".into(), 7));
        let r: Value = serde_json::from_str(&stragglers(&run).unwrap()).unwrap();
        assert_eq!(r["passed"], json!([2]));
        assert_eq!(r["stillWorking"][0]["candidate"], 1);
        assert_eq!(r["stillWorking"][0]["secs"], 300);
        assert_eq!(r["stillWorking"][0]["repeated"], "bash pytest (×7)");
        run.candidates[0].status = "testing".into();
        assert!(stragglers(&run).is_none(), "nobody still working");
        run.candidates[0].status = "working".into();
        run.status = "stopped".into();
        assert!(stragglers(&run).is_none());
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

        // Ranked: still held, and the pick offered in place of compete.
        sqlx::query("UPDATE compete_runs SET status = 'ranked' WHERE id = ?1").bind(&run.id).execute(&db).await.unwrap();
        let mut tools: Vec<Tool> = ["read", "edit"].map(tool).into();
        apply(&db, "lead", &mut tools).await;
        assert_eq!(names(&tools), ["read", "compete_pick"]);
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
        let stat = DiffStat { files: vec!["calc.py".into(), "tests/test_add.py".into(), "Calc_TEST.go".into(), "src/latest.py".into()], ..Default::default() };
        assert_eq!(test_files(&stat), ["tests/test_add.py", "Calc_TEST.go"]);
    }

    #[test]
    fn a_run_has_two_to_eight_candidates() {
        let ask = |n: u64, diagnoses: usize| count(&json!({ "n": n }), diagnoses);
        assert_eq!((ask(0, 2), ask(5, 2), ask(8, 1), ask(3, 8)), (Ok(2), Ok(5), Ok(8), Ok(8)));
        assert!(ask(0, 1).unwrap_err().contains("at least 2"));
        for (n, diagnoses) in [(9, 2), (0, 9), (u64::MAX, 2)] {
            assert!(ask(n, diagnoses).unwrap_err().contains("at most 8"), "{n}, {diagnoses}");
        }
        let tool = definition().function;
        assert!(tool.description.contains("2 to 8") && tool.parameters["properties"]["n"]["maximum"] == 8 && tool.parameters["properties"]["diagnoses"]["maxItems"] == 8);
    }

    #[tokio::test]
    async fn results_nobody_can_collect_are_dropped() {
        let db = pool().await;
        for (id, status) in [("w-run", "running"), ("w-rank", "ranked"), ("w-stop", "stopped"), ("w-pick", "picked")] {
            sqlx::query("INSERT INTO compete_runs (id, chat_id, status, task, created_at, updated_at) VALUES (?1, 'lead', ?2, 't', 0, 0)").bind(id).bind(status).execute(&db).await.unwrap();
            waiters().lock().unwrap().insert(id.into(), tokio::sync::watch::channel(Some("x".into())).1);
        }
        forget_waiters(&db).await;
        let left = |id: &str| waiters().lock().unwrap().contains_key(id);
        assert_eq!(["w-run", "w-rank", "w-stop", "w-pick", "w-gone"].map(left), [true, true, false, false, false]);
    }

    /// A change that couldn't go in is none to undo.
    #[tokio::test]
    async fn a_change_that_cannot_be_applied_leaves_no_record() {
        use crate::checkpoints::{list_for_chat, restore};
        let store: &'static tempfile::TempDir = Box::leak(Box::new(tempfile::tempdir().unwrap()));
        crate::checkpoints::set_store_root(store.path().join("store"));
        let db = pool().await;
        let project = tempfile::tempdir().unwrap();
        let at = |f: &str| project.path().join(f);
        let p = project.path().to_string_lossy().into_owned();
        sh(project.path(), "git init -q && git config core.autocrlf false && printf 'one\n' > a.txt && printf 'two\n' > b.txt");
        let change = |f: &str, from: &str, to: &str| format!("diff --git a/{f} b/{f}\n--- a/{f}\n+++ b/{f}\n@@ -1 +1 @@\n-{from}\n+{to}\n");
        let patch = change("a.txt", "one", "ONE") + &change("b.txt", "not this", "TWO");
        assert!(apply_diff(&db, "lead", "turn", None, &p, &patch, false).await.is_err());
        assert_eq!(std::fs::read_to_string(at("a.txt")).unwrap(), "one\n");
        std::fs::write(at("a.txt"), "by hand\n").unwrap();
        for c in list_for_chat(&db, "lead").await.unwrap() {
            restore(&db, &c.id, None, false).await.unwrap();
        }
        assert_eq!(std::fs::read_to_string(at("a.txt")).unwrap(), "by hand\n");
        assert!(list_for_chat(&db, "lead").await.unwrap().is_empty());
        // What the same turn had changed before stays its own, to undo.
        apply_diff(&db, "lead", "turn", None, &p, &change("b.txt", "two", "TWO"), false).await.unwrap();
        assert!(apply_diff(&db, "lead", "turn", None, &p, &patch, false).await.is_err());
        let left = list_for_chat(&db, "lead").await.unwrap();
        assert_eq!((left.len(), left[0].files.len()), (1, 1));
        restore(&db, &left[0].id, None, false).await.unwrap();
        assert_eq!((std::fs::read_to_string(at("a.txt")).unwrap().as_str(), std::fs::read_to_string(at("b.txt")).unwrap().as_str()), ("by hand\n", "two\n"));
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
            test_command: None, test_timeout_secs: None, n: None, project_dir: None, root: None, baseline: None, candidates: vec![], ranking: vec![],
            winner: None, reason: None, review: None, tokens: 0, cost_usd: None, error: None, created_at: 0, updated_at: 0,
        };
        let ds = vec![Diagnosis { title: "sign".into(), hypothesis: "a - b".into(), place: "calc.py".into() }];
        let own = brief(&run, 1, 2, ds.first(), &ds, Path::new("/copies/1"), "pytest");
        assert!(own.contains("candidate 1 of 2") && own.contains("/copies/1") && own.contains("`pytest`") && own.contains("look at: calc.py"));
        // 16597 in round 1205c: a looping test under a 900 s timeout held the whole run for 15 minutes.
        assert!(own.contains("a loop runs until the timeout"));
        let extra = brief(&run, 2, 2, None, &ds, Path::new("/copies/2"), "pytest");
        assert!(extra.contains("other than these") && extra.contains("- sign: a - b"));
    }
    #[tokio::test]
    async fn the_winners_patch_is_applied_as_a_checkpointed_change_and_comes_off_again() {
        let store: &'static tempfile::TempDir = Box::leak(Box::new(tempfile::tempdir().unwrap()));
        crate::checkpoints::set_store_root(store.path().join("store"));
        let db = pool().await;
        let project = tempfile::tempdir().unwrap();
        sh(project.path(), "git init -q && git config core.autocrlf false && git config user.email t@t && git config user.name t && printf 'a - b\n' > calc.py && git add -A && git commit -qm i");
        let root = tempfile::tempdir().unwrap();
        let copy = super::super::isolate(project.path(), &root.path().join("1")).await.unwrap();
        sh(&copy.dir, "printf 'a + b\n' > calc.py && printf 't\n' > test_calc.py");
        let patch = super::super::diff(&copy).await.unwrap();
        let p = project.path().to_string_lossy().into_owned();

        let files = apply_diff(&db, "lead", "turn1", None, &p, &patch, false).await.unwrap();
        assert_eq!(files, ["calc.py", "test_calc.py"]);
        assert_eq!(std::fs::read_to_string(project.path().join("calc.py")).unwrap(), "a + b\n");
        let covered: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM checkpoint_files f JOIN checkpoints c ON c.id = f.checkpoint_id WHERE c.chat_id = 'lead' AND c.turn_id = 'turn1'")
            .fetch_one(&db).await.unwrap();
        assert_eq!(covered, 2, "both files are in the turn's checkpoint, for Restore");

        // A tree that moved on refuses the patch whole, changing nothing.
        assert!(apply_diff(&db, "lead", "turn2", None, &p, &patch, false).await.is_err());
        apply_diff(&db, "lead", "turn3", None, &p, &patch, true).await.unwrap();
        assert_eq!(std::fs::read_to_string(project.path().join("calc.py")).unwrap(), "a - b\n");
        assert!(!project.path().join("test_calc.py").exists());
        assert!(apply_diff(&db, "lead", "t4", None, &p, "", false).await.unwrap().is_empty(), "an empty change applies nothing");
        super::super::remove(&copy).await;
    }

    /// Names git writes in quotes, or that begin and end with a space, are covered by Undo as any other.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_change_to_oddly_named_files_is_checkpointed_too() {
        let store: &'static tempfile::TempDir = Box::leak(Box::new(tempfile::tempdir().unwrap()));
        crate::checkpoints::set_store_root(store.path().join("store"));
        let db = pool().await;
        let project = tempfile::tempdir().unwrap();
        let names = [" spaced ", "caf\u{e9} \"q\".txt", "say \"hi\".txt", "ta\tb.txt", "two\nlines.txt", "bell\u{7}\u{7f}.txt"];
        let write = |dir: &Path, text: &str| names.iter().for_each(|n| std::fs::write(dir.join(n), text).unwrap());
        write(project.path(), "old\n");
        sh(project.path(), "git init -q && git config user.email t@t && git config user.name t && git add -A && git commit -qm i");
        let root = tempfile::tempdir().unwrap();
        let copy = super::super::isolate(project.path(), &root.path().join("1")).await.unwrap();
        write(&copy.dir, "new\n");
        let patch = super::super::diff(&copy).await.unwrap();
        let stat = super::super::diff_stat(&patch);
        assert_eq!((stat.files.iter().map(String::as_str).collect::<std::collections::BTreeSet<_>>(), stat.added, stat.removed), (names.into(), 6, 6));
        apply_diff(&db, "lead", "odd", None, &project.path().to_string_lossy(), &patch, false).await.unwrap();
        let kept: Vec<String> = sqlx::query_scalar("SELECT path FROM checkpoint_files WHERE existed = 1 AND before_hash IS NOT NULL").fetch_all(&db).await.unwrap();
        for n in names {
            let at = project.path().join(n);
            assert_eq!(std::fs::read_to_string(&at).unwrap(), "new\n");
            assert!(kept.iter().any(|k| Path::new(k) == at), "{n:?} is not in {kept:?}");
        }
        assert_eq!(super::super::only_files(&patch, &["two\nlines.txt".into()]).matches("diff --git").count(), 1);
        super::super::remove(&copy).await;
    }

    #[tokio::test]
    async fn stop_on_the_chat_ends_its_open_run_and_the_pick_is_offered_only_while_ranked() {
        let db = pool().await;
        let names = |ts: &[Tool]| ts.iter().map(|t| t.function.name.clone()).collect::<Vec<_>>();
        let run = arm(&db, "lead", "x").await.unwrap();
        sqlx::query("UPDATE compete_runs SET status = 'ranked' WHERE id = ?1").bind(&run.id).execute(&db).await.unwrap();
        let mut tools: Vec<Tool> = ["read", "edit"].map(tool).into();
        apply(&db, "lead", &mut tools).await;
        assert_eq!(names(&tools), ["read", "compete_pick"]);
        stop_open(&db, "lead").await;
        assert_eq!(get(&db, &run.id).await.unwrap().status, "stopped");
        let mut tools: Vec<Tool> = ["read", "edit"].map(tool).into();
        apply(&db, "lead", &mut tools).await;
        assert_eq!(names(&tools), ["read", "edit"], "the hold is released");
        stop_open(&db, "lead").await; // nothing open: no-op
    }
    #[tokio::test]
    async fn a_leads_compete_chats_go_with_it_and_its_other_sub_agents_stay() {
        let db = pool().await;
        let add = |id: &'static str, parent: Option<&'static str>, title: &'static str, dir: Option<&'static str>| {
            let db = db.clone();
            async move {
                sqlx::query("INSERT INTO chats (id, title, parent_chat_id, work_dir, initiated_by_zone_id, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, IIF(?2 LIKE '↳%', 'z', NULL), 0, 0)")
                    .bind(id).bind(title).bind(parent).bind(dir).execute(&db).await.unwrap();
            }
        };
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'z', 'm', 0, 0)").execute(&db).await.unwrap();
        add("cand", Some("lead"), "↳ Candidate 1: x", Some("/c/1")).await;
        add("rev", Some("lead"), "↳ Reviewer (compete)", Some("/c/1")).await;
        add("agent", Some("lead"), "↳ Helper", None).await;
        add("old", None, "↳ Candidate 2: y", Some("/c/2")).await; // its lead deleted before the fix
        add("branch", None, "↳ Candidate 2: y (branch)", Some("/c/2")).await;
        add("mine", None, "↳ Candidate 3: a chat the user named so", None).await;
        add("my-branch", Some("lead"), "A branch of a chat with its own folder", Some("/w")).await;
        let mut gone = delete_chats_of(&db, "lead").await;
        gone.sort();
        assert_eq!(gone, ["cand", "rev"]);
        assert_eq!(delete_orphaned_chats(&db).await, ["old"]);
        let left: Vec<String> = sqlx::query_scalar("SELECT id FROM chats ORDER BY id").fetch_all(&db).await.unwrap();
        assert!(["agent", "mine", "lead", "my-branch"].iter().all(|id| left.contains(&id.to_string())), "{left:?}");
    }
    #[tokio::test]
    async fn a_branch_of_a_deleted_candidate_keeps_its_lock() {
        let db = pool().await;
        sqlx::raw_sql(
            "INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'z', 'm', 0, 0);
             UPDATE chats SET lock_kind = 'chat', lock_hash = 'h' WHERE id = 'lead';
             INSERT INTO chats (id, title, parent_chat_id, work_dir, initiated_by_zone_id, created_at, updated_at) VALUES ('cand', 't', 'lead', '/c/1', 'z', 0, 0);
             INSERT INTO chats (id, title, parent_chat_id, created_at, updated_at) VALUES ('of-cand', 't', 'cand', 0, 0)",
        )
        .execute(&db).await.unwrap();
        assert_eq!(delete_chats_of(&db, "lead").await, ["cand"]);
        assert_eq!(crate::chat_lock::lock_root(&db, "of-cand").await.unwrap().as_deref(), Some("of-cand"));
    }
    #[tokio::test]
    async fn a_run_the_app_closed_on_ends_at_the_next_start_and_its_copies_go() {
        let db = pool().await;
        let all = tempfile::tempdir().unwrap();
        let mut ids = Vec::new();
        for (chat, status) in [("lead", "running"), ("b", "armed"), ("c", "ranked")] {
            let _ = sqlx::query("INSERT OR IGNORE INTO chats (id, title, created_at, updated_at) VALUES (?1,'t',0,0)").bind(chat).execute(&db).await;
            let run = arm(&db, chat, "x").await.unwrap();
            let root = all.path().join(&run.id);
            std::fs::create_dir_all(root.join("1")).unwrap();
            sqlx::query("UPDATE compete_runs SET status = ?2, root = ?3 WHERE id = ?1").bind(&run.id).bind(status).bind(root.to_string_lossy().as_ref()).execute(&db).await.unwrap();
            ids.push(run.id);
        }
        save(&db, &ids[0], &[Candidate { k: 1, status: "working".into(), ..Default::default() }]).await;
        assert!(refusal(&db, "lead", "write").await.is_some());

        end_cut_off(&db).await;
        sweep_orphans(&db, all.path()).await;
        assert!(refusal(&db, "lead", "write").await.is_none(), "the chat's file tools are back");
        assert_eq!(get(&db, &ids[0]).await.unwrap().candidates[0].status, "stopped");
        assert!(refusal(&db, "c", "write").await.is_some(), "a ranked run still waits for its pick");
        assert_eq!([0, 1, 2].map(|i| all.path().join(&ids[i]).exists()), [false, false, true]);
    }
    #[tokio::test]
    async fn work_for_a_run_ends_with_it_and_is_not_begun_after() {
        let db = pool().await;
        let run = arm(&db, "lead", "x").await.unwrap();
        assert_eq!(while_it_is(&db, &run.id, "armed", async { 1 }).await, Some(1));
        let (long, _) = tokio::join!(while_it_is(&db, &run.id, "armed", tokio::time::sleep(Duration::from_secs(60))), stop(&db, &run.id));
        assert!(long.is_none(), "a Stop cuts it short");
        assert_eq!(while_it_is(&db, &run.id, "armed", async { unreachable!("not begun") as i32 }).await, None);
    }
    #[tokio::test]
    async fn a_stopped_run_still_counts_what_its_candidates_spent() {
        let db = pool().await;
        let run = arm(&db, "lead", "x").await.unwrap();
        stop_open(&db, "lead").await;
        let cands = [1, 2].map(|k| Candidate { k, tokens: 100 * k as i64, cost_usd: Some(0.5), ..Default::default() });
        save(&db, &run.id, &cands).await; // a candidate's turn ends after the Stop
        let after = get(&db, &run.id).await.unwrap();
        assert_eq!((after.status.as_str(), after.tokens, after.cost_usd), ("stopped", 300, Some(1.0)));
    }
    #[tokio::test]
    async fn after_a_stop_unfinished_candidates_read_stopped_and_finished_ones_done() {
        let db = pool().await;
        let run = arm(&db, "lead", "x").await.unwrap();
        let cand = |k, status: &str| Candidate { k, status: status.into(), ..Default::default() };
        let cands = [cand(1, "working"), cand(2, "testing"), cand(3, "done"), cand(4, "failed")];
        save(&db, &run.id, &cands).await;
        let st = |r: &Run| r.candidates.iter().map(|c| c.status.clone()).collect::<Vec<_>>();
        assert_eq!(st(&get(&db, &run.id).await.unwrap()), ["working", "testing", "done", "failed"], "a live run keeps them");
        stop_open(&db, "lead").await;
        save(&db, &run.id, &cands).await; // another candidate's turn ends after the Stop
        assert_eq!(st(&get(&db, &run.id).await.unwrap()), ["stopped", "stopped", "done", "failed"]);
    }
    #[tokio::test]
    async fn the_review_runs_while_a_quarter_of_the_spend_limit_is_left() {
        let db = pool().await;
        assert!(budget_left(&db, "lead").await, "no limit: always");
        sqlx::query("UPDATE chats SET spend_limit = 1000 WHERE id = 'lead'").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chat_usage (chat_id, input_tokens, output_tokens, updated_at) VALUES ('lead', 600, 150, 0)").execute(&db).await.unwrap();
        assert!(budget_left(&db, "lead").await, "750 of 1000 spent: a quarter left");
        sqlx::query("UPDATE chat_usage SET output_tokens = 151").execute(&db).await.unwrap();
        assert!(!budget_left(&db, "lead").await);
    }
    /// "Undo these changes" on the reply after "Use this one instead": the app's own swap is not the user's edit (T421).
    #[tokio::test]
    async fn the_replys_undo_still_works_after_a_swap_and_still_refuses_an_edit_by_hand() {
        use crate::checkpoints::{list_for_chat, restore};
        let store: &'static tempfile::TempDir = Box::leak(Box::new(tempfile::tempdir().unwrap()));
        crate::checkpoints::set_store_root(store.path().join("store"));
        const START: &str = "a - b\n1\n2\n3\n4\n5\n6\nend\n";
        // Candidate 1 changes the first line, 2 does too, adds a file and removes one, 3 is a third fix.
        for case in ["once", "twice", "edit", "edit before", "later turn", "rewind"] {
            let db = pool().await;
            let project = tempfile::tempdir().unwrap();
            let at = |f: &str| project.path().join(f);
            let read = |f: &str| std::fs::read_to_string(at(f)).ok();
            sh(project.path(), "git init -q && git config core.autocrlf false");
            std::fs::write(at("calc.py"), START).unwrap();
            std::fs::write(at("old.py"), "old\n").unwrap();
            let root = tempfile::tempdir().unwrap();
            let mut cands = Vec::new();
            for (k, fix) in [(1, "echo"), (2, "echo n > new.py && rm old.py"), (3, "echo")] {
                let copy = super::super::isolate(project.path(), &root.path().join(k.to_string())).await.unwrap();
                sh(&copy.dir, fix);
                std::fs::write(copy.dir.join("calc.py"), START.replace("a - b", &format!("fix {k}"))).unwrap();
                cands.push(Candidate { k, diff: super::super::diff(&copy).await.unwrap(), status: "done".into(), ..Default::default() });
                super::super::remove(&copy).await;
            }
            let run = arm(&db, "lead", "fix").await.unwrap();
            sqlx::query("UPDATE compete_runs SET status = 'ranked', project_dir = ?2, candidates = ?3 WHERE id = ?1")
                .bind(&run.id).bind(project.path().to_string_lossy().as_ref()).bind(serde_json::to_string(&cands).unwrap())
                .execute(&db).await.unwrap();
            apply_pick(&db, &run.id, 1, "turn1", None, "r", None).await.unwrap().unwrap();
            let reply: String = sqlx::query_scalar("SELECT id FROM checkpoints WHERE turn_id = 'turn1'").fetch_one(&db).await.unwrap();
            let hand = |text: &str| std::fs::write(at("calc.py"), read("calc.py").unwrap().replace("end", text)).unwrap();
            if case == "edit before" {
                hand("mine");
            }
            if case == "later turn" {
                let t = [("calc.py".to_string(), crate::checkpoints::key(&at("calc.py")))];
                crate::checkpoints::capture_files(&db, "lead", "turn2", None, "write", &t).await.unwrap();
                hand("later");
                crate::checkpoints::record_files(&db, "lead", "turn2", None, &t).await.unwrap();
            }
            repick(&db, &run.id, 2, None, false).await.unwrap();
            if case == "twice" {
                repick(&db, &run.id, 3, None, false).await.unwrap();
                repick(&db, &run.id, 2, None, false).await.unwrap();
            }
            if case == "edit" {
                hand("mine");
            }
            if case == "rewind" {
                // Newest first, as Rewind goes.
                for cp in list_for_chat(&db, "lead").await.unwrap() {
                    let r = restore(&db, &cp.id, None, false).await.unwrap();
                    assert!(r.files.iter().all(|f| f.outcome != "conflict"), "{case}: {:?}", r.files);
                }
            } else {
                let listed = list_for_chat(&db, "lead").await.unwrap().into_iter().find(|c| c.id == reply).unwrap();
                assert_eq!(listed.files.len(), 3, "{case}: the swapped-in files are the reply's too");
                restore(&db, &reply, None, false).await.unwrap();
            }
            assert_eq!(read("new.py"), None, "{case}");
            assert_eq!(read("old.py").as_deref(), Some("old\n"), "{case}");
            let want = match case {
                // The file the user or a later turn wrote is left as found.
                "edit" | "edit before" => START.replace("a - b", "fix 2").replace("end", "mine"),
                "later turn" => START.replace("a - b", "fix 2").replace("end", "later"),
                _ => START.into(),
            };
            assert_eq!(read("calc.py"), Some(want), "{case}");
        }
    }

    #[tokio::test]
    async fn a_pick_from_the_window_applies_a_ranked_candidate_and_swaps_an_applied_one() {
        let store: &'static tempfile::TempDir = Box::leak(Box::new(tempfile::tempdir().unwrap()));
        crate::checkpoints::set_store_root(store.path().join("store"));
        let db = pool().await;
        let project = tempfile::tempdir().unwrap();
        sh(project.path(), "git init -q && git config core.autocrlf false && printf 'a - b\n' > calc.py");
        let root = tempfile::tempdir().unwrap();
        let mut cands = Vec::new();
        for (k, fix) in [(1, "a + b"), (2, "b + a")] {
            let copy = super::super::isolate(project.path(), &root.path().join(k.to_string())).await.unwrap();
            sh(&copy.dir, &format!("printf '{fix}\\n' > calc.py"));
            let diff = super::super::diff(&copy).await.unwrap();
            cands.push(Candidate { k, diff, status: "done".into(), copy: Some(copy), ..Default::default() });
        }
        cands.push(Candidate { k: 3, status: "done".into(), ..Default::default() }); // changed nothing
        let run = arm(&db, "lead", "fix add").await.unwrap();
        sqlx::query("UPDATE compete_runs SET status = 'ranked', project_dir = ?2, candidates = ?3 WHERE id = ?1")
            .bind(&run.id).bind(project.path().to_string_lossy().as_ref()).bind(serde_json::to_string(&cands).unwrap())
            .execute(&db).await.unwrap();
        let read = || std::fs::read_to_string(project.path().join("calc.py")).unwrap();

        assert!(repick(&db, &run.id, 1, None, true).await.is_err(), "not while the lead is choosing");
        assert!(repick(&db, &run.id, 9, None, false).await.is_err());
        let empty = repick(&db, &run.id, 3, None, false).await.unwrap_err().to_string();
        assert!(empty.contains("nothing to apply"), "{empty}");
        // As after a fix round that took its whole change back.
        let why = apply_pick(&db, &run.id, 3, "t", None, "r", None).await.unwrap().unwrap_err();
        assert!(why.contains("nothing to apply"), "{why}");
        assert_eq!((get(&db, &run.id).await.unwrap().status.as_str(), read().as_str()), ("ranked", "a - b\n"), "still open for another pick");
        let r = repick(&db, &run.id, 1, None, false).await.unwrap();
        assert_eq!((r.status.as_str(), r.winner, r.reason.as_deref(), read().as_str()), ("applied", Some(1), Some("picked by the user"), "a + b\n"));
        assert!(!root.path().join("1").exists(), "the copies go with the pick");

        let r = repick(&db, &run.id, 2, Some("reads better"), false).await.unwrap();
        assert_eq!((r.winner, read().as_str()), (Some(2), "b + a\n"));
        // The tree moved on: the swap refuses, and the applied change stays.
        std::fs::write(project.path().join("calc.py"), "edited\n").unwrap();
        assert!(repick(&db, &run.id, 1, None, false).await.is_err());
        assert_eq!((get(&db, &run.id).await.unwrap().winner, read().as_str()), (Some(2), "edited\n"));

        // Two picks at once (two windows, a second click), of changes to different files: one of them is in, as the run says.
        let mut two = cands[..2].to_vec();
        for c in &mut two {
            c.diff = format!("diff --git a/new{0} b/new{0}\nnew file mode 100644\n--- /dev/null\n+++ b/new{0}\n@@ -0,0 +1 @@\n+x\n", c.k);
        }
        sqlx::query("UPDATE compete_runs SET status = 'ranked', winner = NULL, candidates = ?2 WHERE id = ?1")
            .bind(&run.id).bind(serde_json::to_string(&two).unwrap()).execute(&db).await.unwrap();
        let _ = tokio::join!(repick(&db, &run.id, 1, None, false), repick(&db, &run.id, 2, None, false));
        let won = get(&db, &run.id).await.unwrap().winner.unwrap();
        assert_eq!([1, 2].map(|k| project.path().join(format!("new{k}")).exists()), [won == 1, won == 2]);

        let v = view(&get(&db, &run.id).await.unwrap());
        assert!(v["candidates"][0].get("diff").is_none() && v["candidates"][0]["k"] == 1, "the view leaves the diff text to its route");
    }
}
