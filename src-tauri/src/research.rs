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

use crate::commands::{new_id, now_ts};
use crate::error::{AppError, AppResult};
use crate::llm::types::{Tool, ToolFunction};
use serde::{Serialize, Serializer};
use serde_json::{json, Value};
use sqlx::SqlitePool;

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
    pub stop_reason: Option<String>,
    pub answer_message_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    /// The agent sets its own budget, under the ceiling it started with.
    pub auto_budget: bool,
}

const COLS: &str = "id, chat_id, turn_id, question, status, max_searches, max_fetches, searches, fetches, \
                    queries, sources, sub_questions, notes, stop_reason, answer_message_id, created_at, updated_at, auto_budget";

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

    /// The stop rule. Every page has been read, or the model asked for a search
    /// the budget did not have (`refused`).
    pub fn should_stop(&self, refused: bool) -> bool {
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

/// Same page, ignoring a fragment and a trailing slash.
fn same_page(url: &str) -> String {
    url.split('#').next().unwrap_or(url).trim_end_matches('/').to_string()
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
    sqlx::query_as::<_, ResearchRun>(&format!("SELECT {COLS} FROM research_runs WHERE id = ?1"))
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("research run {id}")))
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
    Ok(sqlx::query_as::<_, ResearchRun>(&format!(
        "SELECT {COLS} FROM research_runs WHERE chat_id = ?1 ORDER BY created_at DESC, rowid DESC"
    ))
    .bind(chat_id)
    .fetch_all(db)
    .await?)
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
    let now = now_ts();
    // Armed twice before a turn took it: the newer question wins.
    sqlx::query("UPDATE research_runs SET status = 'stopped', stop_reason = 'replaced', updated_at = ?2 WHERE chat_id = ?1 AND status = 'queued'")
        .bind(chat_id)
        .bind(now)
        .execute(db)
        .await?;
    let id = new_id();
    sqlx::query(
        "INSERT INTO research_runs (id, chat_id, question, max_searches, max_fetches, created_at, updated_at, auto_budget)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6, ?7)",
    )
    .bind(&id)
    .bind(chat_id)
    .bind(question)
    .bind(ms)
    .bind(mf)
    .bind(now)
    .bind(auto)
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
        *text = question;
        return start(db, chat_id, text, None, None, false).await.map(Some);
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
    Ok(start(db, chat_id, text, None, None, false).await.ok())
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
pub fn apply(tools: &mut Vec<Tool>) {
    tools.clear();
    tools.push(crate::tools::smart_search::definition());
    tools.push(crate::tools::smart_fetch::definition());
    tools.push(note_definition());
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
pub fn brief(run: &ResearchRun) -> String {
    if run.auto_budget {
        return format!(
            "This is a research run on the question in the user's message. You set its budget: at most \
             {s} searches and {f} page reads, and spend only what the question needs.\n\nWork like this:\n\
             1. Call research_note with the sub_questions the answer depends on and your `budget` \
             ({{\"searches\": n, \"pages\": n}}). Size it to the question: one fact needs one or two \
             searches and a page or two; comparing options or surveying a field needs more. You can't raise it later.\n\
             2. For each sub-question, smart_search, then smart_fetch the one or two most promising pages. \
             A page already read is never read again. Search snippets are leads, not sources: read a page \
             before you rely on it.\n\
             3. After each page, research_note what it establishes, with its page number.\n\
             4. Stop as soon as your notes answer the question, or when the budget runs out, and write \
             the answer. Cite each claim with the page's number in square brackets, e.g. [2]. A numbered \
             list of the pages you read is added under your answer for you, so do not write one.",
            s = run.max_searches,
            f = run.max_fetches,
        );
    }
    format!(
        "This is a research run on the question in the user's message, on a fixed budget: {s} \
         searches and {f} page reads.\n\nWork like this:\n\
         1. Call research_note with the sub_questions the answer depends on.\n\
         2. For each, smart_search, then smart_fetch the one or two most promising pages. Each page \
         you read is one of your {f}; a page already read is never read again. Search snippets are \
         leads, not sources: read a page before you rely on it.\n\
         3. After each page, research_note what it establishes, with its page number.\n\
         4. Stop as soon as your notes answer the question, or when the budget runs out, and write \
         the answer. Cite each claim with the page's number in square brackets, e.g. [2]. A numbered \
         list of the pages you read is added under your answer for you, so do not write one.",
        s = run.max_searches,
        f = run.max_fetches,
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

async fn search(db: &SqlitePool, run: &ResearchRun, args: &Value) -> AppResult<String> {
    let mut b = run.budget();
    if !b.charge_search() {
        set_stop(db, &run.id, "budget").await?;
        return Ok(json!({
            "error": format!("The search budget is used up ({}). Read pages you have already found, or write the answer.", b.line())
        })
        .to_string());
    }
    let query = args.get("query").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let raw = crate::tools::smart_search::run(args).await?;
    let v: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    let read: Vec<Value> = ResearchRun::list(&run.sources);
    let hits: Vec<Value> = v
        .get("results")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .map(|r| {
                    let url = r.get("url").and_then(Value::as_str).unwrap_or("");
                    let mut hit = json!({ "title": r["title"], "url": url, "snippet": r["snippet"] });
                    if let Some(s) = read.iter().find(|s| same_page(s["url"].as_str().unwrap_or("")) == same_page(url)) {
                        hit["read_as"] = s["n"].clone();
                    }
                    hit
                })
                .collect()
        })
        .unwrap_or_default();
    let mut queries = ResearchRun::list(&run.queries);
    queries.push(json!(query));
    sqlx::query("UPDATE research_runs SET searches = ?2, queries = ?3, updated_at = ?4 WHERE id = ?1")
        .bind(&run.id)
        .bind(b.searches)
        .bind(Value::Array(queries).to_string())
        .bind(now_ts())
        .execute(db)
        .await?;
    // `hits`, not `results`: these carry no citation number, and the window's
    // citation list reads `results`.
    let mut out = json!({ "query": query, "hits": hits, "budget": b.line() });
    if let Some(e) = v.get("error") {
        out["error"] = e.clone();
    }
    Ok(out.to_string())
}

async fn fetch(db: &SqlitePool, run: &ResearchRun, args: &Value) -> AppResult<String> {
    let mut urls: Vec<String> = args
        .get("urls")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(|s| s.trim().to_string()).collect())
        .unwrap_or_default();
    if urls.is_empty() {
        urls.extend(args.get("url").and_then(Value::as_str).map(|s| s.trim().to_string()));
    }
    urls.retain(|u| u.starts_with("http://") || u.starts_with("https://"));
    if urls.is_empty() {
        return Ok(json!({ "error": "No valid URL supplied. Pass `urls` (array) or `url` (string) with absolute http(s) links." }).to_string());
    }
    let mut sources = ResearchRun::list(&run.sources);
    let mut results: Vec<Value> = Vec::new();
    let mut fresh: Vec<String> = Vec::new();
    for u in urls {
        if let Some(s) = sources.iter().find(|s| same_page(s["url"].as_str().unwrap_or("")) == same_page(&u)) {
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
    for (u, page) in fresh.into_iter().zip(pages) {
        match page {
            Ok(p) => {
                let n = sources.len() + 1;
                let title = if p.title.trim().is_empty() { u.clone() } else { p.title.clone() };
                sources.push(json!({ "n": n, "url": u, "title": title }));
                results.push(json!({ "ref": n, "url": u, "title": title, "excerpt": p.content, "truncated": p.truncated }));
            }
            Err(e) => results.push(json!({ "url": u, "error": e })),
        }
    }
    sqlx::query("UPDATE research_runs SET fetches = ?2, sources = ?3, updated_at = ?4 WHERE id = ?1")
        .bind(&run.id)
        .bind(b.fetches)
        .bind(Value::Array(sources).to_string())
        .bind(now_ts())
        .execute(db)
        .await?;
    if b.should_stop(false) {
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

/// The run's answer has been written: close the run and return the source
/// list to put under it, numbered as the pages were read.
pub async fn answer(db: &SqlitePool, chat_id: &str, message_id: &str) -> Option<(String, ResearchRun)> {
    let run = running(db, chat_id).await?;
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

/// The answer without a source list the model wrote at its end, so the one
/// appended (the pages actually read) is the only one. Only a trailing block
/// goes: a "Sources"/"References" heading line and, after it, nothing but list
/// entries or links. Anything else after the heading, and the block is the
/// model's own content and stays.
pub fn without_own_sources(answer: &str) -> &str {
    let heading = |l: &str| {
        let t = l.trim().trim_start_matches('#').trim().trim_matches(['*', '_']).trim().trim_end_matches(':').trim();
        let t = t.trim_matches(['*', '_']).to_lowercase();
        matches!(t.as_str(), "sources" | "references" | "sources used" | "works cited" | "bibliography" | "citations")
    };
    let entry = |l: &str| {
        let t = l.trim();
        t.starts_with(['-', '*', '•', '['])
            || t.split_once(['.', ')']).is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
            || t.starts_with("http://")
            || t.starts_with("https://")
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
            let title = s["title"].as_str().unwrap_or("").replace(['[', ']'], "");
            format!("- [{}] [{}]({})", s["n"], title, s["url"].as_str().unwrap_or(""))
        })
        .collect();
    format!("\n\n**Sources**\n\n{}", lines.join("\n"))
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
        assert!(!b.should_stop(false));
        b.charge_search();
        // Out of searches but with pages left: found pages can still be read.
        assert!(!b.should_stop(false));
        assert!(b.should_stop(true), "asking for one more search ends it");
        b.charge_fetches(2);
        assert!(b.should_stop(false), "every page read ends it");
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
            format!("{body}\n\n- [1] a list item that is part of the answer"),
        ] {
            assert_eq!(without_own_sources(&kept), kept);
        }
    }

    #[test]
    fn the_source_list_numbers_pages_as_they_were_read() {
        let list = source_list(&[
            json!({ "n": 1, "url": "https://a.example/x", "title": "A [draft]" }),
            json!({ "n": 2, "url": "https://b.example/", "title": "B" }),
        ]);
        assert_eq!(list, "\n\n**Sources**\n\n- [1] [A draft](https://a.example/x)\n- [2] [B](https://b.example/)");
        assert_eq!(same_page("https://b.example/#top"), same_page("https://b.example"));
    }

    #[tokio::test]
    async fn by_default_the_agent_sets_its_own_budget_under_the_ceiling() {
        let db = pool().await;
        let run = start(&db, "c1", "How tall is Everest?", None, None, false).await.unwrap();
        assert!(run.auto_budget);
        assert_eq!((run.max_searches, run.max_fetches), (AUTO_SEARCHES, AUTO_FETCHES));
        assert!(brief(&run).contains("You set its budget"));
        begin(&db, "c1", "t1").await.unwrap();
        let (_, r) = handle(&db, "c1", "research_note", &json!({ "sub_questions": ["height"], "budget": { "searches": 2, "pages": 1 } })).await.unwrap();
        assert_eq!((r.max_searches, r.max_fetches), (2, 1));
        // Asking for more later doesn't raise it; zero or less is one.
        let (out, r) = handle(&db, "c1", "research_note", &json!({ "budget": { "searches": 40, "pages": -3 } })).await.unwrap();
        assert_eq!((r.max_searches, r.max_fetches), (2, 1));
        assert!(out.contains("searches 0/2 · pages 0/1"), "{out}");

        // A caller naming a budget, or the fixed setting, gets the old fixed run.
        let named = start(&db, "c1", "q", Some(3), None, false).await.unwrap();
        assert!(!named.auto_budget);
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"researchBudget\":\"fixed\"}')").execute(&db).await.unwrap();
        let fixed = start(&db, "c1", "q", None, None, false).await.unwrap();
        assert_eq!((fixed.auto_budget, fixed.max_searches, fixed.max_fetches), (false, DEFAULT_SEARCHES, DEFAULT_FETCHES));
        assert!(!brief(&fixed).contains("You set its budget"));
        // And a fixed run's budget is not the agent's to move.
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c2', 't', 0, 0)").execute(&db).await.unwrap();
        let other = start(&db, "c2", "q", None, None, false).await.unwrap();
        assert!(!other.auto_budget);
        begin(&db, "c2", "t2").await.unwrap();
        let (_, r) = handle(&db, "c2", "research_note", &json!({ "budget": { "searches": 1, "pages": 1 } })).await.unwrap();
        assert_eq!((r.max_searches, r.max_fetches), (DEFAULT_SEARCHES, DEFAULT_FETCHES));
    }

    #[tokio::test]
    async fn a_run_is_armed_taken_by_the_next_turn_and_closed_by_its_answer() {
        let db = pool().await;
        assert!(start(&db, "c1", "  ", None, None, false).await.is_err());
        assert!(start(&db, "c1", "q", Some(0), None, false).await.is_err());
        let first = start(&db, "c1", "old question", None, None, false).await.unwrap();
        let run = start(&db, "c1", "Why is the sky blue?", Some(3), Some(2), false).await.unwrap();
        assert_eq!(get(&db, &first.id).await.unwrap().stop_reason.as_deref(), Some("replaced"));
        assert_eq!((run.status.as_str(), run.max_searches, run.max_fetches), ("queued", 3, 2));

        let taken = begin(&db, "c1", "t1").await.unwrap();
        assert_eq!((taken.id.as_str(), taken.status.as_str()), (run.id.as_str(), "running"));
        assert!(start(&db, "c1", "another", None, None, true).await.is_err(), "one run at a time");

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
        let (list, done) = answer(&db, "c1", "m1").await.unwrap();
        assert!(list.contains("No pages were read"));
        assert_eq!((done.status.as_str(), done.stop_reason.as_deref(), done.answer_message_id.as_deref()), ("done", Some("budget"), Some("m1")));
        assert!(end_turn(&db, "t1").await.is_none(), "an answered run is not stopped again");
    }

    #[tokio::test]
    async fn a_run_left_running_by_a_quit_is_closed_not_carried_on() {
        let db = pool().await;
        start(&db, "c1", "q", None, None, false).await.unwrap();
        let run = begin(&db, "c1", "t1").await.unwrap();
        // The app quit mid-turn: no end_turn. Stopping it with no turn going closes it.
        let stopped = stop(&db, &run.id, false).await.unwrap();
        assert_eq!((stopped.status.as_str(), stopped.stop_reason.as_deref()), ("stopped", Some("interrupted")));

        // Or a new question with no turn going replaces it.
        start(&db, "c1", "q2", None, None, false).await.unwrap();
        begin(&db, "c1", "t2").await.unwrap();
        let again = start(&db, "c1", "q3", None, None, false).await.unwrap();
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
        let app = Router::new().route(
            "/p/:name",
            get(|Path(name): Path<String>| async move {
                let body = format!("<p>{name} says the sky scatters blue light.</p>").repeat(200);
                Html(format!("<html><head><title>{name}</title></head><body><article>{body}</article></body></html>"))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn pages_are_read_once_numbered_in_order_capped_and_charged() {
        let db = pool().await;
        let base = site().await;
        let run = start(&db, "c1", "Why is the sky blue?", Some(4), Some(3), false).await.unwrap();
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
        assert_eq!(r.stop_reason.as_deref(), Some("budget"), "every page read: the run stops");
        assert!(after_step(&db, "c1").await.is_some());

        let (list, _) = answer(&db, "c1", "m1").await.unwrap();
        assert!(list.contains(&format!("- [1] [alpha]({base}/p/alpha)")), "{list}");
        assert!(list.contains(&format!("- [3] [gamma]({base}/p/gamma)")), "{list}");
        assert!(!list.contains("delta"));
        assert_eq!(get(&db, &run.id).await.unwrap().status, "done");
    }

    #[tokio::test]
    async fn a_turn_that_ends_without_answering_stops_its_run() {
        let db = pool().await;
        start(&db, "c1", "q", None, None, false).await.unwrap();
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
}
