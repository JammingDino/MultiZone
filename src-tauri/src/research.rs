//! Deep research with one agent (0.22.x).
//!
//! One agent, a fixed budget of searches and page reads, and a cited answer at
//! the end. It is the cheap end of research: a multi-agent panel can do the
//! same thing faster, and that stays the user's own to set up. Nothing here
//! orchestrates more than the one turn.
//!
//! A run is armed for a chat (`/research <question>` in the composer, or
//! `POST /api/chats/:id/research`) and taken by that chat's next turn. For that
//! turn the model is offered only `smart_search`, `smart_fetch` and
//! `research_note`, and those calls are served here rather than by the plain
//! tools:
//!
//! - **The budget is charged here.** Each search costs one; each *new* page
//!   costs one. A page already read is never fetched again: the call gets back
//!   the source number it was read as.
//! - **Pages are cut down before they reach the context.** A page is reranked
//!   against the question and the call's own `query` (else the sub-questions), capped at
//!   `researchExcerptChars`. That is an extractive summary: the sentences most
//!   relevant to what is being asked. It costs no model request, and model
//!   requests are what a small budget is short of.
//! - **Sources are numbered in the order they were read.** Search hits carry no
//!   number (a snippet is a lead, not a source), so `[n]` in the answer means
//!   page n, and the list appended under the answer is exactly the pages read.
//!
//! The stop rule: the run stops when the page budget is spent (there is nothing
//! left to learn from) or when the model asks for a search the budget no longer
//! has. Either way the next step has no tools and must answer. A model that
//! decides it knows enough simply answers first.
//!
//! Unless `researchRequirement` (4 Dec review, on by default) makes the budget
//! a requirement: then the run stops only when both are spent, and an answer
//! written before that is sent back with what is left ([`requirement`]), until
//! a safety valve ends the run early and says why in its stop reason.

use crate::commands::{new_id, now_ts};
use crate::error::{AppError, AppResult};
use crate::llm::types::{Tool, ToolFunction};
use serde::{Serialize, Serializer};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

pub const DEFAULT_SEARCHES: i64 = 8;
pub const DEFAULT_FETCHES: i64 = 6;
pub const DEFAULT_EXCERPT_CHARS: usize = 1500;
/// The ceiling when the agent sets its own budget (`researchBudget: "auto"`,
/// the default): it may ask for less, never more.
pub const AUTO_SEARCHES: i64 = 20;
pub const AUTO_FETCHES: i64 = 15;
/// A budget past this is not "a small budget" any more, and a typo of 500
/// should not become 500 requests.
pub const MAX_BUDGET: i64 = 50;

/// The tools a research turn is limited to.
pub const TOOLS: [&str; 3] = ["smart_search", "smart_fetch", "research_note"];
/// A team lead's extra tool (0.23.3), served by [`crate::research_team`].
pub const SPLIT: &str = "research_split";

fn as_json<S: Serializer>(raw: &str, s: S) -> Result<S::Ok, S::Error> {
    serde_json::from_str::<Value>(raw).unwrap_or(Value::Array(vec![])).serialize(s)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ResearchRun {
    pub id: String,
    pub chat_id: String,
    pub turn_id: Option<String>,
    pub question: String,
    /// queued | running | done | stopped
    pub status: String,
    pub max_searches: i64,
    pub max_fetches: i64,
    pub searches: i64,
    pub fetches: i64,
    #[serde(serialize_with = "as_json")]
    pub queries: String,
    /// `[{n, url, title}]`, n from 1 in reading order.
    #[serde(serialize_with = "as_json")]
    pub sources: String,
    #[serde(serialize_with = "as_json")]
    pub sub_questions: String,
    /// `[{text, sources: [n]}]`
    #[serde(serialize_with = "as_json")]
    pub notes: String,
    /// `budget` (spent, or a search past it was refused), `answered`, `ended`
    /// (the turn stopped without an answer), `replaced` (re-armed before it ran).
    /// Under the requirement, a valve that let an early answer stand: `dry`,
    /// `stuck`, `nudges`, `limit` (see [`gate`]).
    pub stop_reason: Option<String>,
    pub answer_message_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    /// The agent sets its own budget, under the ceiling it started with.
    pub auto_budget: bool,
    /// Team research (0.23.3): the lead may split the question into parts.
    pub team: bool,
    /// A part's lead run; its own run lives in the part's sub-chat.
    pub parent_run_id: Option<String>,
    pub subchat_id: Option<String>,
    /// A lead run's parts, filled by [`get`] and [`list`].
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<ResearchRun>,
}

const COLS: &str = "id, chat_id, turn_id, question, status, max_searches, max_fetches, searches, fetches, \
                    queries, sources, sub_questions, notes, stop_reason, answer_message_id, created_at, updated_at, auto_budget, team, parent_run_id, subchat_id";

// ── Budget accounting ─────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Budget {
    pub searches: i64,
    pub fetches: i64,
    pub max_searches: i64,
    pub max_fetches: i64,
}

impl Budget {
    /// Spend one search, if there is one left.
    pub fn charge_search(&mut self) -> bool {
        if self.searches >= self.max_searches {
            return false;
        }
        self.searches += 1;
        true
    }

    /// Spend up to `wanted` page reads; returns how many were granted.
    pub fn charge_fetches(&mut self, wanted: usize) -> usize {
        let granted = (self.max_fetches - self.fetches).clamp(0, wanted as i64);
        self.fetches += granted;
        granted as usize
    }

    /// Every search made and every page read.
    pub fn met(&self) -> bool {
        self.searches >= self.max_searches && self.fetches >= self.max_fetches
    }

    /// The stop rule. Every page has been read, or the model asked for a search
    /// the budget did not have (`refused`). Under the requirement, only both.
    pub fn should_stop(&self, refused: bool, required: bool) -> bool {
        if required {
            return self.met();
        }
        refused || self.fetches >= self.max_fetches
    }

    /// "searches 3/8 · pages 2/6", the line the strip and every result show.
    pub fn line(&self) -> String {
        format!(
            "searches {}/{} · pages {}/{}",
            self.searches, self.max_searches, self.fetches, self.max_fetches
        )
    }
}

impl ResearchRun {
    pub fn budget(&self) -> Budget {
        Budget {
            searches: self.searches,
            fetches: self.fetches,
            max_searches: self.max_searches,
            max_fetches: self.max_fetches,
        }
    }
    fn list(raw: &str) -> Vec<Value> {
        serde_json::from_str(raw).unwrap_or_default()
    }
}

/// Same page, ignoring a fragment, a trailing slash or `index.html`, and the case of the scheme and host.
fn same_page(url: &str) -> String {
    crate::tools::web_util::page_key(url)
}

/// Whether a source is this page: the URL asked for, or where its redirects landed (sweep 34).
fn is_source(s: &Value, url: &str) -> bool {
    let key = same_page(url);
    ["url", "landed"].iter().any(|k| s[*k].as_str().is_some_and(|u| same_page(u) == key))
}

// ── Settings ──────────────────────────────────────────────────────────────────

async fn app_settings(db: &SqlitePool) -> Value {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
        .fetch_optional(db)
        .await
        .ok()
        .flatten();
    raw.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null)
}

/// Whether the agent sets its own budget: `researchBudget` is "auto" (the
/// default) or "fixed".
pub fn auto_from(settings: &Value) -> bool {
    settings.get("researchBudget").and_then(Value::as_str) != Some("fixed")
}

/// Whether a run with no say of its own is team research: `researchTeam`,
/// off by default (one agent, as before 0.23.3).
pub fn team_from(settings: &Value) -> bool {
    settings.get("researchTeam").and_then(Value::as_bool) == Some(true)
}

/// Whether the budget is a requirement: `researchRequirement`, on by default.
pub fn required_from(settings: &Value) -> bool {
    settings.get("researchRequirement").and_then(Value::as_bool) != Some(false)
}

pub async fn required(db: &SqlitePool) -> bool {
    required_from(&app_settings(db).await)
}

/// `researchSearches`, `researchFetches`, `researchExcerptChars`, with defaults.
pub fn defaults_from(settings: &Value) -> (i64, i64, usize) {
    let n = |k: &str, d: i64| settings.get(k).and_then(Value::as_i64).filter(|n| *n > 0).unwrap_or(d);
    (
        n("researchSearches", DEFAULT_SEARCHES).min(MAX_BUDGET),
        n("researchFetches", DEFAULT_FETCHES).min(MAX_BUDGET),
        n("researchExcerptChars", DEFAULT_EXCERPT_CHARS as i64).clamp(300, 8000) as usize,
    )
}

// ── Lifecycle ─────────────────────────────────────────────────────────────────

pub async fn get(db: &SqlitePool, id: &str) -> AppResult<ResearchRun> {
    let mut run = sqlx::query_as::<_, ResearchRun>(&format!("SELECT {COLS} FROM research_runs WHERE id = ?1"))
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("research run {id}")))?;
    run.parts = parts(db, &run).await;
    Ok(run)
}

/// A team run's parts, in the order they were split.
pub async fn parts(db: &SqlitePool, run: &ResearchRun) -> Vec<ResearchRun> {
    if !run.team {
        return vec![];
    }
    sqlx::query_as::<_, ResearchRun>(&format!(
        "SELECT {COLS} FROM research_runs WHERE parent_run_id = ?1 ORDER BY created_at, rowid"
    ))
    .bind(&run.id)
    .fetch_all(db)
    .await
    .unwrap_or_default()
}

/// A run by its id, for a caller reaching it from outside its chat: refused
/// while that chat is under a lock this caller has not opened, as the chat's
/// own routes are. Its question, notes and sources are the chat's words.
pub async fn get_open(db: &SqlitePool, id: &str) -> AppResult<ResearchRun> {
    let run = get(db, id).await?;
    crate::chat_lock::ensure_open(db, &run.chat_id).await?;
    Ok(run)
}

/// A chat's runs, newest first.
pub async fn list(db: &SqlitePool, chat_id: &str) -> AppResult<Vec<ResearchRun>> {
    let mut runs = sqlx::query_as::<_, ResearchRun>(&format!(
        "SELECT {COLS} FROM research_runs WHERE chat_id = ?1 ORDER BY created_at DESC, rowid DESC"
    ))
    .bind(chat_id)
    .fetch_all(db)
    .await?;
    for run in runs.iter_mut() {
        run.parts = parts(db, run).await;
    }
    Ok(runs)
}

/// The run this chat's turn is working on, if any.
pub async fn running(db: &SqlitePool, chat_id: &str) -> Option<ResearchRun> {
    sqlx::query_as::<_, ResearchRun>(&format!(
        "SELECT {COLS} FROM research_runs WHERE chat_id = ?1 AND status = 'running' ORDER BY created_at DESC LIMIT 1"
    ))
    .bind(chat_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
}

/// Arm a run for the chat's next turn. Budgets left out come from settings.
pub async fn start(
    db: &SqlitePool,
    chat_id: &str,
    question: &str,
    max_searches: Option<i64>,
    max_fetches: Option<i64>,
    team: Option<bool>,
    turn_live: bool,
) -> AppResult<ResearchRun> {
    let question = question.trim();
    if question.is_empty() {
        return Err(AppError::Invalid("a research run needs a question".into()));
    }
    let exists: Option<String> = sqlx::query_scalar("SELECT id FROM chats WHERE id = ?1")
        .bind(chat_id)
        .fetch_optional(db)
        .await?;
    if exists.is_none() {
        return Err(AppError::NotFound(format!("chat {chat_id}")));
    }
    if crate::study::study_project_for_chat(db, chat_id).await.is_some() {
        return Err(AppError::Invalid("a study project answers from its own sources, so it cannot research the web".into()));
    }
    if running(db, chat_id).await.is_some() {
        if turn_live {
            return Err(AppError::Invalid("this chat is already researching; wait for it to answer or stop it".into()));
        }
        close_interrupted(db, chat_id, "").await;
    }
    let settings = app_settings(db).await;
    // A caller naming its own budget gets exactly that; otherwise the setting.
    let auto = max_searches.is_none() && max_fetches.is_none() && auto_from(&settings);
    let (ds, df) = match defaults_from(&settings) {
        _ if auto => (AUTO_SEARCHES, AUTO_FETCHES),
        (s, f, _) => (s, f),
    };
    let budget = |v: Option<i64>, d: i64, what: &str| -> AppResult<i64> {
        match v {
            None => Ok(d),
            Some(n) if (1..=MAX_BUDGET).contains(&n) => Ok(n),
            Some(n) => Err(AppError::Invalid(format!("{what} must be 1-{MAX_BUDGET}, not {n}"))),
        }
    };
    let (ms, mf) = (budget(max_searches, ds, "searches")?, budget(max_fetches, df, "fetches")?);
    let team = team.unwrap_or_else(|| team_from(&settings));
    let now = now_ts();
    // Armed twice before a turn took it: the newer question wins.
    sqlx::query("UPDATE research_runs SET status = 'stopped', stop_reason = 'replaced', updated_at = ?2 WHERE chat_id = ?1 AND status = 'queued'")
        .bind(chat_id)
        .bind(now)
        .execute(db)
        .await?;
    let id = new_id();
    sqlx::query(
        "INSERT INTO research_runs (id, chat_id, question, max_searches, max_fetches, created_at, updated_at, auto_budget, team)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7, ?8)",
    )
    .bind(&id)
    .bind(chat_id)
    .bind(question)
    .bind(ms)
    .bind(mf)
    .bind(now)
    .bind(auto)
    .bind(team)
    .execute(db)
    .await?;
    get(db, &id).await
}

/// The question when `text` holds the `/research` command, with the word taken
/// out (anywhere a whole word, as the composer reads it). `None` without it.
pub fn take_command(text: &str) -> Option<String> {
    take_word(text, "/research")
}

/// `text` without the command `word` (`/research`, `/agents`) when it holds it
/// as a whole word, matched without case (`word` is lower case); `None` without it.
pub fn take_word(text: &str, word: &str) -> Option<String> {
    // ASCII lowercasing keeps byte offsets, so indexes into `lower` fit `text`.
    let lower = text.to_ascii_lowercase();
    let (mut out, mut at, mut from, mut found) = (String::new(), 0, 0, false);
    while let Some(i) = lower[from..].find(word).map(|i| i + from) {
        let end = i + word.len();
        let next = lower[end..].chars().next();
        if lower[..i].chars().next_back().map_or(true, char::is_whitespace) && next.map_or(true, char::is_whitespace) {
            out.push_str(&text[at..i]);
            at = end + usize::from(matches!(next, Some(' ' | '\t')));
            found = true;
        }
        from = end;
    }
    found.then(|| {
        out.push_str(&text[at..]);
        out.trim().to_string()
    })
}

/// A zone whose tool config says `"research": "always"` researches every message.
pub fn always(tool_config: &str) -> bool {
    serde_json::from_str::<Value>(tool_config).ok().and_then(|v| v.get("research")?.as_str().map(|s| s == "always"))
        == Some(true)
}

/// What a message about to be sent arms, whoever sent it — the composer, the
/// new-chat screen, a queued follow-up, the API. Without this, `/research` from
/// anywhere but the in-chat composer went to the model as typed, and a Claude
/// Code zone answered that no such skill was installed. `text` loses the word.
/// A zone that always researches arms a run unless the window already did.
pub async fn arm(db: &SqlitePool, chat_id: &str, text: &mut String, always: bool) -> AppResult<Option<ResearchRun>> {
    if let Some(question) = take_command(text) {
        if question.is_empty() {
            return Err(AppError::Invalid("type the question after /research".into()));
        }
        // `/research team <question>` (0.23.3): split across sub-agents.
        let (team, question) = match take_team(&question) {
            Some(q) => (Some(true), q),
            None => (None, question),
        };
        if question.is_empty() {
            return Err(AppError::Invalid("type the question after /research team".into()));
        }
        *text = question;
        return start(db, chat_id, text, None, None, team, false).await.map(Some);
    }
    let queued: Option<String> =
        sqlx::query_scalar("SELECT id FROM research_runs WHERE chat_id = ?1 AND status = 'queued' LIMIT 1")
            .bind(chat_id)
            .fetch_optional(db)
            .await?;
    // The continue after a usage limit (`limit_resume`) carries a stopped turn on; it is no question.
    if !always || text.trim().is_empty() || queued.is_some() || text == crate::limit_resume::CONTINUE_TEXT {
        return Ok(None);
    }
    // A chat that can't research (a study project) still gets its answer.
    Ok(start(db, chat_id, text, None, None, None, false).await.ok())
}

/// Whether the chat's armed run, about to be taken by the next turn, is team research.
pub async fn armed_team(db: &SqlitePool, chat_id: &str) -> bool {
    sqlx::query_scalar::<_, bool>("SELECT team FROM research_runs WHERE chat_id = ?1 AND status = 'queued' LIMIT 1")
        .bind(chat_id)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .unwrap_or(false)
}

/// The question without a leading word "team" (any case), when it has one:
/// `/research team <question>`. Only the first word counts.
pub fn take_team(question: &str) -> Option<String> {
    let (first, rest) = question.trim_start().split_once(char::is_whitespace)?;
    first.eq_ignore_ascii_case("team").then(|| rest.trim().to_string())
}

/// The turn about to run takes the chat's armed run, if it has one.
pub async fn begin(db: &SqlitePool, chat_id: &str, turn_id: &str) -> Option<ResearchRun> {
    close_interrupted(db, chat_id, turn_id).await;
    let id: Option<String> = sqlx::query_scalar(
        "UPDATE research_runs SET status = 'running', turn_id = ?2, updated_at = ?3
         WHERE id = (SELECT id FROM research_runs WHERE chat_id = ?1 AND status = 'queued' ORDER BY created_at DESC LIMIT 1)
         RETURNING id",
    )
    .bind(chat_id)
    .bind(turn_id)
    .bind(now_ts())
    .fetch_optional(db)
    .await
    .ok()
    .flatten();
    get(db, &id?).await.ok()
}

/// Close a run still marked running by a turn other than `turn_id` that is no
/// longer going: the app quit or crashed mid-research. Left open, it kept the
/// chat "researching" for good and turned its next plain message into a
/// research turn on the old budget. Only one turn runs per chat, so a new turn
/// (or a chat with none running) means any such run is over.
async fn close_interrupted(db: &SqlitePool, chat_id: &str, turn_id: &str) {
    let _ = sqlx::query(
        "UPDATE research_runs SET status = 'stopped', stop_reason = COALESCE(stop_reason, 'interrupted'), updated_at = ?3
         WHERE chat_id = ?1 AND status = 'running' AND turn_id IS NOT ?2",
    )
    .bind(chat_id)
    .bind(turn_id)
    .bind(now_ts())
    .execute(db)
    .await;
}

/// A turn ended without answering (stopped, failed): its run ends with it.
pub async fn end_turn(db: &SqlitePool, turn_id: &str) -> Option<ResearchRun> {
    let id: Option<String> = sqlx::query_scalar(
        "UPDATE research_runs SET status = 'stopped', stop_reason = COALESCE(stop_reason, 'ended'), updated_at = ?2
         WHERE turn_id = ?1 AND status = 'running' RETURNING id",
    )
    .bind(turn_id)
    .bind(now_ts())
    .fetch_optional(db)
    .await
    .ok()
    .flatten();
    forget_hits(id.as_deref()?);
    get(db, &id?).await.ok()
}

/// The turn could not start (or died before it began): the chat's open run ends
/// with the error as its `stop_reason` (`failed: <error>`), so neither the window
/// nor the API shows it researching for good.
pub async fn fail(db: &SqlitePool, chat_id: &str, error: &str) -> Option<ResearchRun> {
    let id: Option<String> = sqlx::query_scalar(
        "UPDATE research_runs SET status = 'stopped', stop_reason = ?2, updated_at = ?3
         WHERE chat_id = ?1 AND status IN ('queued', 'running') AND stop_reason IS NULL RETURNING id",
    )
    .bind(chat_id)
    .bind(format!("failed: {error}"))
    .bind(now_ts())
    .fetch_optional(db)
    .await
    .ok()
    .flatten();
    get(db, &id?).await.ok()
}

/// The user (or an agent) stops a run. A queued one never starts; a running
/// one has its budget closed, so the turn's next step writes the answer.
/// `turn_live`: whether the run's chat has a turn going; without one a running
/// run is left over from a quit, and stopping it closes it.
pub async fn stop(db: &SqlitePool, id: &str, turn_live: bool) -> AppResult<ResearchRun> {
    let run = get(db, id).await?;
    match run.status.as_str() {
        "queued" => {
            sqlx::query("UPDATE research_runs SET status = 'stopped', stop_reason = 'cancelled', updated_at = ?2 WHERE id = ?1")
                .bind(id)
                .bind(now_ts())
                .execute(db)
                .await?;
        }
        "running" if turn_live => set_stop(db, id, "budget").await?,
        "running" => close_interrupted(db, &run.chat_id, "").await,
        _ => {}
    }
    // A team lead's parts stop with it: each answers from what it has.
    for part in parts(db, &run).await.iter().filter(|p| p.status == "running") {
        set_stop(db, &part.id, "budget").await?;
    }
    get(db, id).await
}

async fn set_stop(db: &SqlitePool, id: &str, reason: &str) -> AppResult<()> {
    sqlx::query("UPDATE research_runs SET stop_reason = ?2, updated_at = ?3 WHERE id = ?1 AND stop_reason IS NULL")
        .bind(id)
        .bind(reason)
        .bind(now_ts())
        .execute(db)
        .await?;
    Ok(())
}

// ── The turn ──────────────────────────────────────────────────────────────────

/// A research turn's tools: search, read, and the notebook. Replaces whatever
/// the zone offers, so the budget is the only way to the web and nothing else
/// spends steps.
/// `split`: a team run's lead that has not split yet also gets `research_split`.
/// `searches`: the zone's own web searches from connected servers, charged like the built-in one.
pub fn apply(tools: &mut Vec<Tool>, split: bool, searches: Vec<Tool>) {
    tools.clear();
    tools.extend(searches);
    tools.push(crate::tools::smart_search::definition());
    tools.push(crate::tools::smart_fetch::definition());
    tools.push(note_definition());
    if split {
        tools.push(split_definition());
    }
}

/// The web searches from connected servers that the zone may already call, of `tools` and those
/// `tool_search` holds back. None in a study project, whose web is withheld.
pub async fn zone_searches(db: &SqlitePool, chat_id: &str, zone_id: &str, tools: &[Tool]) -> Vec<Tool> {
    if crate::study::study_project_for_chat(db, chat_id).await.is_some() {
        return Vec::new();
    }
    let held = if tools.iter().any(|t| t.function.name == crate::tools::tool_search::NAME) {
        crate::tools::tool_search::held(db, Some(zone_id)).await
    } else {
        Vec::new()
    };
    let mut out: Vec<Tool> = Vec::new();
    for t in tools.iter().chain(&held).filter(|t| crate::tools::smart_search::is_web_search(t)) {
        if !out.iter().any(|o| o.function.name == t.function.name) {
            out.push(t.clone());
        }
    }
    out
}

/// Added to the brief when the zone has web searches of its own.
pub fn searches_brief(names: &[String]) -> String {
    if names.is_empty() {
        return String::new();
    }
    let names: Vec<String> = names.iter().map(|n| format!("`{n}`")).collect();
    format!(
        "\n\nThis zone has a connected web search: {}. Use it for your searches, and smart_search only if it fails. \
         Each one costs a search from the same budget, and its results are leads too: read a page before you rely on it.",
        names.join(", ")
    )
}

/// Whether this run's turn is offered `research_split`: a team lead that has no parts yet.
pub async fn may_split(db: &SqlitePool, run: &ResearchRun) -> bool {
    run.team && run.parent_run_id.is_none() && parts(db, run).await.is_empty()
}

fn split_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: SPLIT.into(),
            description: "Split the question into 2-4 parts that don't overlap. Each part is researched by a \
                helper on its share of your budget, at most 3 at once; you get back their notes and one \
                numbered list of every page read, to reconcile into your answer. Call it once, first, \
                or skip it and research alone when the question doesn't divide."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "parts": {
                        "type": "array",
                        "minItems": 2,
                        "maxItems": 4,
                        "items": {
                            "type": "object",
                            "properties": {
                                "question": { "type": "string", "description": "What this helper finds out, standing on its own." },
                                "why": { "type": "string", "description": "What the answer needs it for." }
                            },
                            "required": ["question"]
                        }
                    }
                },
                "required": ["parts"]
            }),
        },
    }
}

fn note_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "research_note".into(),
            description: "Your research notebook. First call it with `sub_questions`: the 2-5 things the \
                answer depends on. After reading a page, call it with a `note` of what the page \
                establishes and the `sources` (page numbers) it came from. Notes cost nothing from \
                the budget and are what you write the answer from."
                .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "sub_questions": { "type": "array", "items": { "type": "string" }, "description": "Replaces the plan." },
                    "note": { "type": "string", "description": "One finding, in your own words." },
                    "sources": { "type": "array", "items": { "type": "integer" }, "description": "The page numbers the note rests on." },
                    "budget": {
                        "type": "object",
                        "properties": { "searches": { "type": "integer" }, "pages": { "type": "integer" } },
                        "description": "What this question needs, when the brief asks you to set it. Can only lower the budget."
                    }
                }
            }),
        },
    }
}

/// The instructions a research turn starts with.
/// `required`: `researchRequirement`, the budget is a requirement.
pub fn brief(run: &ResearchRun, required: bool) -> String {
    let base = solo_brief(run, required);
    if !run.team || run.parent_run_id.is_some() {
        return base;
    }
    format!(
        "{base}\n\nThis is team research: before step 2, call research_split with 2-4 parts that don't \
         overlap. Helpers research the parts on shares of the budget and you get their notes and \
         pages back, numbered for your answer. Then reconcile them: say where they disagree, fill a \
         real gap with what budget is left, and write the answer. If the question doesn't divide, \
         skip the split and research it yourself."
    )
}

fn solo_brief(run: &ResearchRun, required: bool) -> String {
    let stop = if required {
        "4. Make every search and read every page of the budget before you answer: this run requires them, \
         and an answer written sooner is sent back. Then write the answer."
    } else {
        "4. Stop as soon as your notes answer the question, or when the budget runs out, and write \
         the answer."
    };
    // A required run must spend its whole budget, so only a free one is told to skip what it knows.
    let known = if required { "" } else { " Search for what you don't already know or can't be sure of; a sub-question you can answer well from memory needs no search." };
    let size = if required { " The run requires all of it, so ask for what the question deserves." } else { "" };
    if run.auto_budget {
        return format!(
            "This is a research run on the question in the user's message. You set its budget: at most \
             {s} searches and {f} page reads, and spend only what the question needs.\n\nWork like this:\n\
             1. Call research_note with the sub_questions the answer depends on and your `budget` \
             ({{\"searches\": n, \"pages\": n}}). Size it to the question: one fact needs one or two \
             searches and a page or two; comparing options or surveying a field needs more. You can't raise it later.{size}\n\
             2. For each sub-question, smart_search, then smart_fetch the one or two most promising pages. \
             A page already read is never read again. Search snippets are leads, not sources: read a page \
             before you rely on it.{known}\n\
             3. After each page, research_note what it establishes, with its page number.\n\
             {stop} Cite each claim with the page's number in square brackets, e.g. [2]. A numbered \
             list of the pages you read is added under your answer for you, so do not write one.",
            s = run.max_searches,
            f = run.max_fetches,
            known = known,
        );
    }
    format!(
        "This is a research run on the question in the user's message, on a fixed budget: {s} \
         searches and {f} page reads.\n\nWork like this:\n\
         1. Call research_note with the sub_questions the answer depends on.\n\
         2. For each, smart_search, then smart_fetch the one or two most promising pages. Each page \
         you read is one of your {f}; a page already read is never read again. Search snippets are \
         leads, not sources: read a page before you rely on it.{known}\n\
         3. After each page, research_note what it establishes, with its page number.\n\
         {stop} Cite each claim with the page's number in square brackets, e.g. [2]. A numbered \
         list of the pages you read is added under your answer for you, so do not write one.",
        s = run.max_searches,
        f = run.max_fetches,
        known = known,
    )
}

/// Serve a research turn's call. `None` when the chat has no running run or
/// the tool is not one of its three: the plain tool then runs as usual.
pub async fn handle(db: &SqlitePool, chat_id: &str, name: &str, args: &Value) -> Option<(String, ResearchRun)> {
    if !TOOLS.contains(&name) {
        return None;
    }
    let run = running(db, chat_id).await?;
    let out = match name {
        "smart_search" => search(db, &run, args).await,
        "smart_fetch" => fetch(db, &run, args).await,
        _ => note(db, &run, args).await,
    };
    let out = out.unwrap_or_else(|e| json!({ "error": e.to_string() }).to_string());
    let run = get(db, &run.id).await.unwrap_or(run);
    Some((out, run))
}

/// A closed run (stopped, or its budget spent) serves no more web calls, not even
/// ones already in the step: Stop means nothing more is searched, read or charged.
fn closed(run: &ResearchRun) -> Option<String> {
    run.stop_reason.as_ref().map(|_| {
        json!({ "error": format!("The research is closed ({}): nothing more is searched or read, and this call was not charged. Write the answer now from your notes, citing pages by their [n].", run.budget().line()) })
            .to_string()
    })
}

/// The run's budget with one search spent (not yet recorded), or why there is none to spend.
async fn spend_search(db: &SqlitePool, run: &ResearchRun) -> AppResult<Result<Budget, String>> {
    if let Some(out) = closed(run) {
        return Ok(Err(out));
    }
    let mut b = run.budget();
    if !b.charge_search() {
        if !b.should_stop(true, required(db).await) {
            return Ok(Err(json!({
                "error": format!(
                    "Every search is made ({}), and the run still requires {} more page reads: read the most useful pages from the hits you have.",
                    b.line(),
                    b.max_fetches - b.fetches
                )
            })
            .to_string()));
        }
        set_stop(db, &run.id, "budget").await?;
        return Ok(Err(json!({
            "error": format!("The search budget is used up ({}), so the research is closed. Write the answer now from your notes, citing pages by their [n].", b.line())
        })
        .to_string()));
    }
    Ok(Ok(b))
}

async fn record_search(db: &SqlitePool, run: &ResearchRun, b: &Budget, query: &str) -> AppResult<()> {
    let mut queries = ResearchRun::list(&run.queries);
    queries.push(json!(query));
    sqlx::query("UPDATE research_runs SET searches = ?2, queries = ?3, updated_at = ?4 WHERE id = ?1")
        .bind(&run.id)
        .bind(b.searches)
        .bind(Value::Array(queries).to_string())
        .bind(now_ts())
        .execute(db)
        .await?;
    Ok(())
}

/// Before a connected server's search runs in a research turn: the refusal, if the run has no search for it.
pub async fn refuse_server_search(db: &SqlitePool, chat_id: &str) -> Option<(String, ResearchRun)> {
    let run = running(db, chat_id).await?;
    let out = match spend_search(db, &run).await {
        Ok(Ok(_)) => return None,
        Ok(Err(refusal)) => refusal,
        Err(e) => json!({ "error": e.to_string() }).to_string(),
    };
    Some((out, get(db, &run.id).await.unwrap_or(run)))
}

/// After it: charge it and say what is left. One that failed is not charged, like a page that could not be read.
pub async fn charge_server_search(db: &SqlitePool, chat_id: &str, args: &Value, out: String) -> (String, Option<ResearchRun>) {
    let Some(run) = running(db, chat_id).await else { return (out, None) };
    if crate::commands::tool_usage::result_is_error(&out) || out.starts_with("Tool reported an error") {
        return (out, None);
    }
    let Ok(Ok(b)) = spend_search(db, &run).await else { return (out, None) };
    let query = ["query", "q"].iter().find_map(|k| args.get(k)?.as_str()).unwrap_or("").trim();
    if let Err(e) = record_search(db, &run, &b, query).await {
        tracing::warn!("research: a search was not recorded: {e}");
    }
    let links = out
        .split(|c: char| c.is_whitespace() || "\"'<>()[]{}|\\`,".contains(c))
        .filter(|w| crate::tools::web_util::is_http_link(w));
    note_hits(&run.id, links);
    let run = get(db, &run.id).await.unwrap_or(run);
    // A result with pictures is a JSON list of parts, which a line after it would break.
    let out = if out.contains("\"image_url\"") { out } else { format!("{out}\n\n[Research budget: {}]", b.line()) };
    (out, Some(run))
}

async fn search(db: &SqlitePool, run: &ResearchRun, args: &Value) -> AppResult<String> {
    let b = match spend_search(db, run).await? {
        Ok(b) => b,
        Err(refusal) => return Ok(refusal),
    };
    let query = args.get("query").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let raw = crate::tools::smart_search::run(db, args).await?;
    let v: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    let failed = v.get("error").is_some_and(|e| !e.is_null());
    let read: Vec<Value> = ResearchRun::list(&run.sources);
    let hits: Vec<Value> = v
        .get("results")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .map(|r| {
                    let url = r.get("url").and_then(Value::as_str).unwrap_or("");
                    let mut hit = json!({ "title": r["title"], "url": url, "snippet": r["snippet"] });
                    if let Some(s) = read.iter().find(|s| is_source(s, url)) {
                        hit["read_as"] = s["n"].clone();
                    }
                    hit
                })
                .collect()
        })
        .unwrap_or_default();
    note_hits(&run.id, hits.iter().filter(|h| h.get("read_as").is_none()).filter_map(|h| h["url"].as_str()));
    // As a failed page read, a search no engine answered is free.
    let budget = if failed && hits.is_empty() {
        format!("{} (the failed search was not charged)", run.budget().line())
    } else {
        record_search(db, run, &b, &query).await?;
        b.line()
    };
    // `hits`, not `results`: these carry no citation number, and the window's
    // citation list reads `results`.
    let mut out = json!({ "query": query, "hits": hits, "budget": budget });
    // The engines' own reasons go with it: the error says "reasons per engine follow".
    for k in ["error", "note", "web_search", "for_the_user", "engine_failures", "partial_engine_failures"] {
        if let Some(e) = v.get(k) {
            out[k] = e.clone();
        }
    }
    Ok(out.to_string())
}

async fn fetch(db: &SqlitePool, run: &ResearchRun, args: &Value) -> AppResult<String> {
    if let Some(out) = closed(run) {
        return Ok(out);
    }
    let mut urls: Vec<String> = args
        .get("urls")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(|s| s.trim().to_string()).collect())
        .unwrap_or_default();
    if urls.is_empty() {
        urls.extend(args.get("url").and_then(Value::as_str).map(|s| s.trim().to_string()));
    }
    let mut results: Vec<Value> = Vec::new();
    // One that isn't a link is said so, uncharged, rather than dropped without a word.
    for u in urls.iter().filter(|u| !crate::tools::web_util::is_http_link(u)) {
        results.push(json!({ "url": u, "error": "not an absolute http(s) link, so it was not fetched (not charged)" }));
    }
    urls.retain(|u| crate::tools::web_util::is_http_link(u));
    if urls.is_empty() {
        return Ok(json!({ "error": "No valid URL supplied. Pass `urls` (array) or `url` (string) with absolute http(s) links.", "results": results }).to_string());
    }
    let mut sources = ResearchRun::list(&run.sources);
    let mut fresh: Vec<String> = Vec::new();
    for u in urls {
        if let Some(s) = sources.iter().find(|s| is_source(s, &u)) {
            results.push(json!({ "url": u, "already_read_as": s["n"], "note": "Already read: cite it by that number. Not fetched again, not charged." }));
        } else if !fresh.iter().any(|f| same_page(f) == same_page(&u)) {
            fresh.push(u);
        }
    }
    let mut b = run.budget();
    let granted = b.charge_fetches(fresh.len());
    for u in fresh.split_off(granted) {
        results.push(json!({ "url": u, "skipped": "The page budget is used up." }));
    }
    let (_, _, cap) = defaults_from(&app_settings(db).await);
    let cap = args.get("max_chars").and_then(Value::as_u64).map(|n| (n as usize).clamp(300, cap)).unwrap_or(cap);
    // The page is cut to what the call asks (its `query`, else the run's
    // sub-questions) and the question itself: a sub-question alone can miss
    // the words that name the subject, the question alone the detail.
    let narrow = match args.get("query").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        Some(q) => q.to_string(),
        None => ResearchRun::list(&run.sub_questions).iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "),
    };
    let focus = format!("{narrow} {}", run.question);
    let pages = futures_util::future::join_all(
        fresh.iter().map(|u| crate::tools::web_util::fetch_and_render(u, Some(&focus), cap, false, false)),
    )
    .await;
    // A page read that got nothing (an error status, binary, a timeout), or
    // landed on a page already read, is given back: only content is charged.
    for (u, page) in fresh.into_iter().zip(pages) {
        match page {
            Ok(p) => {
                if let Some(s) = sources.iter().find(|s| is_source(s, &p.final_url)) {
                    b.fetches -= 1;
                    results.push(json!({ "url": u, "already_read_as": s["n"], "note": "It redirects to a page already read: cite it by that number. Not charged." }));
                    continue;
                }
                let n = sources.len() + 1;
                let title = if p.title.trim().is_empty() { u.clone() } else { p.title.clone() };
                let mut source = json!({ "n": n, "url": u, "title": title });
                if same_page(&p.final_url) != same_page(&u) {
                    source["landed"] = json!(p.final_url);
                }
                sources.push(source);
                results.push(json!({ "ref": n, "url": u, "title": title, "excerpt": p.content, "truncated": p.truncated }));
            }
            Err(e) => {
                b.fetches -= 1;
                results.push(json!({ "url": u, "error": format!("{e} (nothing was read, so not charged)") }));
            }
        }
    }
    sqlx::query("UPDATE research_runs SET fetches = ?2, sources = ?3, updated_at = ?4 WHERE id = ?1")
        .bind(&run.id)
        .bind(b.fetches)
        .bind(Value::Array(sources).to_string())
        .bind(now_ts())
        .execute(db)
        .await?;
    if b.should_stop(false, required(db).await) {
        set_stop(db, &run.id, "budget").await?;
    }
    Ok(json!({
        "results": results,
        "budget": b.line(),
        "citation_instructions": "Each page read has a `ref` number for good: cite a claim it supports with that number in square brackets, e.g. [2]."
    })
    .to_string())
}

async fn note(db: &SqlitePool, run: &ResearchRun, args: &Value) -> AppResult<String> {
    let mut subs = ResearchRun::list(&run.sub_questions);
    let mut notes = ResearchRun::list(&run.notes);
    if let Some(list) = args.get("sub_questions").and_then(Value::as_array) {
        subs = list.iter().filter(|q| q.as_str().is_some_and(|s| !s.trim().is_empty())).cloned().collect();
    }
    // The agent's own budget: only ever lower, and never below what is spent.
    let (mut max_s, mut max_f) = (run.max_searches, run.max_fetches);
    // A Fixed budget is the user's: only an "Agent decides" run may move it.
    if let Some(b) = args.get("budget").filter(|_| run.auto_budget) {
        let lower = |want: Option<i64>, max: i64, spent: i64| want.map_or(max, |n| n.max(spent).max(1).min(max));
        max_s = lower(b.get("searches").and_then(Value::as_i64), max_s, run.searches);
        max_f = lower(b.get("pages").and_then(Value::as_i64), max_f, run.fetches);
    }
    if let Some(text) = args.get("note").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        let read = ResearchRun::list(&run.sources).len() as i64;
        let cited: Vec<i64> = args
            .get("sources")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_i64).filter(|n| (1..=read).contains(n)).collect())
            .unwrap_or_default();
        notes.push(json!({ "text": text.trim(), "sources": cited }));
    }
    sqlx::query(
        "UPDATE research_runs SET sub_questions = ?2, notes = ?3, updated_at = ?4, max_searches = ?5, max_fetches = ?6 WHERE id = ?1",
    )
    .bind(&run.id)
    .bind(Value::Array(subs.clone()).to_string())
    .bind(Value::Array(notes.clone()).to_string())
    .bind(now_ts())
    .bind(max_s)
    .bind(max_f)
    .execute(db)
    .await?;
    let budget = Budget { max_searches: max_s, max_fetches: max_f, ..run.budget() };
    Ok(json!({ "ok": true, "sub_questions": subs.len(), "notes": notes.len(), "budget": budget.line() }).to_string())
}

/// After a step: when the budget is spent, the note that turns the next step
/// into the answer. The caller withholds the tools.
pub async fn after_step(db: &SqlitePool, chat_id: &str) -> Option<String> {
    let run = running(db, chat_id).await?;
    (run.stop_reason.as_deref() == Some("budget")).then(|| {
        format!(
            "The research budget is spent ({}). Write the answer now from your notes, citing pages by their [n].",
            run.budget().line()
        )
    })
}

// ── The requirement (4 Dec review) ────────────────────────────────────────────

/// Early answers sent back in one turn before the run is let answer anyway.
pub const REQUIREMENT_NUDGES: usize = 8;
/// Searches in a row that turned up no page the run hadn't seen.
pub const DRY_SEARCHES: i64 = 3;

/// Per run: the hit URLs its searches turned up, and the searches in a row
/// that found none new. shortcut: in memory, not a column, so a restart forgets
/// it; a restart interrupts the run anyway.
static HITS: LazyLock<Mutex<HashMap<String, (HashSet<String>, i64)>>> = LazyLock::new(Default::default);

/// Record a search's unread hits; a search with none new (none at all, or only
/// pages seen before) is dry.
fn note_hits<'a>(run_id: &str, urls: impl Iterator<Item = &'a str>) {
    let mut all = HITS.lock().unwrap_or_else(|e| e.into_inner());
    let (seen, dry) = all.entry(run_id.to_string()).or_default();
    let mut fresh = false;
    for u in urls {
        fresh |= seen.insert(same_page(u));
    }
    *dry = if fresh { 0 } else { *dry + 1 };
}

fn dry(run_id: &str) -> i64 {
    HITS.lock().unwrap_or_else(|e| e.into_inner()).get(run_id).map_or(0, |(_, d)| *d)
}

fn forget_hits(run_id: &str) {
    HITS.lock().unwrap_or_else(|e| e.into_inner()).remove(run_id);
}

/// What the engine does with an answer the run wrote.
#[derive(Debug, PartialEq)]
pub enum Gate {
    Accept,
    /// Send it back with this note.
    Nudge(String),
    /// Let it stand, with this stop reason saying why the run ended early.
    Valve(&'static str),
}

/// The requirement's rule. `nudges`: answers already sent back this turn;
/// `spent_then`: searches + pages when the last one was; `final_step`: the
/// turn has no step left to research in.
pub fn gate(run: &ResearchRun, dry: i64, nudges: usize, spent_then: Option<i64>, final_step: bool) -> Gate {
    let b = run.budget();
    // A stop already decided (the budget spent, the user's Stop) stands.
    if run.stop_reason.is_some() || b.met() {
        return Gate::Accept;
    }
    if final_step {
        return Gate::Valve("limit");
    }
    if dry >= DRY_SEARCHES {
        return Gate::Valve("dry");
    }
    if spent_then == Some(b.searches + b.fetches) {
        return Gate::Valve("stuck");
    }
    if nudges >= REQUIREMENT_NUDGES {
        return Gate::Valve("nudges");
    }
    Gate::Nudge(requirement_note(run))
}

fn requirement_note(run: &ResearchRun) -> String {
    let b = run.budget();
    let left: Vec<String> = [(b.max_searches - b.searches, "search", "searches"), (b.max_fetches - b.fetches, "page read", "page reads")]
        .into_iter()
        .filter(|(n, ..)| *n > 0)
        .map(|(n, one, many)| format!("{n} {}", if n == 1 { one } else { many }))
        .collect();
    let made: Vec<String> = ResearchRun::list(&run.queries).iter().filter_map(Value::as_str).map(|q| format!("\"{q}\"")).collect();
    format!(
        "Not yet: this research run requires {} searches and {} page reads before it answers, and {} remain ({}). \
         Your answer was not accepted. Keep researching, then write the answer again. Spend what remains on:\n\
         - new angles: sub-questions and viewpoints your notes don't cover yet;\n\
         - follow-ups: what your notes left open, and where sources disagree;\n\
         - primary sources: the official documents, data and original papers behind the pages you've read.\n\
         {}Searches made so far, not to repeat: {}.",
        b.max_searches,
        b.max_fetches,
        left.join(" and "),
        b.line(),
        one_left(&b),
        if made.is_empty() { "none".to_string() } else { made.join(", ") },
    )
}

/// When only one of the two is left, what it is good for (4 Dec, real runs: a
/// model with its pages read thought more searches pointless).
fn one_left(b: &Budget) -> &'static str {
    if b.fetches >= b.max_fetches {
        "Every page is read, so use the searches to check your notes: newer figures, other sources that \
         confirm or contradict them, anything the pages missed. Cite only pages read, and say in the answer \
         where a search result disagrees with them.\n"
    } else if b.searches >= b.max_searches {
        "Every search is made, so read the most useful pages among the hits you haven't read.\n"
    } else {
        ""
    }
}

/// Under `researchRequirement`, an answer the running run wrote before making
/// its searches and reading its pages: the note that sends it back, and the
/// searches + pages spent now (the next call's `spent_then`), and the line the
/// draft is stored under ([`draft_marker`]). `None`: the answer stands; a valve
/// records why the run ended early.
pub async fn requirement(db: &SqlitePool, chat_id: &str, nudges: usize, spent_then: Option<i64>, final_step: bool) -> Option<(String, i64, String)> {
    if !required(db).await {
        return None;
    }
    let run = running(db, chat_id).await?;
    match gate(&run, dry(&run.id), nudges, spent_then, final_step) {
        Gate::Accept => None,
        Gate::Valve(why) => {
            let _ = set_stop(db, &run.id, why).await;
            None
        }
        Gate::Nudge(note) => Some((note, run.searches + run.fetches, draft_marker(&run.budget().line()))),
    }
}

/// Whether an answer written in the step about to start would be sent back, so
/// the window can stream it as a draft rather than as the answer. Read-only: the
/// same rule as [`requirement`] on the same inputs, which a step that ends in an
/// answer leaves unchanged (only tool calls move them).
pub async fn would_send_back(db: &SqlitePool, chat_id: &str, nudges: usize, spent_then: Option<i64>, final_step: bool) -> bool {
    if !required(db).await {
        return false;
    }
    let Some(run) = running(db, chat_id).await else { return false };
    matches!(gate(&run, dry(&run.id), nudges, spent_then, final_step), Gate::Nudge(_))
}

/// The first line of a sent-back draft, which is stored as hidden text under
/// it: the window shows it as one folded step, not a second answer, and the
/// model reads it back knowing it was a draft. The window's `DRAFT_MARKER`
/// (grouping.ts) parses this.
pub fn draft_marker(line: &str) -> String {
    format!("[Draft answer sent back at {line}: more research needed]")
}

/// The run's answer has been written: close the run and return the source
/// list to put under it, numbered as the pages were read.
pub async fn answer(db: &SqlitePool, chat_id: &str, message_id: &str) -> Option<(String, ResearchRun)> {
    let run = running(db, chat_id).await?;
    forget_hits(&run.id);
    sqlx::query(
        "UPDATE research_runs SET status = 'done', stop_reason = COALESCE(stop_reason, 'answered'),
         answer_message_id = ?2, updated_at = ?3 WHERE id = ?1",
    )
    .bind(&run.id)
    .bind(message_id)
    .bind(now_ts())
    .execute(db)
    .await
    .ok()?;
    let list = source_list(&ResearchRun::list(&run.sources));
    Some((list, get(db, &run.id).await.ok()?))
}

/// What a run that never wrote its answer had found: its notes and the pages it read.
pub async fn unfinished(db: &SqlitePool, chat_id: &str) -> Option<String> {
    let run = running(db, chat_id).await?;
    let notes: Vec<String> = ResearchRun::list(&run.notes)
        .iter()
        .filter_map(|n| {
            let cited: String = n["sources"].as_array().into_iter().flatten().map(|s| format!("[{s}]")).collect();
            Some(format!("- {} {cited}", n["text"].as_str()?).trim_end().to_string())
        })
        .collect();
    let sources = ResearchRun::list(&run.sources);
    if notes.is_empty() && sources.is_empty() {
        return None;
    }
    let mut out = if notes.is_empty() { String::new() } else { format!("**What it had noted**\n\n{}", notes.join("\n")) };
    if !sources.is_empty() {
        out.push_str(&source_list(&sources));
    }
    Some(out.trim_start().to_string())
}

/// The answer without a source list the model wrote at its end, so the one
/// appended (the pages actually read) is the only one. Only a trailing block
/// goes: a "Sources"/"References" heading line and, after it, nothing but entries
/// that name a page: a link, or a `[1]` before anything else. Anything else after
/// the heading ("- Red meat [1]"), and the block is the model's own content and stays.
pub fn without_own_sources(answer: &str) -> &str {
    let heading = |l: &str| {
        let t = l.trim().trim_start_matches('#').trim().trim_matches(['*', '_']).trim().trim_end_matches(':').trim();
        let t = t.trim_matches(['*', '_']).to_lowercase();
        matches!(t.as_str(), "sources" | "references" | "sources used" | "works cited" | "bibliography" | "citations")
    };
    let entry = |l: &str| {
        let t = l.trim().trim_start_matches(['-', '*', '•']).trim_start();
        let numbered = |n: &str| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit());
        t.contains("http://") || t.contains("https://") || t.strip_prefix('[').and_then(|t| t.split_once(']')).is_some_and(|(n, _)| numbered(n))
    };
    let lines: Vec<(usize, &str)> = answer.split_inclusive('\n').scan(0, |at, l| {
        let start = *at;
        *at += l.len();
        Some((start, l))
    }).collect();
    let Some(h) = lines.iter().rposition(|(_, l)| heading(l)) else { return answer };
    let rest: Vec<&str> = lines[h + 1..].iter().map(|(_, l)| *l).filter(|l| !l.trim().is_empty()).collect();
    if rest.is_empty() || !rest.iter().all(|l| entry(l)) {
        return answer;
    }
    answer[..lines[h].0].trim_end()
}

/// The block appended to the answer.
pub fn source_list(sources: &[Value]) -> String {
    if sources.is_empty() {
        return "\n\n*No pages were read, so nothing above is cited.*".into();
    }
    let lines: Vec<String> = sources
        .iter()
        .map(|s| {
            let title = s["title"].as_str().unwrap_or("").replace(['[', ']'], "").split_whitespace().collect::<Vec<_>>().join(" ");
            format!("- [{}] [{}]({})", s["n"], title, s["url"].as_str().unwrap_or(""))
        })
        .collect();
    format!("\n\n**Sources**\n\n{}", lines.join("\n"))
}

// ── Team research (0.23.3) ─────────────────────────────────────────────────────

/// How many parts a lead may split into.
pub const MIN_PARTS: usize = 2;
pub const MAX_PARTS: usize = 4;

/// Split what is left of a budget across `parts` helpers, the lead keeping one
/// share (and the remainder) to fill gaps: `(each part's share, the lead's)`.
/// The shares add up to `left`, so a team costs what one agent would. `None`
/// when there is not one each to give.
pub fn split_budget(left: i64, parts: usize) -> Option<(i64, i64)> {
    let k = parts as i64;
    if k == 0 || left < k {
        return None;
    }
    let share = (left / (k + 1)).max(1);
    Some((share, left - share * k))
}

/// Fold a part's pages into the lead's list: a page already there (by
/// `same_page`) keeps its number, a new one takes the next. Returns the old
/// number → the lead's number for every page of the part.
pub fn merge_sources(lead: &mut Vec<Value>, part: &[Value]) -> std::collections::HashMap<i64, i64> {
    let mut map = std::collections::HashMap::new();
    for s in part {
        let (Some(n), Some(url)) = (s["n"].as_i64(), s["url"].as_str()) else { continue };
        let landed = s["landed"].as_str();
        let at = match lead.iter().find(|l| is_source(l, url) || landed.is_some_and(|x| is_source(l, x))) {
            Some(l) => l["n"].as_i64().unwrap_or(0),
            None => {
                let next = lead.len() as i64 + 1;
                let mut kept = json!({ "n": next, "url": url, "title": s["title"] });
                if let Some(x) = landed {
                    kept["landed"] = json!(x);
                }
                lead.push(kept);
                next
            }
        };
        map.insert(n, at);
    }
    map
}

/// `[n]` citation marks in `text` moved to the lead's numbers. A mark the map
/// does not know is left as written.
pub fn renumber(text: &str, map: &std::collections::HashMap<i64, i64>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('[') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let close = rest.find(']').filter(|&j| j > 1 && rest[1..j].bytes().all(|b| b.is_ascii_digit()));
        match close.and_then(|j| Some((j, map.get(&rest[1..j].parse::<i64>().ok()?)?))) {
            Some((j, n)) => {
                out.push_str(&format!("[{n}]"));
                rest = &rest[j + 1..];
            }
            None => {
                out.push('[');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&pool).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c1', 't', 0, 0)")
            .execute(&pool)
            .await
            .unwrap();
        pool
    }

    #[tokio::test]
    async fn a_run_in_a_locked_chat_is_not_handed_out_by_its_id() {
        let db = pool().await;
        sqlx::query("INSERT INTO chats (id, title, parent_chat_id, created_at, updated_at) VALUES ('sub', 't', 'c1', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO research_runs (id, chat_id, question, max_searches, max_fetches, created_at, updated_at) VALUES ('r', 'sub', 'the secret', 1, 1, 0, 0)")
            .execute(&db).await.unwrap();
        assert_eq!(get_open(&db, "r").await.unwrap().question, "the secret");
        // Locking the parent covers the sub-agent's run, for a caller who has not unlocked it.
        sqlx::query("UPDATE chats SET lock_kind = 'app' WHERE id = 'c1'").execute(&db).await.unwrap();
        let held = crate::chat_lock::as_holder(crate::chat_lock::Holder::Nobody, get_open(&db, "r")).await;
        assert!(held.is_err());
        assert!(get(&db, "r").await.is_ok(), "the runner's own read is unchanged");
    }

    #[tokio::test]
    async fn a_run_that_never_answered_still_shows_what_it_found() {
        let db = pool().await;
        let add = |sources: &'static str, notes: &'static str| {
            sqlx::query("INSERT OR REPLACE INTO research_runs (id, chat_id, question, status, max_searches, max_fetches, sources, notes, created_at, updated_at) VALUES ('r', 'c1', 'q', 'running', 1, 1, ?1, ?2, 0, 0)")
                .bind(sources).bind(notes).execute(&db)
        };
        add("[]", "[]").await.unwrap();
        assert_eq!(unfinished(&db, "c1").await, None);
        add(r#"[{"n":1,"url":"https://a.org/","title":"A"}]"#, r#"[{"text":"It is blue.","sources":[1]},{"text":"Unsure why.","sources":[]}]"#).await.unwrap();
        assert_eq!(
            unfinished(&db, "c1").await.unwrap(),
            "**What it had noted**\n\n- It is blue. [1]\n- Unsure why.\n\n**Sources**\n\n- [1] [A](https://a.org/)"
        );
    }

    #[tokio::test]
    async fn a_search_that_did_not_work_costs_nothing() {
        let db = pool().await;
        sqlx::query("INSERT INTO research_runs (id, chat_id, question, status, max_searches, max_fetches, created_at, updated_at) VALUES ('rf', 'c1', 'q', 'running', 2, 1, 0, 0)")
            .execute(&db).await.unwrap();
        let run = get(&db, "rf").await.unwrap();
        let out = search(&db, &run, &json!({})).await.unwrap();
        assert!(out.contains("\"error\"") && out.contains("not charged"), "{out}");
        assert_eq!(get(&db, "rf").await.unwrap().searches, 0);
    }

    #[tokio::test]
    async fn a_connected_servers_search_spends_the_same_budget() {
        let db = pool().await;
        sqlx::query("INSERT INTO research_runs (id, chat_id, question, status, max_searches, max_fetches, created_at, updated_at) VALUES ('r', 'c1', 'q', 'running', 2, 1, 0, 0)")
            .execute(&db).await.unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"researchRequirement\":false}')").execute(&db).await.unwrap();
        let args = json!({ "query": "bicycles" });
        let found = || "1. Bicycle <https://a.org/b>".to_string();
        assert!(refuse_server_search(&db, "c1").await.is_none());
        let (_, run) = charge_server_search(&db, "c1", &args, "Tool reported an error: 500".into()).await;
        assert!(run.is_none() && get(&db, "r").await.unwrap().searches == 0, "a failed one is free");
        let (out, run) = charge_server_search(&db, "c1", &args, found()).await;
        assert!(out.ends_with("[Research budget: searches 1/2 · pages 0/1]"), "{out}");
        assert_eq!(run.unwrap().queries, r#"["bicycles"]"#);
        charge_server_search(&db, "c1", &args, found()).await;
        assert_eq!(dry("r"), 1, "the second found nothing new");
        let (out, run) = refuse_server_search(&db, "c1").await.expect("no search left");
        assert!(out.contains("budget is used up"), "{out}");
        assert_eq!(run.stop_reason.as_deref(), Some("budget"));
        assert!(refuse_server_search(&db, "none").await.is_none(), "no run, no say");
    }

    fn budget(s: i64, f: i64) -> Budget {
        Budget { searches: 0, fetches: 0, max_searches: s, max_fetches: f }
    }

    #[test]
    fn searches_are_charged_one_each_until_the_budget_is_used() {
        let mut b = budget(2, 5);
        assert!(b.charge_search());
        assert!(b.charge_search());
        assert!(!b.charge_search(), "a third search is refused");
        assert_eq!(b.searches, 2, "and is not charged");
        assert_eq!(b.line(), "searches 2/2 · pages 0/5");
    }

    #[test]
    fn page_reads_are_granted_up_to_what_is_left() {
        let mut b = budget(5, 3);
        assert_eq!(b.charge_fetches(2), 2);
        assert_eq!(b.charge_fetches(4), 1, "only one page was left");
        assert_eq!(b.charge_fetches(1), 0);
        assert_eq!(b.fetches, 3);
    }

    #[test]
    fn the_run_stops_when_the_pages_are_read_or_a_search_is_refused() {
        let mut b = budget(1, 2);
        assert!(!b.should_stop(false, false));
        b.charge_search();
        // Out of searches but with pages left: found pages can still be read.
        assert!(!b.should_stop(false, false));
        assert!(b.should_stop(true, false), "asking for one more search ends it");
        assert!(!b.should_stop(true, true), "unless the pages are required too");
        b.charge_fetches(2);
        assert!(b.should_stop(false, false), "every page read ends it");
        assert!(b.should_stop(false, true));
        // Required: every page read with searches left does not end it.
        let mut b = budget(3, 1);
        b.charge_fetches(1);
        assert!(b.should_stop(false, false) && !b.should_stop(false, true));
    }

    fn run_at(searches: i64, max_s: i64, fetches: i64, max_f: i64) -> ResearchRun {
        ResearchRun {
            id: "r".into(),
            chat_id: "c".into(),
            turn_id: None,
            question: "q".into(),
            status: "running".into(),
            max_searches: max_s,
            max_fetches: max_f,
            searches,
            fetches,
            queries: r#"["mtg formats", "mtg banned list"]"#.into(),
            sources: "[]".into(),
            sub_questions: "[]".into(),
            notes: "[]".into(),
            stop_reason: None,
            answer_message_id: None,
            created_at: 0,
            updated_at: 0,
            auto_budget: true,
            team: false,
            parent_run_id: None,
            subchat_id: None,
            parts: vec![],
        }
    }

    #[test]
    fn an_early_answer_is_sent_back_with_what_is_left() {
        // The 3 Dec run: done at searches 2/20 · pages 5/10.
        let run = run_at(2, 20, 5, 10);
        let Gate::Nudge(note) = gate(&run, 0, 0, None, false) else { panic!("an answer at 2/20 must be sent back") };
        assert!(note.contains("18 searches and 5 page reads remain"), "{note}");
        assert!(note.contains("\"mtg banned list\""), "the searches made, so they aren't repeated: {note}");
        assert!(note.contains("primary sources") && note.contains("new angles") && note.contains("follow-ups"));
        // Only what is left is named.
        let Gate::Nudge(note) = gate(&run_at(20, 20, 9, 10), 0, 0, None, false) else { panic!() };
        assert!(note.contains("and 1 page read remain"), "{note}");
        assert!(note.contains("Every search is made, so read"), "{note}");
        let Gate::Nudge(note) = gate(&run_at(4, 10, 8, 8), 0, 0, None, false) else { panic!() };
        assert!(note.contains("Every page is read, so use the searches to check your notes"), "{note}");
        assert!(!requirement_note(&run).contains("Every"), "both left: no such line");
        // The window parses this line (scripts/research-draft.test.mjs uses the same string).
        assert_eq!(
            draft_marker("searches 4/10 · pages 8/8"),
            "[Draft answer sent back at searches 4/10 · pages 8/8: more research needed]"
        );
        // Met, or a stop already decided: the answer stands.
        assert_eq!(gate(&run_at(20, 20, 10, 10), 0, 0, None, false), Gate::Accept);
        let stopped = ResearchRun { stop_reason: Some("budget".into()), ..run_at(2, 20, 5, 10) };
        assert_eq!(gate(&stopped, 0, 0, None, false), Gate::Accept);
    }

    #[test]
    fn a_free_run_is_told_not_to_search_what_it_knows_but_a_required_one_is_not() {
        let run = run_at(0, 20, 0, 10);
        assert!(solo_brief(&run, false).contains("answer well from memory"));
        assert!(!solo_brief(&run, true).contains("from memory"));
        let auto = ResearchRun { auto_budget: true, ..run };
        assert!(solo_brief(&auto, false).contains("answer well from memory"));
    }

    #[test]
    fn the_valves_let_an_early_answer_stand_and_say_why() {
        let run = run_at(14, 20, 6, 10);
        assert_eq!(gate(&run, 0, 0, None, true), Gate::Valve("limit"), "no step left");
        assert_eq!(gate(&run, DRY_SEARCHES, 0, None, false), Gate::Valve("dry"));
        assert!(matches!(gate(&run, DRY_SEARCHES - 1, 0, None, false), Gate::Nudge(_)));
        assert_eq!(gate(&run, 0, 1, Some(20), false), Gate::Valve("stuck"), "nothing spent since the last nudge");
        assert!(matches!(gate(&run, 0, 1, Some(18), false), Gate::Nudge(_)), "progress since: keep going");
        assert_eq!(gate(&run, 0, REQUIREMENT_NUDGES, Some(18), false), Gate::Valve("nudges"));
    }

    #[test]
    fn searches_that_find_nothing_new_run_dry() {
        let id = "dry-test";
        note_hits(id, ["https://a.example/", "https://b.example"].into_iter());
        assert_eq!(dry(id), 0);
        note_hits(id, ["https://a.example", "https://b.example/#x"].into_iter());
        assert_eq!(dry(id), 1, "the same pages again");
        note_hits(id, std::iter::empty());
        assert_eq!(dry(id), 2, "no results");
        note_hits(id, ["https://c.example"].into_iter());
        assert_eq!(dry(id), 0, "a new page resets it");
        forget_hits(id);
        assert_eq!(dry(id), 0);
    }

    #[test]
    fn the_requirement_is_on_unless_turned_off() {
        assert!(required_from(&Value::Null));
        assert!(required_from(&json!({ "researchRequirement": true })));
        assert!(!required_from(&json!({ "researchRequirement": false })));
    }

    #[test]
    fn budgets_come_from_settings_and_are_capped() {
        assert_eq!(defaults_from(&Value::Null), (DEFAULT_SEARCHES, DEFAULT_FETCHES, DEFAULT_EXCERPT_CHARS));
        assert_eq!(
            defaults_from(&json!({ "researchSearches": 500, "researchFetches": 3, "researchExcerptChars": 50 })),
            (MAX_BUDGET, 3, 300)
        );
    }

    #[test]
    fn a_source_list_the_model_wrote_goes_and_nothing_else_does() {
        let body = "Webb launched in 2021 [1] with a 6.5 m mirror [2].";
        for tail in [
            "\n\n**Sources**\n\n- [1] NASA\n- [2] ESA\n",
            "\n\n## References\n1. https://a.example/\n2. https://b.example/",
            "\n\nSources:\n[1] NASA launch page\n[2] ESA factsheet",
            "\n\n### Sources used\n\n* [NASA](https://a.example/)",
        ] {
            assert_eq!(without_own_sources(&format!("{body}{tail}")), body, "{tail:?}");
        }
        // Not a trailing list: prose after the heading, a heading with nothing
        // under it, the word in a sentence, no heading at all.
        for kept in [
            format!("{body}\n\n## Sources\n\nThe NASA pages disagreed on the date, so I used ESA's."),
            format!("{body}\n\nSources:"),
            format!("Sources say {body}\n- a point\n- another"),
            "Iron is in many foods.\n\n## Sources\n\n- Red meat [1]\n- Lentils [2]".into(),
            "Three to cite.\n\n## References\n\n1. The founder of the firm\n2. A past client".into(),
            format!("{body}\n\n- [1] a list item that is part of the answer"),
        ] {
            assert_eq!(without_own_sources(&kept), kept);
        }
    }

    #[test]
    fn the_source_list_numbers_pages_as_they_were_read() {
        let list = source_list(&[
            json!({ "n": 1, "url": "https://a.example/x", "title": "A\n\n [draft]" }),
            json!({ "n": 2, "url": "https://b.example/", "title": "B" }),
        ]);
        assert_eq!(list, "\n\n**Sources**\n\n- [1] [A draft](https://a.example/x)\n- [2] [B](https://b.example/)");
        assert_eq!(same_page("https://b.example/#top"), same_page("https://b.example"));
    }

    #[tokio::test]
    async fn by_default_the_agent_sets_its_own_budget_under_the_ceiling() {
        let db = pool().await;
        let run = start(&db, "c1", "How tall is Everest?", None, None, None, false).await.unwrap();
        assert!(run.auto_budget);
        assert_eq!((run.max_searches, run.max_fetches), (AUTO_SEARCHES, AUTO_FETCHES));
        assert!(brief(&run, false).contains("You set its budget"));
        assert!(brief(&run, true).contains("an answer written sooner is sent back"));
        assert!(!brief(&run, false).contains("sent back"));
        begin(&db, "c1", "t1").await.unwrap();
        let (_, r) = handle(&db, "c1", "research_note", &json!({ "sub_questions": ["height"], "budget": { "searches": 2, "pages": 1 } })).await.unwrap();
        assert_eq!((r.max_searches, r.max_fetches), (2, 1));
        // Asking for more later doesn't raise it; zero or less is one.
        let (out, r) = handle(&db, "c1", "research_note", &json!({ "budget": { "searches": 40, "pages": -3 } })).await.unwrap();
        assert_eq!((r.max_searches, r.max_fetches), (2, 1));
        assert!(out.contains("searches 0/2 · pages 0/1"), "{out}");

        // A caller naming a budget, or the fixed setting, gets the old fixed run.
        let named = start(&db, "c1", "q", Some(3), None, None, false).await.unwrap();
        assert!(!named.auto_budget);
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"researchBudget\":\"fixed\"}')").execute(&db).await.unwrap();
        let fixed = start(&db, "c1", "q", None, None, None, false).await.unwrap();
        assert_eq!((fixed.auto_budget, fixed.max_searches, fixed.max_fetches), (false, DEFAULT_SEARCHES, DEFAULT_FETCHES));
        assert!(!brief(&fixed, true).contains("You set its budget"));
        // And a fixed run's budget is not the agent's to move.
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c2', 't', 0, 0)").execute(&db).await.unwrap();
        let other = start(&db, "c2", "q", None, None, None, false).await.unwrap();
        assert!(!other.auto_budget);
        begin(&db, "c2", "t2").await.unwrap();
        let (_, r) = handle(&db, "c2", "research_note", &json!({ "budget": { "searches": 1, "pages": 1 } })).await.unwrap();
        assert_eq!((r.max_searches, r.max_fetches), (DEFAULT_SEARCHES, DEFAULT_FETCHES));
    }

    #[tokio::test]
    async fn a_turn_that_cannot_start_fails_the_run_and_stop_ends_one_that_never_began() {
        let db = pool().await;
        start(&db, "c1", "q", None, None, None, false).await.unwrap();
        let failed = fail(&db, "c1", "no model").await.unwrap();
        assert_eq!((failed.status.as_str(), failed.stop_reason.as_deref()), ("stopped", Some("failed: no model")));
        assert!(fail(&db, "c1", "again").await.is_none(), "nothing left open");
        // Stop on a run whose turn never began (queued) ends it, live or not.
        let run = start(&db, "c1", "q2", None, None, None, true).await.unwrap();
        let stopped = stop(&db, &run.id, true).await.unwrap();
        assert_eq!((stopped.status.as_str(), stopped.stop_reason.as_deref()), ("stopped", Some("cancelled")));
    }

    #[tokio::test]
    async fn a_run_is_armed_taken_by_the_next_turn_and_closed_by_its_answer() {
        let db = pool().await;
        assert!(start(&db, "c1", "  ", None, None, None, false).await.is_err());
        assert!(start(&db, "c1", "q", Some(0), None, None, false).await.is_err());
        let first = start(&db, "c1", "old question", None, None, None, false).await.unwrap();
        let run = start(&db, "c1", "Why is the sky blue?", Some(3), Some(2), None, false).await.unwrap();
        assert_eq!(get(&db, &first.id).await.unwrap().stop_reason.as_deref(), Some("replaced"));
        assert_eq!((run.status.as_str(), run.max_searches, run.max_fetches), ("queued", 3, 2));

        let taken = begin(&db, "c1", "t1").await.unwrap();
        assert_eq!((taken.id.as_str(), taken.status.as_str()), (run.id.as_str(), "running"));
        assert!(start(&db, "c1", "another", None, None, None, true).await.is_err(), "one run at a time");

        // Notes and the plan cost nothing.
        let (out, r) = handle(&db, "c1", "research_note", &json!({ "sub_questions": ["a", "b"] })).await.unwrap();
        assert!(out.contains("\"sub_questions\":2"));
        assert_eq!(r.budget().line(), "searches 0/3 · pages 0/2");
        // A tool outside the three is left to the plain dispatcher.
        assert!(handle(&db, "c1", "read", &json!({})).await.is_none());
        assert!(after_step(&db, "c1").await.is_none());

        // A stop request closes the budget: the next step answers.
        stop(&db, &run.id, true).await.unwrap();
        assert!(after_step(&db, "c1").await.unwrap().contains("spent"));
        // A call already in the step when Stop came is not served or charged.
        for (tool, args) in [("smart_search", json!({ "query": "late" })), ("smart_fetch", json!({ "url": "http://127.0.0.1:9/late" }))] {
            let (out, r) = handle(&db, "c1", tool, &args).await.unwrap();
            assert!(out.contains("research is closed") && out.contains("not charged"), "{tool}: {out}");
            assert_eq!(r.budget().line(), "searches 0/3 · pages 0/2", "{tool}");
        }
        let (list, done) = answer(&db, "c1", "m1").await.unwrap();
        assert!(list.contains("No pages were read"));
        assert_eq!((done.status.as_str(), done.stop_reason.as_deref(), done.answer_message_id.as_deref()), ("done", Some("budget"), Some("m1")));
        assert!(end_turn(&db, "t1").await.is_none(), "an answered run is not stopped again");
    }

    #[tokio::test]
    async fn a_step_knows_up_front_whether_its_answer_would_go_back() {
        let db = pool().await;
        assert!(!would_send_back(&db, "c1", 0, None, false).await, "no run");
        let run = start(&db, "c1", "q", Some(3), Some(2), None, false).await.unwrap();
        begin(&db, "c1", "t1").await.unwrap();
        // Under budget (the requirement is on by default): an answer now is a draft, and nothing is written.
        assert!(would_send_back(&db, "c1", 0, None, false).await);
        assert_eq!(get(&db, &run.id).await.unwrap().stop_reason, None);
        // The turn's last step, or no progress since the last send-back: it would stand.
        assert!(!would_send_back(&db, "c1", 0, None, true).await);
        assert!(!would_send_back(&db, "c1", 1, Some(0), false).await);
        // The same answer as the rule applied at the end of the step.
        assert!(requirement(&db, "c1", 0, None, false).await.is_some());
    }

    #[tokio::test]
    async fn a_run_left_running_by_a_quit_is_closed_not_carried_on() {
        let db = pool().await;
        start(&db, "c1", "q", None, None, None, false).await.unwrap();
        let run = begin(&db, "c1", "t1").await.unwrap();
        // The app quit mid-turn: no end_turn. Stopping it with no turn going closes it.
        let stopped = stop(&db, &run.id, false).await.unwrap();
        assert_eq!((stopped.status.as_str(), stopped.stop_reason.as_deref()), ("stopped", Some("interrupted")));

        // Or a new question with no turn going replaces it.
        start(&db, "c1", "q2", None, None, None, false).await.unwrap();
        begin(&db, "c1", "t2").await.unwrap();
        let again = start(&db, "c1", "q3", None, None, None, false).await.unwrap();
        assert_eq!(again.status, "queued");
        assert!(running(&db, "c1").await.is_none());

        let next = begin(&db, "c1", "t3").await.unwrap();
        assert_eq!(next.id, again.id);
        // t3 dies with the app too; t4, a plain message, takes nothing and closes it.
        assert!(begin(&db, "c1", "t4").await.is_none());
        assert!(running(&db, "c1").await.is_none(), "t3's run does not follow into t4");
    }

    /// A local site: `/p/<name>` is a page titled <name> with a long body.
    async fn site() -> String {
        use axum::{extract::Path, response::Html, routing::get, Router};
        let page = |name: String| {
            let body = format!("<p>{name} says the sky scatters blue light.</p>").repeat(200);
            Html(format!("<html><head><title>{name}</title></head><body><article>{body}</article></body></html>"))
        };
        let app = Router::new()
            .route("/p/:name", get(move |Path(name): Path<String>| async move { page(name) }))
            .route("/r/:name", get(|Path(name): Path<String>| async move { axum::response::Redirect::temporary(&format!("/p/{name}")) }))
            .route("/d/", get(move || async move { page("dir".into()) }))
            .route("/d/index.html", get(move || async move { page("dir".into()) }))
            .route("/missing", get(|| async { (axum::http::StatusCode::NOT_FOUND, "nope") }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn pages_are_read_once_numbered_in_order_capped_and_charged() {
        let db = pool().await;
        let base = site().await;
        let run = start(&db, "c1", "Why is the sky blue?", Some(4), Some(3), None, false).await.unwrap();
        begin(&db, "c1", "t1").await.unwrap();

        let (out, r) = handle(&db, "c1", "smart_fetch", &json!({ "urls": [format!("{base}/p/alpha"), format!("{base}/p/beta")] })).await.unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["results"][0]["ref"], 1);
        assert_eq!(v["results"][1]["ref"], 2);
        assert_eq!(v["results"][0]["title"], "alpha");
        assert!(v["results"][0]["excerpt"].as_str().unwrap().len() <= DEFAULT_EXCERPT_CHARS + 50, "the page is cut to the excerpt cap");
        assert_eq!(r.budget().line(), "searches 0/4 · pages 2/3");

        // The same page again (a trailing slash and a fragment are the same
        // page) is not fetched or charged; a new one takes the last read, and
        // the one after it is skipped.
        let (out, r) = handle(&db, "c1", "smart_fetch", &json!({ "urls": [
            format!("{base}/p/alpha/#x"), format!("{base}/p/gamma"), format!("{base}/p/delta")
        ] })).await.unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["results"][0]["already_read_as"], 1);
        assert!(v["results"][1]["skipped"].is_string(), "{out}");
        assert_eq!(v["results"][2]["ref"], 3);
        assert_eq!(r.fetches, 3);
        // Required (the default): searches are left, so the run goes on.
        assert_eq!(r.stop_reason, None, "searches left under the requirement");
        assert!(after_step(&db, "c1").await.is_none());
        // Without it, every page read stops the run.
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"researchRequirement\":false}')").execute(&db).await.unwrap();
        let (_, r) = handle(&db, "c1", "smart_fetch", &json!({ "urls": [format!("{base}/p/epsilon")] })).await.unwrap();
        assert_eq!(r.stop_reason.as_deref(), Some("budget"), "every page read: the run stops");
        assert!(after_step(&db, "c1").await.is_some());

        let (list, _) = answer(&db, "c1", "m1").await.unwrap();
        assert!(list.contains(&format!("- [1] [alpha]({base}/p/alpha)")), "{list}");
        assert!(list.contains(&format!("- [3] [gamma]({base}/p/gamma)")), "{list}");
        assert!(!list.contains("delta"));
        assert_eq!(get(&db, &run.id).await.unwrap().status, "done");
    }

    /// Sweep 34 calls (a), (c), (d): an empty read is given back; `/d/` and
    /// `/d/index.html` are one page; a redirect's landing page is the source too.
    #[tokio::test]
    async fn empty_reads_are_free_and_a_page_is_known_by_its_index_and_its_landing() {
        let db = pool().await;
        let base = site().await;
        start(&db, "c1", "Why is the sky blue?", Some(4), Some(5), None, false).await.unwrap();
        begin(&db, "c1", "t1").await.unwrap();
        let fetch = |urls: Vec<String>| {
            let db = db.clone();
            async move {
                let (out, r) = handle(&db, "c1", "smart_fetch", &json!({ "urls": urls })).await.unwrap();
                (serde_json::from_str::<Value>(&out).unwrap(), r)
            }
        };
        // (a) The 404 is not charged; (d) the redirect is read, with where it landed.
        let (v, r) = fetch(vec![format!("{base}/missing"), format!("{base}/r/alpha")]).await;
        assert!(v["results"][0]["error"].as_str().unwrap().contains("not charged"), "{v}");
        assert_eq!(v["results"][1]["ref"], 1);
        assert_eq!(r.budget().line(), "searches 0/4 · pages 1/5");
        let src = &ResearchRun::list(&r.sources)[0];
        assert_eq!((src["url"].as_str(), src["landed"].as_str()), (Some(&*format!("{base}/r/alpha")), Some(&*format!("{base}/p/alpha"))));
        // Either URL is the page read; (c) a directory and its index are one page.
        let (v, r) = fetch(vec![format!("{base}/p/alpha"), format!("{base}/d/")]).await;
        assert_eq!((v["results"][0]["already_read_as"].clone(), v["results"][1]["ref"].clone()), (json!(1), json!(2)), "{v}");
        let (v, _) = fetch(vec![format!("{base}/d/index.html")]).await;
        assert_eq!(v["results"][0]["already_read_as"], 2, "{v}");
        // A link that redirects to a page already read is given back.
        fetch(vec![format!("{base}/p/beta")]).await;
        let (v, r2) = fetch(vec![format!("{base}/r/beta")]).await;
        assert_eq!(v["results"][0]["already_read_as"], 3, "{v}");
        assert_eq!((r.fetches, r2.fetches), (2, 3));
        // A team part's page known by its landing keeps the lead's number.
        let mut lead = vec![json!({ "n": 1, "url": format!("{base}/p/alpha"), "title": "a" })];
        let map = merge_sources(&mut lead, &[json!({ "n": 1, "url": format!("{base}/r/alpha"), "landed": format!("{base}/p/alpha") })]);
        assert_eq!((map[&1], lead.len()), (1, 1));
    }

    #[tokio::test]
    async fn a_turn_that_ends_without_answering_stops_its_run() {
        let db = pool().await;
        start(&db, "c1", "q", None, None, None, false).await.unwrap();
        begin(&db, "c1", "t1").await.unwrap();
        let r = end_turn(&db, "t1").await.unwrap();
        assert_eq!((r.status.as_str(), r.stop_reason.as_deref()), ("stopped", Some("ended")));
        assert!(running(&db, "c1").await.is_none());
    }

    #[test]
    fn the_research_command_is_a_whole_word_anywhere() {
        assert_eq!(take_command("/research why is the sky blue").as_deref(), Some("why is the sky blue"));
        assert_eq!(take_command("tell me /Research  about\ttabs").as_deref(), Some("tell me  about\ttabs"));
        assert_eq!(take_command("/research").as_deref(), Some(""));
        assert_eq!(take_command("é /research x").as_deref(), Some("é x"));
        assert!(take_command("/researcher x").is_none());
        assert!(take_command("see a/research x").is_none());
        assert!(take_command("plain question").is_none());
    }

    #[test]
    fn a_zone_always_researches_only_when_its_config_says_so() {
        assert!(always(r#"{"research":"always"}"#));
        assert!(!always(r#"{"research":"never"}"#));
        assert!(!always("{}"));
        assert!(!always("not json"));
    }

    #[tokio::test]
    async fn a_message_arms_research_from_the_command_or_its_zone() {
        let db = pool().await;
        // `/research` from any sender arms a run and leaves the question as the message.
        let mut text = "/research why is the sky blue".to_string();
        let run = arm(&db, "c1", &mut text, false).await.unwrap().unwrap();
        assert_eq!((text.as_str(), run.question.as_str(), run.status.as_str()), ("why is the sky blue", "why is the sky blue", "queued"));
        let mut empty = "/research ".to_string();
        assert!(arm(&db, "c1", &mut empty, false).await.is_err());
        // An always-researching zone doesn't arm a second run over the window's.
        let mut q = "why is grass green".to_string();
        assert!(arm(&db, "c1", &mut q, true).await.unwrap().is_none());
        begin(&db, "c1", "t1").await.unwrap();
        end_turn(&db, "t1").await;
        // With none queued it arms one from the message; a plain zone never does.
        assert!(arm(&db, "c1", &mut q, false).await.unwrap().is_none());
        // The app's continue after a usage limit carries the stopped turn on; it is not a question.
        let mut cont = crate::limit_resume::CONTINUE_TEXT.to_string();
        assert!(arm(&db, "c1", &mut cont, true).await.unwrap().is_none());
        let r = arm(&db, "c1", &mut q, true).await.unwrap().unwrap();
        assert_eq!((r.question.as_str(), q.as_str()), ("why is grass green", "why is grass green"));
    }

    // ── Team research (0.23.3) ──

    #[test]
    fn the_budget_is_split_not_multiplied() {
        for (left, k) in [(20, 3), (15, 3), (8, 2), (3, 3), (4, 4), (50, 4)] {
            let (share, keep) = split_budget(left, k).unwrap();
            assert!(share >= 1, "every part gets something ({left}, {k})");
            assert_eq!(share * k as i64 + keep, left, "the shares add up to the budget ({left}, {k})");
        }
        assert_eq!(split_budget(20, 3), Some((5, 5)), "the lead keeps a share to fill gaps");
        assert_eq!(split_budget(2, 3), None, "not one each to give");
        assert_eq!(split_budget(5, 0), None);
    }

    #[test]
    fn merged_pages_are_deduplicated_and_renumbered() {
        let page = |n: i64, u: &str| json!({ "n": n, "url": u, "title": u });
        let mut lead = vec![page(1, "https://a.test/x")];
        let one = merge_sources(&mut lead, &[page(1, "https://b.test/"), page(2, "https://a.test/x#top")]);
        assert_eq!((one[&1], one[&2]), (2, 1), "a page the lead read keeps its number");
        let two = merge_sources(&mut lead, &[page(1, "https://c.test"), page(2, "https://b.test")]);
        assert_eq!((two[&1], two[&2]), (3, 2), "a page another part read keeps its number");
        let urls: Vec<_> = lead.iter().map(|s| (s["n"].as_i64().unwrap(), s["url"].as_str().unwrap())).collect();
        assert_eq!(urls, vec![(1, "https://a.test/x"), (2, "https://b.test/"), (3, "https://c.test")]);
        // A part's answer cites the lead's numbers; marks it never had are left alone.
        assert_eq!(renumber("Blue [1][2], see [9] and [x] or [].", &two), "Blue [3][2], see [9] and [x] or [].");
    }

    #[tokio::test]
    async fn team_research_is_off_by_default() {
        assert!(!team_from(&Value::Null));
        assert!(!team_from(&json!({ "researchTeam": false })));
        assert!(team_from(&json!({ "researchTeam": true })));
        let db = pool().await;
        let run = start(&db, "c1", "q", None, None, None, false).await.unwrap();
        assert!(!run.team && !armed_team(&db, "c1").await, "one agent, as before");
        assert!(!may_split(&db, &run).await, "and no split tool");
        let mut text = "/research team Why is the sky blue?".to_string();
        let run = arm(&db, "c1", &mut text, false).await.unwrap().unwrap();
        assert!(run.team && armed_team(&db, "c1").await, "/research team asks for it");
        assert_eq!(run.question, "Why is the sky blue?");
        assert!(may_split(&db, &run).await);
        // The setting turns it on for a run that doesn't say.
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"researchTeam\":true}')").execute(&db).await.unwrap();
        assert!(start(&db, "c1", "q", None, None, None, false).await.unwrap().team);
        assert!(!start(&db, "c1", "q", None, None, Some(false), false).await.unwrap().team, "a caller can still say no");
        assert_eq!(take_team("team"), None);
        assert_eq!(take_team("Teamwork matters"), None);
    }

    #[tokio::test]
    async fn a_lead_lists_its_parts_and_stops_them_with_it() {
        let db = pool().await;
        let lead = start(&db, "c1", "q", Some(9), Some(9), Some(true), false).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, parent_chat_id, created_at, updated_at) VALUES ('sub', 't', 'c1', 0, 0)").execute(&db).await.unwrap();
        let part = start(&db, "sub", "part", Some(2), Some(2), Some(false), false).await.unwrap();
        sqlx::query("UPDATE research_runs SET parent_run_id = ?1, subchat_id = 'sub', status = 'running' WHERE id = ?2")
            .bind(&lead.id).bind(&part.id).execute(&db).await.unwrap();
        let got = get(&db, &lead.id).await.unwrap();
        assert_eq!(got.parts.len(), 1);
        assert!(!may_split(&db, &got).await, "a lead splits once");
        assert_eq!(list(&db, "c1").await.unwrap()[0].parts.len(), 1, "the chat's list carries the parts");
        assert!(serde_json::to_value(&part).unwrap().get("parts").is_none(), "no empty parts on a plain run");
        stop(&db, &lead.id, true).await.unwrap();
        assert_eq!(get(&db, &part.id).await.unwrap().stop_reason.as_deref(), Some("budget"));
    }
}
