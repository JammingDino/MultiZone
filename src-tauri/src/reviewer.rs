//! The optional reviewer (0.24, BL2 §2).
//!
//! Off unless a project (or the app default, `reviewDefault`) turns it on.
//! When on, each agent response that actually changed files is checked once,
//! in the background, by a read-only agent: read, grep and glob, nothing that
//! writes, no sub-agents. It runs as a sub-chat of the chat on a one-off agent
//! spec, so it uses every provider the app can talk to and its usage counts
//! like any turn. It is silent when it finds nothing (its sub-chat is deleted
//! then); when it finds something, a card under the response lists the
//! findings and offers the prompt it would send to fix them. That prompt goes
//! into the composer for the user to read and send: nothing is fixed here.
//!
//! What is never reviewed: a response that changed nothing, sub-agent turns
//! (the reviewer's own included), perspective and consult lanes, research
//! runs, plan mode, and stopped or failed turns. A leader's turn is one
//! response, so only its final answer is reviewed, once.

use crate::commands::messages::{EngineCtx, InputPart, StreamSink};
use crate::commands::{new_id, now_ts};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{json, Value};
use sqlx::SqlitePool;

/// The reviewer's setting: on a project (`projects.review`, None inherits)
/// and as app_settings `reviewDefault`. No provider means the answering zone's
/// provider; no model means that provider's side model (the provider's default
/// model when a provider is chosen).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReviewSetting {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

impl ReviewSetting {
    fn parse(raw: &str) -> Option<Self> {
        serde_json::from_str(raw).ok()
    }
}

/// Validate a project's `review` as sent (an object, or its JSON string) and
/// return it as stored. A provider that does not exist is refused.
pub async fn check_setting(db: &SqlitePool, v: &Value) -> Result<String, String> {
    let v = match v {
        Value::String(s) => serde_json::from_str(s).map_err(|e| format!("review is not valid JSON: {e}"))?,
        v => v.clone(),
    };
    let mut s: ReviewSetting = serde_json::from_value(v).map_err(|e| {
        format!("review: {e}. Shape: {{\"enabled\": bool, \"providerId\"?: id from GET /api/providers, \"model\"?: string}}")
    })?;
    let blank = |o: Option<String>| o.map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    s.provider_id = blank(s.provider_id);
    s.model = blank(s.model);
    if let Some(pid) = &s.provider_id {
        let found: Option<String> = sqlx::query_scalar("SELECT id FROM providers WHERE id = ?1")
            .bind(pid)
            .fetch_optional(db)
            .await
            .map_err(|e| e.to_string())?;
        if found.is_none() {
            return Err(format!("review.providerId: no provider `{pid}` (GET /api/providers)"));
        }
    }
    Ok(serde_json::to_string(&s).unwrap_or_default())
}

/// The setting that applies to a chat: its project's when that is set, else
/// the app default, else off.
pub async fn setting_for_chat(db: &SqlitePool, chat_id: &str) -> ReviewSetting {
    let project: Option<String> = sqlx::query_scalar(
        "SELECT p.review FROM chats c JOIN projects p ON p.id = c.project_id WHERE c.id = ?1",
    )
    .bind(chat_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
    .flatten();
    if let Some(s) = project.as_deref().and_then(ReviewSetting::parse) {
        return s;
    }
    sqlx::query_scalar::<_, String>("SELECT value FROM settings WHERE key = 'app_settings'")
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| serde_json::from_value(v.get("reviewDefault")?.clone()).ok())
        .unwrap_or_default()
}

// ── When it runs ──────────────────────────────────────────────────────────────

/// What the end of one participant's turn knows about itself.
#[derive(Debug, Clone, Copy, Default)]
pub struct Turn {
    /// A perspective zone or a consult lane, not the chat's own answer.
    pub lane: bool,
    /// Another agent drove it: a sub-agent, or the reviewer itself.
    pub agent_driven: bool,
    pub research: bool,
    /// Ended normally: not stopped, not failed.
    pub finished: bool,
    /// Files the response changed (`turn_changes`), however many.
    pub changed_files: usize,
}

/// Whether a turn's response is one the reviewer looks at, before the setting
/// and the chat (sub-chat, plan mode) are read.
pub fn should_review(t: &Turn) -> bool {
    t.finished && t.changed_files > 0 && !t.lane && !t.agent_driven && !t.research
}

/// Called once at the end of every participant turn. Starts the review in the
/// background when the turn qualifies; never blocks the turn.
pub fn after_turn(ctx: &EngineCtx, sink: &StreamSink, chat_id: &str, turn_id: &str, turn: Turn) {
    if !should_review(&turn) {
        return;
    }
    let (ctx, sink, chat_id, turn_id) = (ctx.clone(), sink.clone(), chat_id.to_string(), turn_id.to_string());
    tokio::spawn(crate::chat_lock::carry(async move {
        if let Err(e) = run(&ctx, &sink, &chat_id, &turn_id).await {
            tracing::warn!("review of turn {turn_id} failed: {e}");
        }
    }));
}

/// A chat whose responses are never reviewed whatever the setting: a
/// sub-chat (an agent's, or a reviewer's), or one in plan mode.
async fn chat_excluded(db: &SqlitePool, chat_id: &str) -> bool {
    let row: Option<(Option<String>, bool)> =
        sqlx::query_as("SELECT initiated_by_zone_id, plan_mode FROM chats WHERE id = ?1")
            .bind(chat_id)
            .fetch_optional(db)
            .await
            .ok()
            .flatten();
    match row {
        Some((sub, plan)) => sub.is_some() || plan,
        None => true,
    }
}

// ── Reviews ───────────────────────────────────────────────────────────────────

fn as_json<S: Serializer>(raw: &str, s: S) -> Result<S::Ok, S::Error> {
    serde_json::from_str::<Value>(raw).unwrap_or(Value::Array(vec![])).serialize(s)
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub id: String,
    pub chat_id: String,
    pub turn_id: String,
    /// The response's last message, which the card sits under.
    pub message_id: Option<String>,
    /// running | ok | issues | failed
    pub status: String,
    /// `[{severity: high|medium|low, file?, line?, text}]`
    #[serde(serialize_with = "as_json")]
    pub findings: String,
    /// What Fix puts in the composer; set when the status is `issues`.
    pub fix_prompt: Option<String>,
    pub error: Option<String>,
    /// The reviewer's sub-chat, kept when it found something.
    pub subchat_id: Option<String>,
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub dismissed: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

const COLS: &str = "id, chat_id, turn_id, message_id, status, findings, fix_prompt, error, subchat_id, \
                    provider_id, model, dismissed, created_at, updated_at";

pub async fn list(db: &SqlitePool, chat_id: &str) -> AppResult<Vec<Review>> {
    Ok(sqlx::query_as::<_, Review>(&format!(
        "SELECT {COLS} FROM reviews WHERE chat_id = ?1 ORDER BY created_at DESC, rowid DESC"
    ))
    .bind(chat_id)
    .fetch_all(db)
    .await?)
}

pub async fn get(db: &SqlitePool, id: &str) -> AppResult<Review> {
    sqlx::query_as::<_, Review>(&format!("SELECT {COLS} FROM reviews WHERE id = ?1"))
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("review {id}")))
}

/// Hide a review's card. The review stays listed, marked dismissed.
pub async fn dismiss(db: &SqlitePool, id: &str) -> AppResult<Review> {
    sqlx::query("UPDATE reviews SET dismissed = 1, updated_at = ?1 WHERE id = ?2")
        .bind(now_ts())
        .bind(id)
        .execute(db)
        .await?;
    get(db, id).await
}

/// Claim the turn's one review. `None` when it already has one: the UNIQUE
/// turn is what keeps it to once per response.
async fn claim(db: &SqlitePool, chat_id: &str, turn_id: &str, message_id: Option<&str>) -> AppResult<Option<String>> {
    let id = new_id();
    let now = now_ts();
    let done = sqlx::query(
        "INSERT OR IGNORE INTO reviews (id, chat_id, turn_id, message_id, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
    )
    .bind(&id)
    .bind(chat_id)
    .bind(turn_id)
    .bind(message_id)
    .bind(now)
    .execute(db)
    .await?;
    Ok((done.rows_affected() == 1).then_some(id))
}

// ── The reviewer's reply ──────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub severity: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
    pub text: String,
}

/// The reply, read tolerantly: thinking stripped, a code fence or prose around
/// the object ignored. A reply with no readable object is an error ("could not
/// review"), never "ok". Only high and medium findings make it `issues`.
pub fn parse_reply(raw: &str) -> Result<(bool, Vec<Finding>), String> {
    let text = crate::llm::thinking::strip_thinking_of_reply(raw);
    let (Some(a), Some(b)) = (text.find('{'), text.rfind('}')) else {
        return Err("the reviewer's reply had no JSON object".into());
    };
    if b < a {
        return Err("the reviewer's reply had no JSON object".into());
    }
    let v: Value = serde_json::from_str(&text[a..=b]).map_err(|e| format!("the reviewer's reply was not valid JSON: {e}"))?;
    let findings: Vec<Finding> = v
        .get("findings")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|f| {
                    let text = f.get("text")?.as_str()?.trim().to_string();
                    let severity = f.get("severity").and_then(Value::as_str).unwrap_or("medium").to_lowercase();
                    let severity = if matches!(severity.as_str(), "high" | "medium" | "low") { severity } else { "medium".into() };
                    (!text.is_empty()).then(|| Finding {
                        severity,
                        file: f.get("file").and_then(Value::as_str).map(str::to_string).filter(|s| !s.is_empty()),
                        line: f.get("line").and_then(Value::as_u64),
                        text,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    if v.get("verdict").and_then(Value::as_str).is_none() && v.get("findings").is_none() {
        return Err("the reviewer's reply had neither a verdict nor findings".into());
    }
    let issues = findings.iter().any(|f| f.severity != "low");
    if findings.is_empty() && v["verdict"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("issues")) {
        return Err("the reviewer says there are problems, but not in a form that can be read".into());
    }
    Ok((issues, findings))
}

/// The message Fix offers: the findings that matter, as a request to the zone.
pub fn fix_prompt(findings: &[Finding]) -> String {
    let mut out = String::from("A review of your last change found these problems:\n\n");
    for f in findings.iter().filter(|f| f.severity != "low") {
        let at = match (&f.file, f.line) {
            (Some(file), Some(line)) => format!(" {file}:{line} —"),
            (Some(file), None) => format!(" {file} —"),
            _ => String::new(),
        };
        out.push_str(&format!("- [{}]{at} {}\n", f.severity, f.text));
    }
    out.push_str("\nPlease fix them, or tell me why a finding is wrong.");
    out
}

// ── Running one ───────────────────────────────────────────────────────────────

const INSTRUCTIONS: &str = "You are a code reviewer. Another agent just answered the user and changed files. \
You get the user's request, the agent's final answer and the diff of the files its response changed. You may \
read files, grep and glob to check what you need; you cannot change anything.\n\n\
Check four things:\n\
1. Does the change do what was asked? Is a part missing?\n\
2. Claims the transcript does not back, such as \"tests pass\" with no run, or a file \"updated\" that wasn't.\n\
3. Plain bugs in the diff: a wrong branch, an unhandled error, a changed signature with its callers left alone, \
debug output left in.\n\
4. Edits outside what was asked.\n\n\
Report only what you can point to: a file and line, or a quote. Do not pad the list; a clean change gets no \
findings.\n\n\
Reply with JSON only, no prose and no code fence:\n\
{\"verdict\": \"ok\" | \"issues\", \"findings\": [{\"severity\": \"high\" | \"medium\" | \"low\", \"file\": \"path\", \"line\": 12, \"text\": \"what is wrong and why\"}]}";

/// The diff text is capped so a big change cannot cost a big model call.
const MAX_DIFF_CHARS: usize = 60_000;
const MAX_TEXT_CHARS: usize = 8_000;

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    format!("{cut}\n… (cut)")
}

/// The turn's changes as unified text, files in the order they were listed.
async fn diff_text(db: &SqlitePool, chat_id: &str, turn_id: &str, files: &[crate::turn_changes::ChangedFile]) -> String {
    let mut out = String::new();
    for f in files {
        if out.len() > MAX_DIFF_CHARS {
            out.push_str("\n… more files changed; read them if you need to.\n");
            break;
        }
        out.push_str(&format!("--- {} ({})\n", f.display_path, f.change));
        match crate::turn_changes::file_diff(db, chat_id, turn_id, &f.path).await {
            Ok(d) if !d.hunks.is_empty() => {
                for h in &d.hunks {
                    out.push_str(&format!("@@ -{},{} +{},{} @@\n", h.old_start + 1, h.old_len, h.new_start + 1, h.new_len));
                    for l in &h.lines {
                        let mark = match l.kind.as_str() {
                            "add" => '+',
                            "remove" => '-',
                            _ => ' ',
                        };
                        out.push(mark);
                        out.push_str(l.text.trim_end_matches(['\r', '\n']));
                        out.push('\n');
                    }
                }
            }
            Ok(d) => out.push_str(&format!("({})\n", d.note.unwrap_or_else(|| "no text diff".into()))),
            Err(e) => out.push_str(&format!("(no diff: {e})\n")),
        }
    }
    clip(&out, MAX_DIFF_CHARS)
}

async fn message_text(db: &SqlitePool, sql: &str, chat_id: &str, anchor: i64) -> String {
    sqlx::query_scalar::<_, String>(sql)
        .bind(chat_id)
        .bind(anchor)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .map(|c| crate::commands::messages::extract_text_parts(&c))
        .unwrap_or_default()
}

/// Which provider and model review this chat: the setting's, else the
/// answering zone's provider on its side model.
async fn reviewer_model(db: &SqlitePool, chat_id: &str, s: &ReviewSetting) -> AppResult<(String, String)> {
    let (zone, provider) = crate::commands::messages::effective_zone_and_provider(db, chat_id).await?;
    let model = s.model.clone().filter(|m| !m.trim().is_empty());
    match s.provider_id.clone().filter(|p| !p.trim().is_empty()) {
        Some(pid) if pid != provider.id => {
            let default: Option<Option<String>> =
                sqlx::query_scalar("SELECT default_model FROM providers WHERE id = ?1")
                    .bind(&pid)
                    .fetch_optional(db)
                    .await?;
            let Some(default) = default else {
                return Err(AppError::NotFound(format!("the reviewer's provider {pid}")));
            };
            let model = model.or(default.filter(|m| !m.trim().is_empty())).ok_or_else(|| {
                AppError::Invalid("the reviewer's provider has no default model: choose one".into())
            })?;
            Ok((pid, model))
        }
        _ => Ok((provider.id.clone(), model.unwrap_or_else(|| crate::llm::cli::side_model(&provider.base_url, &zone.model)))),
    }
}

async fn finish(db: &SqlitePool, id: &str, status: &str, findings: &[Finding], fix: Option<String>, error: Option<String>) -> AppResult<()> {
    sqlx::query("UPDATE reviews SET status = ?1, findings = ?2, fix_prompt = ?3, error = ?4, updated_at = ?5 WHERE id = ?6")
        .bind(status)
        .bind(serde_json::to_string(findings).unwrap_or_else(|_| "[]".into()))
        .bind(fix)
        .bind(error)
        .bind(now_ts())
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// Tell the window (and an API caller's stream) a review moved.
pub fn announce(app: &tauri::AppHandle, review: &Review) {
    use tauri::Emitter;
    let _ = app.emit("stream", json!({ "chatId": review.chat_id, "event": { "type": "review", "review": review } }));
}

async fn run(ctx: &EngineCtx, sink: &StreamSink, chat_id: &str, turn_id: &str) -> AppResult<()> {
    let db = &ctx.db;
    let setting = setting_for_chat(db, chat_id).await;
    if !setting.enabled || chat_excluded(db, chat_id).await {
        return Ok(());
    }
    let Some(changes) = crate::turn_changes::list(db, chat_id).await?.into_iter().find(|t| t.turn_id == turn_id) else {
        return Ok(());
    };
    // The response's first message anchors which request it answered; its
    // last one is where the card goes.
    let made = crate::events::place(db, chat_id, changes.created_at).await?;
    let anchor: i64 = match &changes.message_id {
        Some(m) => sqlx::query_scalar("SELECT created_at FROM messages WHERE id = ?1")
            .bind(m)
            .fetch_optional(db)
            .await?
            .unwrap_or(made),
        None => made,
    };
    let last: Option<(String, String)> = sqlx::query_as(
        "SELECT id, content FROM messages WHERE chat_id = ?1 AND role = 'assistant' AND zone_id IS NULL
           AND created_at >= ?2 ORDER BY created_at DESC, rowid DESC LIMIT 1",
    )
    .bind(chat_id)
    .bind(anchor)
    .fetch_optional(db)
    .await?;
    let message_id = last.as_ref().map(|l| l.0.clone()).or(changes.message_id.clone());
    let Some(id) = claim(db, chat_id, turn_id, message_id.as_deref()).await? else {
        return Ok(());
    };
    let outcome = review(ctx, sink, chat_id, turn_id, &id, &setting, &changes, anchor, last.map(|l| l.1)).await;
    if let Err(e) = outcome {
        finish(db, &id, "failed", &[], None, Some(e.to_string())).await?;
    }
    announce(sink.app(), &get(db, &id).await?);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn review(
    ctx: &EngineCtx,
    sink: &StreamSink,
    chat_id: &str,
    turn_id: &str,
    id: &str,
    setting: &ReviewSetting,
    changes: &crate::turn_changes::TurnChanges,
    anchor: i64,
    answer: Option<String>,
) -> AppResult<()> {
    let db = &ctx.db;
    let (provider_id, model) = reviewer_model(db, chat_id, setting).await?;
    sqlx::query("UPDATE reviews SET provider_id = ?1, model = ?2 WHERE id = ?3")
        .bind(&provider_id)
        .bind(&model)
        .bind(id)
        .execute(db)
        .await?;
    announce(sink.app(), &get(db, id).await?);

    let request = message_text(
        db,
        "SELECT content FROM messages WHERE chat_id = ?1 AND role = 'user' AND created_at <= ?2
          ORDER BY created_at DESC, rowid DESC LIMIT 1",
        chat_id,
        anchor,
    )
    .await;
    let answer = answer.map(|c| crate::commands::messages::extract_text_parts(&c)).unwrap_or_default();
    let diff = diff_text(db, chat_id, turn_id, &changes.files).await;
    let prompt = format!(
        "## The user's request\n{}\n\n## The agent's final answer\n{}\n\n## What its response changed\n{}{}",
        clip(request.trim(), MAX_TEXT_CHARS),
        clip(answer.trim(), MAX_TEXT_CHARS),
        diff,
        if changes.truncated { "\n(The list of changed files was cut short.)" } else { "" },
    );

    let sub = reviewer_chat(db, chat_id, &provider_id, &model).await?;
    sqlx::query("UPDATE reviews SET subchat_id = ?1 WHERE id = ?2").bind(&sub).bind(id).execute(db).await?;
    let parsed = ask_reviewer(ctx, sink, &sub, prompt).await;
    match parsed {
        Ok((true, findings)) => {
            let fix = fix_prompt(&findings);
            finish(db, id, "issues", &findings, Some(fix), None).await?;
        }
        Ok((false, findings)) => {
            finish(db, id, "ok", &findings, None, None).await?;
            // Silent when it found nothing: no sub-chat is left in the sidebar.
            sqlx::query("UPDATE reviews SET subchat_id = NULL WHERE id = ?1").bind(id).execute(db).await?;
            sqlx::query("DELETE FROM chats WHERE id = ?1").bind(&sub).execute(db).await?;
        }
        Err(e) => finish(db, id, "failed", &[], None, Some(e)).await?,
    }
    sink.notify_chats_changed();
    Ok(())
}

/// The reviewer's sub-chat: a one-off read-only spec, owned by the chat's zone
/// (any zone, for a chat that has none) so its foreign keys hold.
pub(crate) async fn reviewer_chat(db: &SqlitePool, chat_id: &str, provider_id: &str, model: &str) -> AppResult<String> {
    let (zone_id, project_id): (Option<String>, Option<String>) =
        sqlx::query_as("SELECT zone_id, project_id FROM chats WHERE id = ?1").bind(chat_id).fetch_one(db).await?;
    let owner: Option<String> = match zone_id.clone() {
        Some(z) => Some(z),
        None => sqlx::query_scalar("SELECT id FROM zones WHERE chat_id IS NULL ORDER BY created_at LIMIT 1").fetch_optional(db).await?,
    };
    let Some(owner) = owner else {
        return Err(AppError::Invalid("there is no zone to run the reviewer on".into()));
    };
    let spec = json!({
        "name": "Reviewer",
        "tools": ["file_system", "file_search"],
        "read_only": true,
        "instructions": INSTRUCTIONS,
        "model": model,
        "provider_id": provider_id,
    });
    let sub = new_id();
    let now = now_ts();
    sqlx::query(
        "INSERT INTO chats (id, title, zone_id, project_id, parent_chat_id, initiated_by_zone_id, created_at, updated_at, agent_spec)
         VALUES (?1, '↳ Reviewer', ?2, ?3, ?4, ?5, ?6, ?6, ?7)",
    )
    .bind(&sub)
    .bind(zone_id.as_deref().unwrap_or(&owner))
    .bind(&project_id)
    .bind(chat_id)
    .bind(&owner)
    .bind(now)
    .bind(spec.to_string())
    .execute(db)
    .await?;
    Ok(sub)
}

/// Run the reviewer's sub-chat on `prompt` and read its verdict.
pub(crate) async fn ask_reviewer(ctx: &EngineCtx, sink: &StreamSink, sub: &str, prompt: String) -> Result<(bool, Vec<Finding>), String> {
    let ran = crate::tools::subchat::run_turn_owned(ctx.clone(), sink.clone(), sub.to_string(), vec![InputPart::Text { text: prompt }]).await;
    let reply = crate::tools::subchat::last_response(&ctx.db, sub).await.unwrap_or_default();
    match ran {
        Err(e) => Err(e.to_string()),
        Ok(()) => parse_reply(&reply),
    }
}

/// The compete run's final review (0.23.3): the winner's diff against the
/// issue, before it is applied. The reviewer reads the winner's copy.
pub(crate) async fn review_patch(ctx: &EngineCtx, sink: &StreamSink, chat_id: &str, work_dir: &str, task: &str, answer: &str, patch: &str) -> AppResult<(String, Result<(bool, Vec<Finding>), String>)> {
    let db = &ctx.db;
    let (provider_id, model) = reviewer_model(db, chat_id, &setting_for_chat(db, chat_id).await).await?;
    let sub = reviewer_chat(db, chat_id, &provider_id, &model).await?;
    sqlx::query("UPDATE chats SET work_dir = ?1, title = '↳ Reviewer (compete)' WHERE id = ?2").bind(work_dir).bind(&sub).execute(db).await?;
    sink.notify_chats_changed();
    let prompt = format!(
        "## The user's request\n{}\n\n## The agent's final answer\n{}\n\n## What its response changed\n{}",
        clip(task.trim(), MAX_TEXT_CHARS),
        clip(answer.trim(), MAX_TEXT_CHARS),
        clip(patch, MAX_DIFF_CHARS),
    );
    let parsed = ask_reviewer(ctx, sink, &sub, prompt).await;
    if matches!(parsed, Ok((false, _))) {
        sqlx::query("DELETE FROM chats WHERE id = ?1").bind(&sub).execute(db).await?;
        sink.notify_chats_changed();
    }
    Ok((sub, parsed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn() -> Turn {
        Turn { lane: false, agent_driven: false, research: false, finished: true, changed_files: 1 }
    }

    #[test]
    fn a_finished_response_that_changed_files_is_reviewed() {
        assert!(should_review(&turn()));
        // However many files: the trigger is the response, not the file.
        assert!(should_review(&Turn { changed_files: 40, ..turn() }));
    }

    #[test]
    fn everything_else_is_skipped() {
        assert!(!should_review(&Turn { changed_files: 0, ..turn() }), "changed nothing");
        assert!(!should_review(&Turn { finished: false, ..turn() }), "stopped or failed");
        assert!(!should_review(&Turn { agent_driven: true, ..turn() }), "a sub-agent or the reviewer itself");
        assert!(!should_review(&Turn { lane: true, ..turn() }), "a perspective or consult lane");
        assert!(!should_review(&Turn { research: true, ..turn() }), "a research run");
    }

    async fn db() -> SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&pool).await.unwrap();
        pool
    }

    #[tokio::test]
    async fn once_per_response() {
        let db = db().await;
        let first = claim(&db, "c", "turn-1", Some("m")).await.unwrap();
        assert!(first.is_some());
        assert!(claim(&db, "c", "turn-1", Some("m")).await.unwrap().is_none(), "a second review of the same turn");
        assert!(claim(&db, "c", "turn-2", None).await.unwrap().is_some(), "the next response gets its own");
        assert_eq!(list(&db, "c").await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn sub_chats_and_plan_mode_are_excluded() {
        let db = db().await;
        assert!(!chat_excluded(&db, "c").await);
        sqlx::query("UPDATE chats SET plan_mode = 1 WHERE id = 'c'").execute(&db).await.unwrap();
        assert!(chat_excluded(&db, "c").await, "plan mode");
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Z', 'm', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, parent_chat_id, initiated_by_zone_id, created_at, updated_at) VALUES ('s', 't', 'c', 'z', 0, 0)")
            .execute(&db)
            .await
            .unwrap();
        assert!(chat_excluded(&db, "s").await, "a sub-chat, the reviewer's own included");
    }

    #[tokio::test]
    async fn off_by_default_and_the_project_wins() {
        let db = db().await;
        assert!(!setting_for_chat(&db, "c").await.enabled);
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"reviewDefault\":{\"enabled\":true}}')")
            .execute(&db)
            .await
            .unwrap();
        assert!(setting_for_chat(&db, "c").await.enabled, "the app default");
        sqlx::query("INSERT INTO projects (id, name, review, created_at, updated_at) VALUES ('p', 'P', '{\"enabled\":false}', 0, 0)")
            .execute(&db)
            .await
            .unwrap();
        sqlx::query("UPDATE chats SET project_id = 'p' WHERE id = 'c'").execute(&db).await.unwrap();
        assert!(!setting_for_chat(&db, "c").await.enabled, "the project's off beats the app's on");
        sqlx::query("UPDATE projects SET review = NULL").execute(&db).await.unwrap();
        assert!(setting_for_chat(&db, "c").await.enabled, "an unset project inherits");
    }

    #[tokio::test]
    async fn the_setting_is_validated() {
        let db = db().await;
        assert_eq!(check_setting(&db, &json!({ "enabled": true, "model": " " })).await.unwrap(), r#"{"enabled":true}"#);
        assert!(check_setting(&db, &json!("{\"enabled\":true}")).await.is_ok(), "its JSON string");
        assert!(check_setting(&db, &json!({ "enabled": "yes" })).await.is_err());
        assert!(check_setting(&db, &json!({ "enabeld": true })).await.is_err(), "a typo");
        assert!(check_setting(&db, &json!({ "enabled": true, "providerId": "nope" })).await.is_err());
    }

    #[test]
    fn replies_are_read_tolerantly_and_never_guessed_ok() {
        let (issues, f) = parse_reply("```json\n{\"verdict\":\"issues\",\"findings\":[{\"severity\":\"high\",\"file\":\"a.rs\",\"line\":3,\"text\":\"x\"}]}\n```").unwrap();
        assert!(issues && f.len() == 1 && f[0].line == Some(3));
        let (issues, f) = parse_reply("Here you go: {\"verdict\":\"ok\",\"findings\":[]} done").unwrap();
        assert!(!issues && f.is_empty());
        let (issues, f) = parse_reply("{\"verdict\":\"issues\",\"findings\":[{\"severity\":\"low\",\"text\":\"nit\"}]}").unwrap();
        assert!(!issues && f.len() == 1, "low only counts as ok");
        assert!(parse_reply(r#"{"verdict":"issues","findings":["the loop never ends"]}"#).is_err(), "problems that can't be read are not ok");
        assert!(parse_reply("looks fine to me").is_err(), "no JSON is could-not-review");
        assert!(parse_reply("{not json}").is_err());
        assert!(parse_reply("{\"something\": 1}").is_err());
    }

    #[test]
    fn the_fix_prompt_lists_what_matters() {
        let f = vec![
            Finding { severity: "high".into(), file: Some("a.rs".into()), line: Some(3), text: "breaks".into() },
            Finding { severity: "low".into(), file: None, line: None, text: "nit".into() },
        ];
        let p = fix_prompt(&f);
        assert!(p.contains("- [high] a.rs:3 — breaks") && !p.contains("nit"));
    }
}
