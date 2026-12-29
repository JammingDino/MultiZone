//! Plan mode and the plan artifact (0.12.0).
//!
//! Three things live here:
//!
//! - **The mode.** A per-chat flag. While it is on, every tool that changes
//!   something is withheld from the request — not discouraged in the prompt,
//!   withheld — and the read-only ones stay, so a plan is grounded in the files
//!   as they actually are. This is the one place MultiZone deliberately differs
//!   from Claude Code, whose plan mode is prompt reinforcement over an unchanged
//!   toolset; a mode a model can talk itself out of is a mode the user cannot
//!   rely on. Belt and braces: the toolset is filtered *and* the executor
//!   refuses a withheld call, because a model can name a tool it was never
//!   offered and some providers will pass it straight through.
//!
//! - **The artifact.** Ordered steps, each with an intent, the files it expects
//!   to touch and a risk level — a row the user can rewrite before agreeing to
//!   it, rather than prose in the transcript. Codex and Claude Code both end
//!   planning with prose plus a yes/no; the edit is the part that makes it the
//!   user's plan rather than the model's.
//!
//! - **The handover.** An approved plan is the executing turn's task list, fed
//!   back in from this table rather than from anything the model remembers, so
//!   the plan that runs is the plan that was agreed to.

use crate::commands::{message_time, new_id, now_ts};
use crate::error::AppResult;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// How many steps a plan may carry. Same ceiling as `update_plan`'s checklist —
/// past this a "plan" is a transcript of the work rather than a description of
/// it, and it stops being something a person can read and edit.
/// The hidden turns the window sends after Approve and Continue (src/lib/systemTurn.ts).
pub const TURN_APPROVED: &str = "Approved — carry out the plan.";
pub const TURN_CONTINUE: &str = "Continue the plan from where it stopped.";

pub const MAX_STEPS: usize = 30;

/// Per-step `detail` ceiling. Generous — the whole point of 0.14.6 is that a
/// step gets a specification and not a label — but not unbounded: past this the
/// model is writing the deliverable into the plan instead of planning it, and
/// every one of these is re-sent to the model on every request of the executing
/// turn.
pub const MAX_DETAIL_CHARS: usize = 6_000;

/// Plan-level `context` ceiling, on the same reasoning.
pub const MAX_CONTEXT_CHARS: usize = 12_000;

/// One step of a plan.
///
/// `files` and `risk` are what turn a checklist into something reviewable: the
/// user's question in front of a plan is "what is it going to touch, and which
/// bit of this could hurt", and a bare list of intentions answers neither.
///
/// `detail` and `acceptance` (0.14.6) are what turn it into something *worth*
/// reviewing. A step is a heading; the plan is the paragraph under it — the
/// options that were weighed, the specific choice, the numbers, the thing that
/// will go wrong. Without somewhere to put that, a model asked to plan writes
/// eight labels and the user approves a document they have not actually read.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanStep {
    /// Stable across edits and status updates, so the UI and the executing turn
    /// can talk about the same step after a reorder.
    #[serde(default = "new_id")]
    pub id: String,
    /// What is being done, in a few words.
    pub step: String,
    /// Why — the sentence that makes the step reviewable rather than a label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent: Option<String>,
    /// The specification: Markdown, as long as the step deserves. The approach
    /// and the ones rejected, the concrete parameters, the edge cases.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// How anyone tells this step is actually finished and correct.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acceptance: Option<String>,
    /// The files this step expects to touch, as the model wrote them.
    #[serde(default)]
    pub files: Vec<String>,
    /// "low" | "medium" | "high".
    #[serde(default = "default_risk")]
    pub risk: String,
    /// "pending" | "in_progress" | "done" | "skipped" | "failed".
    #[serde(default = "default_status")]
    pub status: String,
    /// Free-text note from the executing turn (or the user's annotation).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Why a failed step failed. Kept so a failure is inspectable afterwards
    /// rather than only visible as a red mark while it scrolls past.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn default_risk() -> String {
    "low".into()
}
fn default_status() -> String {
    "pending".into()
}

impl PlanStep {
    /// Normalise a step as the model or the frontend wrote it: unknown risks and
    /// statuses fall back rather than failing the call, and a bare string is
    /// accepted as a step with no detail (models reliably shortcut to that).
    pub fn sanitize(raw: &Value) -> Option<Self> {
        let (text, obj) = match raw {
            Value::String(s) => (s.trim().to_string(), None),
            Value::Object(_) => (
                raw.get("step")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
                Some(raw),
            ),
            _ => return None,
        };
        if text.is_empty() {
            return None;
        }
        let get_str = |key: &str| {
            obj.and_then(|o| o.get(key))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        // Clamped rather than refused: a model that writes 8 000 characters of
        // detail has done the thinking, and losing the call over the last 2 000
        // would cost more than the truncation does.
        let clamp = |v: Option<String>, max: usize| v.map(|s| clamp_text(&s, max));
        let risk = get_str("risk")
            .map(|r| r.to_ascii_lowercase())
            .filter(|r| matches!(r.as_str(), "low" | "medium" | "high"))
            .unwrap_or_else(default_risk);
        let status = get_str("status")
            .map(|s| s.to_ascii_lowercase())
            .map(|s| match s.as_str() {
                "doing" | "active" | "current" => "in_progress".to_string(),
                "complete" | "completed" | "finished" => "done".to_string(),
                other => other.to_string(),
            })
            .filter(|s| {
                matches!(
                    s.as_str(),
                    "pending" | "in_progress" | "done" | "skipped" | "failed"
                )
            })
            .unwrap_or_else(default_status);
        let files = obj
            .and_then(|o| o.get("files"))
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|f| f.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();

        Some(Self {
            id: get_str("id").unwrap_or_else(new_id),
            step: text,
            intent: get_str("intent"),
            detail: clamp(get_str("detail"), MAX_DETAIL_CHARS),
            acceptance: clamp(get_str("acceptance"), MAX_DETAIL_CHARS / 4),
            files,
            risk,
            status,
            note: get_str("note"),
            error: get_str("error"),
        })
    }

    /// A step with no real detail at all — a bare heading. The bar is low on
    /// purpose: it used to be 120 characters, and nagging every short step to
    /// be rewritten "with the alternatives you rejected" is what made plans
    /// read as essays.
    pub fn is_thin(&self) -> bool {
        self.detail.as_deref().map(str::trim).unwrap_or("").len() < 40
    }
}

/// Truncate on a character boundary, saying so. Never panics on multi-byte text.
pub fn clamp_text(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    format!("{cut}\n\n_(truncated at {max} characters)_")
}

/// Parse and normalise a whole steps array, dropping entries that carry nothing.
pub fn sanitize_steps(raw: &[Value]) -> Vec<PlanStep> {
    raw.iter()
        .filter_map(PlanStep::sanitize)
        .take(MAX_STEPS)
        .collect()
}

/// A plan as stored. `steps` is the JSON blob; [`Plan::parsed_steps`] reads it.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub id: String,
    pub chat_id: String,
    pub zone_id: Option<String>,
    pub parent_plan_id: Option<String>,
    pub title: String,
    pub goal: Option<String>,
    /// Everything true of the plan before step 1 (0.14.6): the scope decision,
    /// the assumptions, what the research turned up, what is still open.
    #[serde(default)]
    pub context: Option<String>,
    /// Where the plan was written on disk, if it was. Absolute.
    #[serde(default)]
    pub doc_path: Option<String>,
    /// JSON array of [`PlanStep`].
    pub steps: String,
    pub status: String,
    pub edited_by_user: bool,
    /// The user asked for the run to finish the current step and stop (0.12.1).
    /// Honoured at the next step boundary, then cleared.
    pub stop_requested: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub approved_at: Option<i64>,
    /// `Some("message")` when the user's reply was read as the approval
    /// (0.22.1); `None` for the button or the API route.
    #[serde(default)]
    pub approved_via: Option<String>,
}

pub const PLAN_COLS: &str = "id, chat_id, zone_id, parent_plan_id, title, goal, context, \
     doc_path, steps, status, edited_by_user, stop_requested, created_at, updated_at, approved_at, approved_via";

impl Plan {
    pub fn parsed_steps(&self) -> Vec<PlanStep> {
        serde_json::from_str(&self.steps).unwrap_or_default()
    }

    /// The plan as the HTTP API returns it: the stored fields plus `stepList`,
    /// `steps` already parsed (`steps` stays the JSON string it always was).
    pub fn to_api(&self) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or(Value::Null);
        if let Value::Object(m) = &mut v {
            m.insert("stepList".into(), json!(self.parsed_steps()));
        }
        v
    }

    /// The plan as the model should see it in a tool result or a task list.
    pub fn to_json(&self) -> Value {
        let steps = self.parsed_steps();
        let done = steps.iter().filter(|s| s.status == "done").count();
        json!({
            "planId": self.id,
            "title": self.title,
            "goal": self.goal,
            "context": self.context,
            "docPath": self.doc_path,
            "status": self.status,
            "steps": steps,
            "done": done,
            "total": steps.len(),
            "editedByUser": self.edited_by_user,
        })
    }
}

// ── The plan document ────────────────────────────────────────────────────────

/// Where plan documents are written. Set once at startup from the app data dir,
/// the same way the checkpoint store and the managed skills folder are.
static DOCS_ROOT: OnceLock<PathBuf> = OnceLock::new();

pub fn set_docs_root(dir: PathBuf) {
    let _ = std::fs::create_dir_all(&dir);
    let _ = DOCS_ROOT.set(dir);
}

pub fn docs_root() -> Option<&'static Path> {
    DOCS_ROOT.get().map(PathBuf::as_path)
}

/// Filename-safe form of a title, for a path a human can recognise in a folder.
fn slug(title: &str) -> String {
    Some(crate::util::names::slug(title, 48)).filter(|s| !s.is_empty()).unwrap_or_else(|| "plan".into())
}

/// The plan as a Markdown document — the artifact the user opens and the model
/// reads back later.
///
/// Deliberately the whole plan and not a summary of it: this file is the only
/// place a step's `detail` survives once the transcript is compacted, and a plan
/// you have to reconstruct from a tool-call history is not a plan you can be
/// held to.
pub fn render_doc(plan: &Plan) -> String {
    let steps = plan.parsed_steps();
    let mut out = String::new();
    out.push_str(&format!("# {}\n\n", plan.title.trim()));
    if let Some(goal) = plan.goal.as_deref().map(str::trim).filter(|g| !g.is_empty()) {
        out.push_str(&format!("**Goal.** {goal}\n\n"));
    }
    out.push_str(&format!(
        "<!-- plan {} · chat {} · status {} -->\n\n",
        plan.id, plan.chat_id, plan.status
    ));
    if let Some(ctx) = plan.context.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        out.push_str("## Context\n\n");
        out.push_str(ctx);
        out.push_str("\n\n");
    }
    out.push_str("## Steps\n\n");
    for (i, s) in steps.iter().enumerate() {
        out.push_str(&format!("### {}. {}\n\n", i + 1, s.step.trim()));
        let mut meta: Vec<String> = Vec::new();
        if s.risk != "low" {
            meta.push(format!("risk: **{}**", s.risk));
        }
        if !s.files.is_empty() {
            meta.push(format!("files: `{}`", s.files.join("`, `")));
        }
        if s.status != "pending" {
            meta.push(format!("status: {}", s.status));
        }
        if !meta.is_empty() {
            out.push_str(&format!("_{}_\n\n", meta.join(" · ")));
        }
        if let Some(intent) = s.intent.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            out.push_str(&format!("**Why.** {intent}\n\n"));
        }
        if let Some(detail) = s.detail.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            out.push_str(detail);
            out.push_str("\n\n");
        }
        if let Some(acc) = s.acceptance.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            out.push_str(&format!("**Done when.** {acc}\n\n"));
        }
        if let Some(err) = s.error.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            out.push_str(&format!("> Failed: {err}\n\n"));
        }
    }
    out
}

/// Write (or rewrite) the plan's document and record where it went.
///
/// Best-effort in the same sense the markdown mirror is: a plan that could not
/// be written to disk is still a plan, and failing the model's call over a
/// filesystem error would lose the thinking that produced it. Returns the path
/// when one was written.
pub async fn write_doc(db: &SqlitePool, plan: &Plan) -> Option<String> {
    let root = docs_root()?;
    if let Err(e) = std::fs::create_dir_all(root) {
        tracing::warn!("plan docs dir: {e}");
        return None;
    }
    let path = root.join(format!("{}--{}.md", slug(&plan.title), plan.id));
    if let Err(e) = crate::util::atomic::write(&path, render_doc(plan).as_bytes()) {
        tracing::warn!("writing plan doc {}: {e}", path.display());
        return None;
    }
    let as_str = path.to_string_lossy().to_string();
    if plan.doc_path.as_deref() != Some(as_str.as_str()) {
        // Renamed: the file is named after the title, and nothing would find the old one again.
        if let Some(old) = plan.doc_path.as_deref().map(Path::new).filter(|o| o.parent() == Some(root)) {
            let _ = std::fs::remove_file(old);
        }
        let _ = sqlx::query("UPDATE plans SET doc_path = ?1, updated_at = ?2 WHERE id = ?3")
            .bind(&as_str)
            .bind(now_ts())
            .bind(&plan.id)
            .execute(db)
            .await;
    }
    Some(as_str)
}

/// Re-read and rewrite a plan's document after its row changed. Swallows a
/// missing plan — every caller is already past the point where that matters.
pub async fn refresh_doc(db: &SqlitePool, plan_id: &str) -> Option<String> {
    let plan = get(db, plan_id).await.ok()?;
    write_doc(db, &plan).await
}

// ── Chat mode ────────────────────────────────────────────────────────────────

/// Is this chat in plan mode right now? Read once per turn and again after any
/// tool call, since `enter_plan_mode` / `exit_plan_mode` move it mid-turn.
pub async fn in_plan_mode(db: &SqlitePool, chat_id: &str) -> bool {
    sqlx::query_scalar::<_, bool>("SELECT plan_mode FROM chats WHERE id = ?1")
        .bind(chat_id)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .unwrap_or(false)
}

/// How the model may take a chat into plan mode by itself — the `planEntry`
/// app setting. The user can always enter it (`/plan`, the Plan panel switch).
///
/// Defaults to `Ask`: left on `Auto` the model entered the mode for requests
/// that did not need a plan, and the user had no say until the plan was filed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlanEntry {
    /// `enter_plan_mode` runs like any other tool.
    Auto,
    /// `enter_plan_mode` always goes through the approval prompt.
    #[default]
    Ask,
    /// The model is not offered `enter_plan_mode` at all.
    Manual,
}

impl PlanEntry {
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "auto" => Some(Self::Auto),
            "ask" => Some(Self::Ask),
            "manual" => Some(Self::Manual),
            _ => None,
        }
    }

    pub fn from_settings(settings: &Value) -> Self {
        settings
            .get("planEntry")
            .and_then(Value::as_str)
            .and_then(Self::from_key)
            .unwrap_or_default()
    }

    /// The chat's own `plan_entry` (0.22.1), else the zone's `approvals.planEntry`,
    /// else its project's (0.20.0), else the app setting. Zone over project, as
    /// every other approval setting layers in `approvals::Policy::load`. The agentic loop
    /// hands this to `approvals::Policy` too, so the offer and the call agree.
    pub async fn load(db: &SqlitePool, chat_id: &str, zone_approvals: Option<&str>) -> Self {
        let own: Option<String> = sqlx::query_scalar("SELECT plan_entry FROM chats WHERE id = ?1")
            .bind(chat_id)
            .fetch_optional(db)
            .await
            .ok()
            .flatten()
            .flatten();
        if let Some(e) = own.as_deref().and_then(Self::from_key) {
            return e;
        }
        let zone = zone_approvals
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .and_then(|v| v.get("planEntry").and_then(Value::as_str).and_then(Self::from_key));
        if let Some(z) = zone {
            return z;
        }
        let project = crate::commands::projects::approvals_for_chat(db, chat_id)
            .await
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| v.get("planEntry").and_then(Value::as_str).and_then(Self::from_key));
        if let Some(p) = project {
            return p;
        }
        let raw: Option<String> =
            sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
                .fetch_optional(db)
                .await
                .ok()
                .flatten();
        raw.and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .map(|v| Self::from_settings(&v))
            .unwrap_or_default()
    }
}

/// False when there is no such chat. Stamped, so that syncing with another device keeps it (`sync::CHAT_EDITS`).
pub async fn set_plan_entry(db: &SqlitePool, chat_id: &str, entry: Option<&str>) -> AppResult<bool> {
    let done = sqlx::query("UPDATE chats SET plan_entry = ?1, edited_at = ?2 WHERE id = ?3").bind(entry).bind(now_ts()).bind(chat_id).execute(db).await?;
    Ok(done.rows_affected() > 0)
}

pub async fn set_plan_mode(db: &SqlitePool, chat_id: &str, on: bool) -> AppResult<()> {
    sqlx::query("UPDATE chats SET plan_mode = ?1, edited_at = ?2 WHERE id = ?3")
        .bind(on)
        .bind(now_ts())
        .bind(chat_id)
        .execute(db)
        .await?;
    Ok(())
}

// ── Tool gating ──────────────────────────────────────────────────────────────

/// Tools that stay available in plan mode.
///
/// An allowlist rather than a deny-list, deliberately: a new tool that nobody
/// remembered to classify should be unavailable while planning, not available.
/// The rule is "this call cannot change anything outside the conversation" —
/// reads, searches, the network reads, the model's own bookkeeping, and the two
/// tools that drive the mode itself.
///
/// `http_request` is *not* here despite often being a read: it is the one tool
/// whose safety story is entirely the approval prompt, and a POST is spelled the
/// same as a GET.
pub fn allowed_in_plan_mode(name: &str) -> bool {
    matches!(
        name,
        // Reading the world.
        "read"
            | "glob"
            | "grep"
            | "search_local_files"
            | "search_knowledge"
            | "present_file"
            | "smart_search"
            | "smart_fetch"
            | "smart_crawl"
            | "get_current_datetime"
            | "load_skill"
            | "load_tools"
            | "tool_search"
            | "read_memory"
            | "ask_everything"
            | "list_zones"
            | "list_subchats"
            | "read_subchat"
            | "team_status"
            | "terminal_read"
            | "terminal_list"
            | "app_read"
            // Talking to the user, and the plan itself.
            | "ask_user"
            | "update_plan"
            | "enter_plan_mode"
            | "exit_plan_mode"
            // Drafting the plan a step at a time, and reading one back (0.14.6).
            // `draft_plan_step` writes, but only to the plan the user is about
            // to be shown and to that plan's own document — it cannot reach
            // anything the mode exists to protect.
            | "draft_plan_step"
            | "read_plan"
            // Context bookkeeping (0.18): what the model keeps in view, not
            // anything the mode protects.
            | "smart_compact"
            | "mark_important"
            | "forget_important"
            // Reading how a learner is doing (study mode).
            | "study_progress"
    )
}

/// The refusal a withheld tool gets if a model calls it anyway. Names the mode
/// and the way out, because a model that reads "not permitted" with no route
/// forward tends to either give up or try the same call again.
pub fn refusal(name: &str) -> String {
    json!({
        "error": format!(
            "`{name}` is unavailable in plan mode — nothing may be changed until the user \
             approves a plan."
        ),
        "hint": "Finish investigating with the read-only tools, then call `exit_plan_mode` \
                 with your proposed steps. The user approves (and may edit) the plan, and \
                 execution starts from there.",
    })
    .to_string()
}

// ── Storage ──────────────────────────────────────────────────────────────────

/// Write a proposed plan. Any earlier draft for the same chat and participant is
/// marked `superseded` — a chat has at most one plan waiting on the user, or the
/// approval card has to ask which one it means.
pub async fn save_draft(
    db: &SqlitePool,
    chat_id: &str,
    zone_id: Option<&str>,
    title: &str,
    goal: Option<&str>,
    context: Option<&str>,
    steps: &[PlanStep],
) -> AppResult<Plan> {
    let now = now_ts();
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    sqlx::query(
        "UPDATE plans SET status = 'superseded', updated_at = ?1
         WHERE chat_id = ?2 AND status IN ('draft', 'drafting')
           AND (zone_id IS ?3 OR (zone_id IS NULL AND ?3 IS NULL))",
    )
    .bind(now)
    .bind(chat_id)
    .bind(zone_id)
    .execute(&mut *tx)
    .await?;

    let id = new_id();
    let at = message_time(&mut *tx, chat_id, now).await?; // a plan waits until the user says something after it
    sqlx::query(
        "INSERT INTO plans (id, chat_id, zone_id, title, goal, context, steps, status, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'draft', ?9, ?8)",
    )
    .bind(&id)
    .bind(chat_id)
    .bind(zone_id)
    .bind(title)
    .bind(goal)
    .bind(context.map(|c| clamp_text(c, MAX_CONTEXT_CHARS)))
    .bind(serde_json::to_string(steps).unwrap_or_else(|_| "[]".into()))
    .bind(now)
    .bind(at)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    let plan = get(db, &id).await?;
    write_doc(db, &plan).await;
    get(db, &id).await
}

// ── Drafting a plan a step at a time (0.14.6) ────────────────────────────────

/// The plan this participant is currently writing, if any.
///
/// A `drafting` plan is one the user has not been shown: it exists so a long
/// plan can be built over several tool calls — think about step 1 properly,
/// write it, *then* think about step 2 — rather than being squeezed into one
/// giant argument blob where the eighth step is always the worst one.
pub async fn working_draft(db: &SqlitePool, chat_id: &str, zone_id: Option<&str>) -> Option<Plan> {
    sqlx::query_as::<_, Plan>(&format!(
        "SELECT {PLAN_COLS} FROM plans
         WHERE chat_id = ?1 AND status = 'drafting'
           AND (zone_id IS ?2 OR (zone_id IS NULL AND ?2 IS NULL))
         ORDER BY created_at DESC LIMIT 1"
    ))
    .bind(chat_id)
    .bind(zone_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
}

/// Start a working draft, or update the header of the one already open.
pub async fn open_working_draft(
    db: &SqlitePool,
    chat_id: &str,
    zone_id: Option<&str>,
    title: Option<&str>,
    goal: Option<&str>,
    context: Option<&str>,
) -> AppResult<Plan> {
    let now = now_ts();
    let context = context.map(|c| clamp_text(c, MAX_CONTEXT_CHARS));
    if let Some(existing) = working_draft(db, chat_id, zone_id).await {
        sqlx::query(
            "UPDATE plans SET title = COALESCE(?1, title), goal = COALESCE(?2, goal),
                              context = COALESCE(?3, context), updated_at = ?4
             WHERE id = ?5",
        )
        .bind(title.map(str::trim).filter(|t| !t.is_empty()))
        .bind(goal.map(str::trim).filter(|t| !t.is_empty()))
        .bind(context.as_deref())
        .bind(now)
        .bind(&existing.id)
        .execute(db)
        .await?;
        return get(db, &existing.id).await;
    }

    let id = new_id();
    sqlx::query(
        "INSERT INTO plans (id, chat_id, zone_id, title, goal, context, steps, status, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, '[]', 'drafting', ?8, ?7)",
    )
    .bind(&id)
    .bind(chat_id)
    .bind(zone_id)
    .bind(title.map(str::trim).filter(|t| !t.is_empty()).unwrap_or("Plan"))
    .bind(goal.map(str::trim).filter(|t| !t.is_empty()))
    .bind(context.as_deref())
    .bind(now)
    .bind(message_time(db, chat_id, now).await?)
    .execute(db)
    .await?;
    get(db, &id).await
}

/// Append a step to a working draft, or rewrite one already in it.
///
/// `replace_index` is 1-based to match how the steps are numbered everywhere
/// the model has seen them — in the tool result, in the document, and in the UI.
pub async fn put_draft_step(
    db: &SqlitePool,
    plan_id: &str,
    step: PlanStep,
    replace_index: Option<usize>,
) -> AppResult<Plan> {
    let plan = get(db, plan_id).await?;
    let mut steps = plan.parsed_steps();
    match replace_index {
        Some(i) if i >= 1 && i <= steps.len() => {
            // Keep the id the step already had, so a rewrite is an edit of the
            // same step rather than a different one at the same position.
            let id = steps[i - 1].id.clone();
            steps[i - 1] = PlanStep { id, ..step };
        }
        _ => {
            if steps.len() >= MAX_STEPS {
                return Err(crate::error::AppError::Other(format!(
                    "this plan already has {MAX_STEPS} steps"
                )));
            }
            steps.push(step);
        }
    }
    write_steps(db, plan_id, &steps).await?;
    let plan = get(db, plan_id).await?;
    write_doc(db, &plan).await;
    get(db, plan_id).await
}

/// Turn the working draft into the proposal the user is shown.
pub async fn file_working_draft(db: &SqlitePool, plan_id: &str) -> AppResult<Plan> {
    let plan = get(db, plan_id).await?;
    let now = now_ts();
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    // Any *other* draft waiting on the user in this chat steps aside — the
    // approval card can only ask about one plan at a time.
    sqlx::query(
        "UPDATE plans SET status = 'superseded', updated_at = ?1
         WHERE chat_id = ?2 AND id != ?3 AND status IN ('draft', 'drafting')
           AND (zone_id IS ?4 OR (zone_id IS NULL AND ?4 IS NULL))",
    )
    .bind(now)
    .bind(&plan.chat_id)
    .bind(plan_id)
    .bind(plan.zone_id.as_deref())
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE plans SET status = 'draft', updated_at = ?1 WHERE id = ?2")
        .bind(now)
        .bind(plan_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let plan = get(db, plan_id).await?;
    write_doc(db, &plan).await;
    get(db, plan_id).await
}

pub async fn get(db: &SqlitePool, id: &str) -> AppResult<Plan> {
    let plan = sqlx::query_as::<_, Plan>(&format!("SELECT {PLAN_COLS} FROM plans WHERE id = ?1"))
        .bind(id)
        .fetch_optional(db)
        .await?;
    plan.ok_or_else(|| crate::error::AppError::NotFound(format!("plan {id}")))
}

/// Every plan of a chat, oldest first — the transcript's own record of what was
/// proposed, what was agreed to, and what ran.
pub async fn list_for_chat(db: &SqlitePool, chat_id: &str) -> AppResult<Vec<Plan>> {
    let rows = sqlx::query_as::<_, Plan>(&format!(
        "SELECT {PLAN_COLS} FROM plans WHERE chat_id = ?1 ORDER BY created_at ASC"
    ))
    .bind(chat_id)
    .fetch_all(db)
    .await?;
    Ok(rows)
}

/// The plan a turn should be working through: the newest approved, executing
/// or paused one for this chat and participant (paused: a turn ended with steps
/// left, and a reply carries on with it as before; stopped plans wait for Continue). A paused plan the user has since gone
/// past, by running a newer one, does not come back by itself. `None` for an ordinary unplanned turn.
pub async fn active_plan(
    db: &SqlitePool,
    chat_id: &str,
    zone_id: Option<&str>,
) -> Option<Plan> {
    sqlx::query_as::<_, Plan>(&format!(
        "SELECT {PLAN_COLS} FROM plans
         WHERE chat_id = ?1
           AND (zone_id IS ?2 OR (zone_id IS NULL AND ?2 IS NULL))
           AND (status IN ('approved', 'executing') OR (status = 'paused' AND NOT EXISTS (
                SELECT 1 FROM plans newer WHERE newer.chat_id = ?1 AND newer.zone_id IS ?2
                  AND newer.created_at > plans.created_at AND newer.status IN ('stopped', 'done'))))
         ORDER BY created_at DESC LIMIT 1"
    ))
    .bind(chat_id)
    .bind(zone_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
}

/// Whether the user edited this chat's plan after `since` (ms) — the signal for
/// passing an edited task list to a turn already running it.
pub async fn user_edited_since(db: &SqlitePool, chat_id: &str, since: i64) -> bool {
    sqlx::query_scalar::<_, i64>(
        "SELECT EXISTS(SELECT 1 FROM session_events
          WHERE chat_id = ?1 AND kind = 'plan_edit' AND created_at >= ?2)",
    )
    .bind(chat_id)
    .bind(since)
    .fetch_one(db)
    .await
    .map(|n| n == 1)
    .unwrap_or(false)
}

/// Has this chat ever planned? Gates offering `read_plan` outside plan mode —
/// a tool that would return "no plans yet" is worth nothing in the request.
pub async fn chat_has_plans(db: &SqlitePool, chat_id: &str) -> bool {
    sqlx::query_scalar::<_, i64>("SELECT EXISTS(SELECT 1 FROM plans WHERE chat_id = ?1)")
        .bind(chat_id)
        .fetch_one(db)
        .await
        .map(|n| n == 1)
        .unwrap_or(false)
}

/// The draft waiting on the user, if any.
pub async fn pending_draft(db: &SqlitePool, chat_id: &str) -> Option<Plan> {
    sqlx::query_as::<_, Plan>(&format!(
        "SELECT {PLAN_COLS} FROM plans WHERE chat_id = ?1 AND status = 'draft'
         ORDER BY created_at DESC LIMIT 1"
    ))
    .bind(chat_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
}

pub async fn set_status(db: &SqlitePool, id: &str, status: &str) -> AppResult<()> {
    sqlx::query("UPDATE plans SET status = ?1, updated_at = ?2 WHERE id = ?3")
        .bind(status)
        .bind(now_ts())
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// Held from reading a running plan's steps to writing them back: the user edits them while the run reports on them.
pub(crate) static STEPS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Replace a plan's steps — the user's edit before approving, and the executing
/// turn's status updates afterwards.
pub async fn write_steps(db: &SqlitePool, id: &str, steps: &[PlanStep]) -> AppResult<()> {
    sqlx::query("UPDATE plans SET steps = ?1, updated_at = ?2 WHERE id = ?3")
        .bind(serde_json::to_string(steps).unwrap_or_else(|_| "[]".into()))
        .bind(now_ts())
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// The user agreed to it: the steps they agreed to (which may not be the ones
/// proposed) are written back, the plan becomes the next turn's task list, and
/// the chat leaves plan mode.
pub async fn approve(
    db: &SqlitePool,
    id: &str,
    steps: Option<&[PlanStep]>,
    edited: bool,
) -> AppResult<Plan> {
    // Only the draft waiting on the user. A second click on an approved plan is
    // a no-op; a replaced or finished one must not come back to life.
    let _one = STEPS.lock().await;
    let current = get(db, id).await?;
    match current.status.as_str() {
        "draft" => {}
        "approved" => return Ok(current),
        other => {
            return Err(crate::error::AppError::Invalid(format!(
                "this plan is {other}, so it can't be approved; approve the chat's current draft"
            )))
        }
    }
    // Every step skipped leaves nothing to run: the run would start and do
    // nothing (sweep 10). Discarding the plan is the way to say no to all of it.
    let left = steps.map(<[PlanStep]>::to_vec).unwrap_or_else(|| current.parsed_steps());
    if steps.is_some_and(<[PlanStep]>::is_empty) {
        return Err(crate::error::AppError::Invalid("a plan needs at least one step; discard it instead".into()));
    }
    if !left.is_empty() && left.iter().all(|s| s.status == "skipped") {
        return Err(crate::error::AppError::Invalid(
            "every step is skipped, so there is nothing to run; bring one back, or discard the plan".into(),
        ));
    }
    if let Some(s) = steps {
        write_steps(db, id, s).await?;
    }
    let now = now_ts();
    sqlx::query(
        "UPDATE plans SET status = 'approved', approved_at = ?1, updated_at = ?1,
                          edited_by_user = edited_by_user | ?2
         WHERE id = ?3",
    )
    .bind(now)
    .bind(edited)
    .bind(id)
    .execute(db)
    .await?;

    let plan = get(db, id).await?;
    set_plan_mode(db, &plan.chat_id, false).await?;
    // The document on disk is what the model reads back mid-run, so it has to
    // be the plan that was *approved* — including the user's edits to it.
    write_doc(db, &plan).await;
    get(db, id).await
}

/// A replaced, declined or finished plan is a record, not something to change (sweep 10).
fn ensure_live(plan: &Plan) -> AppResult<()> {
    if matches!(plan.status.as_str(), "draft" | "approved" | "executing" | "paused" | "stopped") {
        return Ok(());
    }
    Err(crate::error::AppError::Invalid(format!("that plan is {}, so its steps can't change", plan.status)))
}

/// The user's edit of a plan's steps: only a live plan, and never down to no steps. The list they edited may be older than
/// the run: a step it has begun or finished since is not put back to how it was drawn.
pub async fn rewrite_steps(db: &SqlitePool, id: &str, steps: &[PlanStep]) -> AppResult<()> {
    let _one = STEPS.lock().await;
    let plan = get(db, id).await?;
    ensure_live(&plan)?;
    if steps.is_empty() {
        return Err(crate::error::AppError::Invalid("a plan needs at least one step; discard it instead".into()));
    }
    let mut steps = steps.to_vec();
    if plan.status != "draft" {
        let begun = |s: &str| matches!(s, "in_progress" | "done" | "failed");
        for now in plan.parsed_steps().into_iter().filter(|s| begun(&s.status)) {
            if let Some(s) = steps.iter_mut().find(|s| s.id == now.id && matches!(s.status.as_str(), "pending" | "in_progress")) {
                (s.status, s.note, s.error) = (now.status, now.note, now.error);
            }
        }
    }
    write_steps(db, id, &steps).await?;
    refresh_doc(db, id).await;
    Ok(())
}

/// Turn the waiting plan down and keep planning. A second turn-down is a
/// no-op; a plan that was approved, discarded or replaced keeps its status and
/// its chat's plan mode (sweep 24: rejecting a discarded plan put the chat back in plan mode).
pub async fn reject(db: &SqlitePool, id: &str) -> AppResult<Plan> {
    let plan = get(db, id).await?;
    match plan.status.as_str() {
        "draft" => {}
        "rejected" => return Ok(plan),
        other => {
            return Err(crate::error::AppError::Invalid(format!("that plan is {other}, so there is nothing to turn down")))
        }
    }
    set_status(db, id, "rejected").await?;
    set_plan_mode(db, &plan.chat_id, true).await?;
    get(db, id).await
}

/// A turn is over. An approved plan it left with steps to do no longer reads as
/// running (sweep 27: "Running 0/3" with nothing running): the user's Stop leaves
/// it `stopped`, out of later turns until Continue; a turn that ended by itself or
/// failed leaves it `paused`, still the next turn's task list, so a reply carries
/// on as it did before. A step left in progress goes back to pending, since no
/// turn is working on it. A plan with every step settled is done.
/// → whether it changed a plan.
pub async fn settle_after_turn(db: &SqlitePool, chat_id: &str, stopped: bool) -> AppResult<bool> {
    let mut changed = false;
    let _one = STEPS.lock().await;
    for plan in list_for_chat(db, chat_id).await? {
        if !matches!(plan.status.as_str(), "approved" | "executing") {
            continue;
        }
        changed = true;
        let mut steps = plan.parsed_steps();
        let settled = |s: &PlanStep| matches!(s.status.as_str(), "done" | "skipped" | "failed");
        if !steps.is_empty() && steps.iter().all(settled) {
            set_status(db, &plan.id, "done").await?;
            continue;
        }
        if steps.iter().any(|s| s.status == "in_progress") {
            steps.iter_mut().filter(|s| s.status == "in_progress").for_each(|s| s.status = "pending".into());
            write_steps(db, &plan.id, &steps).await?;
        }
        // Asked to stop after the step in hand, and the turn ended before it looked: stopped all the same,
        // and the request is spent, or the next run would stop after its first step.
        if plan.stop_requested {
            clear_stop(db, &plan.id).await?;
        }
        set_status(db, &plan.id, if stopped || plan.stop_requested { "stopped" } else { "paused" }).await?;
    }
    Ok(changed)
}

/// The app has just started, so no turn is running: a plan a close left mid-run is settled as a turn's end would
/// (it read "Running 1/3" for ever, with no Continue). "Mid-run": a turn began here since it was approved, so one
/// approved and never started keeps its Start button, and one synced from another computer is left to that computer.
/// Goals and automations pick their own chats up again, so theirs are left to them.
pub async fn settle_after_restart(db: &SqlitePool) -> AppResult<()> {
    let chats: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT p.chat_id FROM plans p WHERE p.status IN ('approved', 'executing') AND EXISTS (
             SELECT 1 FROM session_events e WHERE e.chat_id = p.chat_id AND e.kind = 'turn_start' AND e.created_at >= COALESCE(p.approved_at, p.created_at))",
    )
    .fetch_all(db)
    .await?;
    for chat in chats {
        if !crate::goals::is_goal_chat(db, &chat).await && !crate::triggers::restart::owns(db, &chat).await {
            settle_after_turn(db, &chat, false).await?;
        }
    }
    Ok(())
}

/// Continue a stopped or paused plan: it is the next turn's task list again.
/// Like approving, nothing runs until a message follows.
pub async fn resume_plan(db: &SqlitePool, id: &str) -> AppResult<Plan> {
    let plan = get(db, id).await?;
    match plan.status.as_str() {
        "stopped" | "paused" => {}
        "approved" | "executing" => return Ok(plan),
        other => {
            return Err(crate::error::AppError::Invalid(format!("that plan is {other}, so there is nothing to continue")))
        }
    }
    clear_stop(db, id).await?;
    set_status(db, id, "executing").await?;
    get(db, id).await
}

/// Continuing a run the user stopped: the chat's newest plan, if that left it unfinished. One a close cut off, `cut` being
/// when its turn began: only if the plan was at work in it, so the restart paused it since. A plan the user stopped stays stopped.
pub async fn resume_latest_halted(db: &SqlitePool, chat_id: &str, cut: Option<i64>) -> AppResult<()> {
    if let Some(plan) = list_for_chat(db, chat_id).await?.into_iter().max_by_key(|p| p.created_at) {
        if plan.status == "paused" && cut.is_none_or(|at| plan.updated_at >= at) || plan.status == "stopped" && cut.is_none() {
            resume_plan(db, &plan.id).await?;
        }
    }
    Ok(())
}

/// Skip one step of a plan, or bring it back (BU 1). A skipped step is not run: the task list marks it
/// `[-]` and the turn is told to leave it. Only a step not yet started or already skipped changes.
pub async fn set_step_skipped(db: &SqlitePool, plan_id: &str, step_id: &str, skip: bool) -> AppResult<Plan> {
    let _one = STEPS.lock().await;
    let plan = get(db, plan_id).await?;
    ensure_live(&plan)?;
    let mut steps = plan.parsed_steps();
    let step = steps
        .iter_mut()
        .find(|s| s.id == step_id)
        .ok_or_else(|| crate::error::AppError::NotFound(format!("step {step_id} in plan {plan_id}")))?;
    if !matches!(step.status.as_str(), "pending" | "skipped") {
        return Err(crate::error::AppError::Invalid(format!("that step is {}, so it can't be skipped now", step.status)));
    }
    step.status = if skip { "skipped" } else { "pending" }.into();
    write_steps(db, plan_id, &steps).await?;
    // A skip in a waiting plan is the user's version of it, as an edit is:
    // the approve button says "Approve my version" (BU 2).
    sqlx::query("UPDATE plans SET edited_by_user = 1 WHERE id = ?1 AND status = 'draft'")
        .bind(plan_id)
        .execute(db)
        .await?;
    refresh_doc(db, plan_id).await;
    get(db, plan_id).await
}

/// "Discard plan" (BU 4): the user's "never mind". The waiting plan is
/// declined and the chat leaves plan mode, unlike a rejection, which keeps
/// planning. Only a plan still waiting can be discarded.
pub async fn discard(db: &SqlitePool, id: &str) -> AppResult<Plan> {
    let plan = get(db, id).await?;
    if plan.status != "draft" {
        return Err(crate::error::AppError::Invalid(format!("that plan is {}, so there is nothing to discard", plan.status)));
    }
    // Its own status, not "rejected": a discard ends the revision chain, so
    // the next plan is not marked against it.
    set_status(db, id, "discarded").await?;
    set_plan_mode(db, &plan.chat_id, false).await?;
    get(db, id).await
}

/// The skipped steps, for the run's record: "; steps 3 and 4 skipped", or
/// nothing when none are (BU 1).
pub fn skipped_note(plan: &Plan) -> String {
    let n: Vec<String> = plan
        .parsed_steps()
        .iter()
        .enumerate()
        .filter(|(_, s)| s.status == "skipped")
        .map(|(i, _)| (i + 1).to_string())
        .collect();
    match n.as_slice() {
        [] => String::new(),
        [one] => format!("; step {one} skipped"),
        [rest @ .., last] => format!("; steps {} and {last} skipped", rest.join(", ")),
    }
}

/// A deleted chat's plans go with it (sweep 10): plans have no foreign key
/// onto chats, so they outlived the chat, and its plan tab still showed them.
/// Their documents go too, but only ones in the plans folder.
pub async fn delete_for_chat(db: &SqlitePool, chat_id: &str) {
    let docs: Vec<Option<String>> = sqlx::query_scalar("SELECT doc_path FROM plans WHERE chat_id = ?1")
        .bind(chat_id)
        .fetch_all(db)
        .await
        .unwrap_or_default();
    if let Some(root) = docs_root() {
        for p in docs.into_iter().flatten().map(PathBuf::from).filter(|p| p.parent() == Some(root)) {
            let _ = std::fs::remove_file(p);
        }
    }
    let _ = sqlx::query("DELETE FROM plans WHERE chat_id = ?1").bind(chat_id).execute(db).await;
}

/// Plan documents whose plan is gone (migration 079 deleted the rows of
/// plans whose chat no longer exists; SQL can't reach the files) or now has its
/// document under another name (a rename left the old one, before 0.23.14). A document
/// is `<slug>--<plan id>.md` in the plans folder; one whose id matches no plan
/// is removed. Anything else in the folder is left alone. Idempotent.
pub async fn sweep_orphan_docs(db: &SqlitePool, root: &Path) -> usize {
    let Ok(dir) = std::fs::read_dir(root) else { return 0 };
    let mut removed = 0;
    for path in dir.flatten().map(|e| e.path()) {
        let Some(id) = path
            .extension()
            .filter(|x| *x == "md")
            .and_then(|_| path.file_stem()?.to_str()?.rsplit_once("--").map(|(_, id)| id.to_string()))
        else {
            continue;
        };
        let known: Result<Option<Option<String>>, _> = sqlx::query_scalar("SELECT doc_path FROM plans WHERE id = ?1").bind(&id).fetch_optional(db).await;
        let stale = match known {
            Err(_) | Ok(Some(None)) => false,
            Ok(None) => true,
            Ok(Some(Some(doc))) => Path::new(&doc).file_name() != path.file_name(),
        };
        if stale && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// "Finish this step, then stop" (0.12.1). Recorded rather than acted on
/// immediately: the turn is mid-tool-call, and interrupting there is the
/// cancellation this exists to avoid.
pub async fn request_stop(db: &SqlitePool, id: &str) -> AppResult<()> {
    // A flag left on a waiting plan would stop its run after the first step.
    let status = get(db, id).await?.status;
    if !matches!(status.as_str(), "approved" | "executing") {
        return Err(crate::error::AppError::Invalid(format!("that plan is {status}, so there is nothing to stop")));
    }
    sqlx::query("UPDATE plans SET stop_requested = 1, updated_at = ?1 WHERE id = ?2")
        .bind(now_ts())
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// Take the request off the plan once the loop has honoured it, so a later run
/// of the same plan doesn't stop on a stale flag.
pub async fn clear_stop(db: &SqlitePool, id: &str) -> AppResult<()> {
    sqlx::query("UPDATE plans SET stop_requested = 0, updated_at = ?1 WHERE id = ?2")
        .bind(now_ts())
        .bind(id)
        .execute(db)
        .await?;
    Ok(())
}

/// Hang a sub-agent's plan off the plan its leader is executing, so the two
/// render as one tree rather than as unrelated checklists in chats the user has
/// to go and find. Best-effort by design: a subchat whose parent has no active
/// plan is simply a plan with no parent.
pub async fn link_to_parent_plan(db: &SqlitePool, plan_id: &str, chat_id: &str) -> AppResult<()> {
    let parent_chat: Option<String> =
        sqlx::query_scalar("SELECT parent_chat_id FROM chats WHERE id = ?1")
            .bind(chat_id)
            .fetch_optional(db)
            .await?
            .flatten();
    let Some(parent_chat) = parent_chat else {
        return Ok(());
    };
    // Whichever zone the leader's plan was filed under: this side cannot know it.
    let parent: Option<Plan> = sqlx::query_as(&format!(
        "SELECT {PLAN_COLS} FROM plans
         WHERE chat_id = ?1 AND status IN ('approved', 'executing', 'paused')
         ORDER BY created_at DESC LIMIT 1"
    ))
    .bind(&parent_chat)
    .fetch_optional(db)
    .await?;
    let Some(parent) = parent else {
        return Ok(());
    };
    sqlx::query("UPDATE plans SET parent_plan_id = ?1, updated_at = ?2 WHERE id = ?3")
        .bind(&parent.id)
        .bind(now_ts())
        .bind(plan_id)
        .execute(db)
        .await?;
    Ok(())
}

/// Every plan in this chat and in the subchats descended from it — the leader's
/// and its sub-agents', which is the first surface Multizone orchestration has
/// had for holding a task at all.
pub async fn tree_for_chat(db: &SqlitePool, chat_id: &str) -> AppResult<Vec<Plan>> {
    let rows = sqlx::query_as::<_, Plan>(&format!(
        "WITH RECURSIVE descendants(id) AS (
             SELECT ?1
             UNION
             SELECT c.id FROM chats c JOIN descendants d ON c.parent_chat_id = d.id
         )
         SELECT {PLAN_COLS} FROM plans
         WHERE chat_id IN (SELECT id FROM descendants)
         ORDER BY created_at ASC"
    ))
    .bind(chat_id)
    .fetch_all(db)
    .await?;
    Ok(rows)
}

// ── Handing an approved plan to the executing turn ───────────────────────────

/// The task list injected into the system prompt of a turn that has an approved
/// plan. This is the "cannot silently substitute a different plan" half: the
/// steps come out of the table the user approved, on every request of the turn,
/// so drift is corrected each time the model is called rather than merely
/// discouraged once.
pub fn task_list_block(plan: &Plan) -> String {
    let steps = plan.parsed_steps();
    let mut out = String::from(
        "## The approved plan\n\n\
         The user approved this plan. It is the task list for this turn — work through it in \
         order. Do not re-plan, reorder, or substitute steps: if the plan turns out to be wrong, \
         say so and stop rather than quietly doing something else.\n\n",
    );
    if !plan.title.trim().is_empty() {
        out.push_str(&format!("**{}**\n\n", plan.title.trim()));
    }
    if let Some(goal) = plan.goal.as_deref().map(str::trim).filter(|g| !g.is_empty()) {
        out.push_str(&format!("Goal: {goal}\n\n"));
    }
    if let Some(ctx) = plan.context.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        out.push_str(&format!("### Context agreed with the plan\n\n{ctx}\n\n"));
    }
    for (i, s) in steps.iter().enumerate() {
        let mark = match s.status.as_str() {
            "done" => "x",
            "in_progress" => ">",
            "skipped" => "-",
            "failed" => "!",
            _ => " ",
        };
        out.push_str(&format!("{}. [{mark}] {}", i + 1, s.step));
        if let Some(intent) = s.intent.as_deref().filter(|t| !t.trim().is_empty()) {
            out.push_str(&format!(" — {intent}"));
        }
        if !s.files.is_empty() {
            out.push_str(&format!(" (files: {})", s.files.join(", ")));
        }
        if let Some(err) = s.error.as_deref().filter(|t| !t.trim().is_empty()) {
            out.push_str(&format!(" [failed earlier: {err}]"));
        }
        out.push('\n');
        // The specification, indented under its step. This is the half of the
        // plan that says *how*, and a turn executing from headings alone is
        // re-deciding everything the user already approved.
        if let Some(detail) = s.detail.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            for line in detail.lines() {
                out.push_str(&format!("   {line}\n"));
            }
        }
        if let Some(acc) = s.acceptance.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            out.push_str(&format!("   Done when: {acc}\n"));
        }
        if s.detail.is_some() || s.acceptance.is_some() {
            out.push('\n');
        }
    }
    if let Some(doc) = plan.doc_path.as_deref().filter(|p| !p.is_empty()) {
        out.push_str(&format!(
            "\nThe full plan is also written to `{doc}` — read it back with `read_plan` if this \
             summary has been compacted out of your context.\n"
        ));
    }
    if plan.edited_by_user {
        out.push_str(
            "\nThe user edited this plan before approving it — the steps above are theirs, \
             not the ones you proposed.\n",
        );
    }
    out.push_str(
        "\nKeep the plan's state current with `update_plan`: send every step, in this order, \
         with exactly one marked `in_progress`. Step text is fixed — only the statuses are \
         yours to change.\n\n\
         Steps marked `[-]` are skipped: the user chose not to run them, so leave them as they are.\n\n\
         A step that fails does not have to end the run: mark it `failed` with a `note` saying \
         why, then decide — carry on with the steps that do not depend on it, or stop and \
         report. Say which you chose. The user may also strike a step or add one while you \
         work; the list above is re-read on every step, so treat it as current and do not \
         reinstate something they removed.\n",
    );
    out
}

/// The system snippet a chat in plan mode gets.
///
/// Investigate first (a plan written without looking describes an imagined
/// codebase), then a *short* plan. The earlier version asked every step for
/// rejected alternatives, risks and acceptance criteria in "several
/// paragraphs", and got plans nobody wanted to read before approving.
pub fn plan_mode_preamble() -> String {
    "## Plan mode is active\n\n\
     The user wants to agree the work before it happens. Tools that change anything are \
     withheld this turn; every read-only tool is still there. Use them: read the files and \
     search before you plan. If the request is ambiguous in a way that changes the plan, ask \
     with `ask_user` first, several questions in one call. A choice the request leaves open and \
     the user would want a say in (which service, API or library, which approach) is such an \
     ambiguity: ask it now rather than writing \"decide X\" into the plan as a step.\n\n\
     ### Keep the plan short and scannable\n\n\
     The user should be able to read it in under a minute.\n\n\
     - **3–7 steps** for most work. Each `step` is a few words naming the change.\n\
     - **`detail`: one to three lines** — what changes and how, with the specific names, files \
       or values that matter. No essays, no restating the request, no list of alternatives \
       unless the choice is genuinely open.\n\
     - **`files`**: the files the step touches, when there are any.\n\
     - **`context`**: a few lines at most — a key decision or assumption, and open questions \
       only if they are real. Leave it out if there is nothing to say.\n\
     - Set `risk` above low only when it is.\n\n\
     Plan only what the run can do: `exit_plan_mode` lists the tools it will have. A check \
     those tools cannot run (a build or tests with no tool that runs commands) goes in \
     `context` for the user, not in the steps.\n\n\
     ### Filing it\n\n\
     Pass the whole plan to `exit_plan_mode` in one call (use `draft_plan_step` only for a long \
     plan you want to build up). That call is the request for approval: do not also ask in \
     prose, and do not restate the plan in your answer. If the user turns it down, revise.\n\n\
     If the request turns out to be a question with a short answer, just answer it and do not \
     file a plan."
        .to_string()
}

/// The system snippet a chat gets when planning is available and *not* on.
///
/// Nothing said so before 0.14.6. Plan mode existed entirely in one tool
/// description among twenty, and the one thing the prompt did say about planning
/// pointed at `update_plan` — a different tool, for progress on work already
/// under way. So a user asking in plain words for a plan reliably got a numbered
/// list in prose: correct-looking, and impossible to edit, reorder, approve or
/// execute. This is the missing sentence.
pub fn plan_offer_preamble() -> String {
    "## Plans the user can act on\n\n\
     `enter_plan_mode` is how you give the user a plan. It produces an ordered list of steps \
     they read, reorder, rewrite and approve, and the approved version becomes the task list you \
     are then held to. A plan written as prose in your answer is none of those things — nobody \
     can edit it, nothing executes it, and it is the wrong answer to a request for a plan.\n\n\
     Call `enter_plan_mode` when the user asks for a plan, an approach, an outline or a strategy; \
     when they ask you to hold off, check first, or not start yet; when the request is a large \
     deliverable whose shape should be agreed before the effort goes in; or when work you have \
     started turns out bigger or riskier than they are likely to have pictured.\n\n\
     The test is simple: **if you are about to write out a numbered list of what you are going \
     to do, call `enter_plan_mode` instead.** Do not ask permission to plan first — asking and \
     then waiting costs the user a round trip to reach a tool you could have called. Answer a \
     short question directly; do not plan work you can just do in a step or two."
        .to_string()
}

/// The one-line form of the offer (0.18.1), behind the `planOfferFull` setting.
///
/// The full block above repeats the `enter_plan_mode` description almost word
/// for word, so the rule exists three times in a request (tool schema, loop
/// preamble, this). Whether one pointer plus the schema is enough was never
/// isolated: the commit that added the block also started offering the tool to
/// read-only zones, which may have been the whole fix. This is the other arm
/// of that test. Default stays on the full block until the short one is shown
/// to reach the tool on "plan this for me" from a read-only zone.
pub fn plan_offer_line() -> String {
    "`enter_plan_mode` is how you give the user a plan they can edit, reorder and approve. \
     A plan written as prose is the wrong answer to a request for one."
        .to_string()
}

/// Phrases that read as "give me a plan".
///
/// Deliberately phrases and not the bare word `plan`: this chat is full of
/// sentences like "the plan I approved yesterday" and "read plan.md", and a
/// detector that fired on those would spend the user's turn proposing a plan
/// they did not ask for. Everything here has a requesting verb, a determiner, or
/// an explicit hold-off attached.
const PLAN_REQUEST_PHRASES: &[&str] = &[
    "make a plan",
    "make me a plan",
    "write a plan",
    "write me a plan",
    "give me a plan",
    "need a plan",
    "want a plan",
    "come up with a plan",
    "draw up a plan",
    "draft a plan",
    "propose a plan",
    "suggest a plan",
    "create a plan",
    "build a plan",
    "put together a plan",
    "a plan for",
    "a plan to",
    "plan of attack",
    "plan this",
    "plan it out",
    "plan out",
    "plan first",
    "plan mode",
    "planning mode",
    "detailed plan",
    "step-by-step plan",
    "step by step plan",
    "implementation plan",
    "before you start",
    "before we start",
    "before you begin",
    "before doing anything",
    "before you do anything",
    "don't start until",
    "do not start until",
    "how would you approach",
    "how you would approach",
    "how would you go about",
    "what's your plan for",
    "what is your plan for",
    "what's your approach",
    "what is your approach",
    "your approach to",
    "outline the steps",
    "outline how",
    "think this through first",
    // 4 Dec session prep: phrasings that still stopped at the approval card.
    "can you plan",
    "could you plan",
    "would you plan",
    "please plan",
    "plan how to",
    "plan how we",
    "'d like a plan",
    "would like a plan",
    "before any changes",
    "before making any changes",
    "before changing anything",
    "don't change anything yet",
    "do not change anything yet",
];

/// Does this message read as a request for a plan?
///
/// Used to *remind* the model that `enter_plan_mode` exists, and (setting
/// `planAskedSkipsApproval`) to let its call skip the approval card. Never to
/// enter the mode on the user's behalf — so a false positive costs a sentence
/// and, at worst, a plan the user still approves before anything runs.
pub fn reads_as_plan_request(text: &str) -> bool {
    // Normalise the apostrophes a phone or a word processor produces, so
    // "what’s your approach" matches the same phrase as "what's your approach".
    let lower = text.to_lowercase().replace(['\u{2019}', '\u{02BC}'], "'");
    let hay = lower.split_whitespace().collect::<Vec<_>>().join(" ");
    if hay.is_empty() {
        return false;
    }
    // "plan the migration" — the word as the opening imperative is unambiguous
    // in a way it is nowhere else in a sentence.
    if hay.starts_with("plan ") {
        return true;
    }
    PLAN_REQUEST_PHRASES.iter().any(|p| hay.contains(p))
}

/// Words that approve a plan on their own ("looks good", "go ahead").
const APPROVE_PHRASES: &[&str] = &[
    "i approve", "approve", "approved", "looks good", "look good", "looks great", "lgtm",
    "go ahead", "go for it", "do it", "yes", "yep", "yeah", "yup", "ship it", "sounds good",
    "proceed", "let's go", "lets go", "run it", "start", "execute", "carry on", "make it so",
    "all good", "good to go", "go", "begin",
];

/// Words that may sit around an approval without changing it ("ok, go ahead
/// please"). None of them approves anything by itself.
const APPROVE_FILLER: &[&str] = &[
    "ok", "okay", "sure", "please", "thanks", "thank you", "great", "perfect", "fine", "cool",
    "nice", "good", "it", "that", "this", "the plan", "plan", "now", "then", "and", "so",
    "with it", "ahead",
];

/// Is this reply to a waiting plan an approval of it (0.22.1)?
///
/// Deliberately narrow, because a false yes runs a plan the user meant to
/// change: the message must be short, and every word of it must belong to an
/// approval phrase or to filler around one. "looks good, go ahead" approves;
/// "looks good but drop step 3", "not yet" and "change step 3 to …" do not —
/// the leftover words are what make them feedback, and feedback goes to the
/// model as an ordinary message.
pub fn reads_as_approval(text: &str) -> bool {
    let lower = text.to_lowercase().replace(['\u{2019}', '\u{02BC}'], "'");
    if lower.chars().count() > 60 || lower.contains('?') {
        return false;
    }
    let cleaned: String = lower
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '\'' || c.is_whitespace() { c } else { ' ' })
        .collect();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    if words.is_empty() || words.len() > 8 {
        return false;
    }
    fn split(list: &[&'static str]) -> Vec<Vec<&'static str>> {
        list.iter().map(|p| p.split(' ').collect()).collect()
    }
    let (approve, filler) = (split(APPROVE_PHRASES), split(APPROVE_FILLER));
    let (mut i, mut approved) = (0, false);
    'words: while i < words.len() {
        // Longest phrase first, so "go ahead" is not read as "go" + leftover.
        for (list, strong) in [(&approve, true), (&filler, false)] {
            let best = list
                .iter()
                .filter(|p| words[i..].starts_with(p))
                .map(|p| p.len())
                .max();
            if let Some(n) = best {
                approved |= strong;
                i += n;
                continue 'words;
            }
        }
        return false;
    }
    approved
}

/// Which steps a reply to a waiting plan approves (BU 1): "only do steps 1 and 2", "just the first two",
/// "skip step 3", "go ahead but skip steps 3 and 4", "everything except step 2". The 0-based indexes to
/// run, or `None` when the message is anything else. As narrow as [`reads_as_approval`]: every word outside
/// the one step selection must be approval or filler, so "skip the tests in step 2", "only step 3 is
/// unclear" and "why only steps 1 and 2?" are feedback, not a partial approval.
/// True beside them when the reply named the steps to leave out, so it says nothing of the ones kept.
pub fn steps_from_reply(text: &str, total: usize) -> Option<(Vec<usize>, bool)> {
    const NUMBERS: [&str; 10] = ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"];
    const EXTRA: &[&str] = &[
        "only", "just", "do", "run", "for", "now", "the", "then", "but", "skip", "except", "without", "all",
        "everything", "rest", "of", "and", "implement", "steps", "step",
    ];
    let lower = text.to_lowercase().replace(['\u{2019}', '\u{02BC}'], "'");
    if total == 0 || lower.chars().count() > 80 || lower.contains('?') {
        return None;
    }
    // "1-3" is a range: the dash spaced out so it reads as a word.
    let cleaned: String = lower
        .replace(['-', '\u{2013}', '\u{2014}'], " - ")
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '\'' || c == '-' || c.is_whitespace() { c } else { ' ' })
        .collect();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    if words.is_empty() || words.len() > 16 {
        return None;
    }
    // A number past the plan is no step: a range up to it would be written out in full.
    let num = |w: &str| -> Option<usize> {
        w.parse().ok().or_else(|| NUMBERS.iter().position(|n| *n == w).map(|i| i + 1)).filter(|n| *n <= total)
    };
    // A list after "step(s)": "1 2 and 4", "1 to 3", "1 - 3".
    let list = |mut j: usize| -> Option<(Vec<usize>, usize)> {
        let mut out = vec![num(words.get(j)?)?];
        j += 1;
        loop {
            let next = words.get(j + 1).and_then(|w| num(w));
            match (words.get(j).copied(), next) {
                (Some("and"), Some(n)) => {
                    out.push(n);
                    j += 2;
                }
                (Some("to" | "through" | "thru" | "-"), Some(n)) => {
                    let from = *out.last()?;
                    if n < from {
                        return None;
                    }
                    out.extend((from + 1)..=n);
                    j += 2;
                }
                (Some(w), _) if num(w).is_some() => {
                    out.push(num(w)?);
                    j += 1;
                }
                _ => return Some((out, j)),
            }
        }
    };
    let mut picked: Option<(Vec<usize>, usize, usize)> = None;
    let mut i = 0;
    while i < words.len() {
        let found = match words[i] {
            "step" | "steps" => list(i + 1).map(|(l, end)| (l, i, end)),
            // "the first two (steps)"
            "first" => words.get(i + 1).and_then(|w| num(w)).map(|n| {
                let end = if matches!(words.get(i + 2), Some(&("step" | "steps"))) { i + 3 } else { i + 2 };
                ((1..=n).collect(), i, end)
            }),
            _ => None,
        };
        match found {
            Some(f) if picked.is_none() => {
                i = f.2;
                picked = Some(f);
            }
            Some(_) => return None, // two selections: not a simple partial approval
            None => i += 1,
        }
    }
    let (nums, start, end) = picked?;
    // Skip mode when "skip", "except", "without" or "all/everything but" leads into the selection.
    let before: Vec<&str> = words[..start].iter().rev().copied().filter(|w| !matches!(*w, "the" | "only" | "just")).collect();
    // "skip the rest, only do step 1" says the same thing twice.
    let skips = (0..before.len()).filter(|i| matches!(before[*i], "skip" | "except" | "without") && (*i == 0 || before[i - 1] != "rest")).count();
    let (skip, others) = match before.as_slice() {
        [w, ..] if matches!(*w, "skip" | "except" | "without") => (true, skips - 1),
        ["but", w, ..] if matches!(*w, "all" | "everything") => (true, skips),
        _ => (false, skips),
    };
    // "skip all but step 2", "just skip to step 3": which steps that leaves is the model's to work out.
    if others > 0 {
        return None;
    }
    if !skip && !words.iter().any(|w| matches!(*w, "only" | "just")) {
        return None;
    }
    let allowed = |w: &str| {
        EXTRA.contains(&w) || APPROVE_PHRASES.iter().chain(APPROVE_FILLER).any(|p| p.split(' ').any(|x| x == w))
    };
    if !words[..start].iter().chain(&words[end..]).all(|w| allowed(w)) {
        return None;
    }
    if nums.iter().any(|n| *n == 0 || *n > total) {
        return None;
    }
    let keep: Vec<usize> = (0..total).filter(|i| nums.contains(&(i + 1)) != skip).collect();
    (!keep.is_empty()).then_some((keep, skip))
}

/// Pushed into a turn when a plan is waiting and the user's message was not
/// read as approving it: say what to do with a reply rather than leave the
/// model to guess whether it may start.
pub fn plan_feedback_note(plan: &Plan) -> String {
    let mut note = String::from(
        "# Note\n\
         The plan you filed is still waiting for the user's approval, and their message above did \
         not approve it. If it asks for changes, revise the plan and file it again with \
         `exit_plan_mode`. If it is a question, answer it and leave the plan waiting. Do not start \
         the work.",
    );
    // Without this the revision starts from the model's own proposal and the
    // user's rewording of a step is silently lost (4 Dec plan-mode run).
    if plan.edited_by_user {
        note.push_str(
            "\n\nThe user edited the plan after you filed it. Revise from their version below, \
             keeping their wording unless their message says otherwise:\n\n",
        );
        for (i, s) in plan.parsed_steps().iter().enumerate() {
            note.push_str(&format!("{}. {}", i + 1, s.step));
            if let Some(d) = s.detail.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
                note.push_str(&format!(" — {d}"));
            }
            // A revision filed every step pending, so a skip quietly came back (sweep 10).
            if s.status == "skipped" {
                note.push_str(" [the user skipped this step: leave it out unless their message brings it back]");
            }
            note.push('\n');
        }
    }
    note
}

/// The reminder pushed into a turn whose opening message asks for a plan.
///
/// A note in the message list rather than another system snippet, deliberately:
/// it varies with every message, and a volatile snippet at the front of the
/// system prompt invalidates the prefix cache for the whole conversation behind
/// it. Phrased as a reminder because the detector is a guess — the model is
/// better placed to know whether this particular sentence wanted a plan.
pub fn plan_request_nudge() -> String {
    "# Note\n\
     That message reads as a request for a plan. If it is one, `enter_plan_mode` is how you \
     give them a plan they can reorder, edit and approve — writing the steps out in prose \
     instead is the thing to avoid, since nothing can act on it. Call it now rather than asking \
     whether you should. If they meant something else, ignore this."
        .to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn api_plan_carries_step_list_beside_the_json_string() {
        let plan = Plan {
            id: "p".into(), chat_id: "c".into(), zone_id: None, parent_plan_id: None,
            title: "t".into(), goal: None, context: None, doc_path: None,
            steps: r#"[{"id":"s1","step":"One","status":"done"},{"id":"s2","step":"Two"}]"#.into(),
            status: "draft".into(), edited_by_user: false, stop_requested: false,
            created_at: 0, updated_at: 0, approved_at: None, approved_via: None,
        };
        let v = plan.to_api();
        assert!(v["steps"].is_string(), "steps stays the JSON string");
        assert_eq!(v["stepList"].as_array().map(Vec::len), Some(2));
        assert_eq!(v["stepList"][0]["step"], "One");
    }

    #[test]
    fn run_turns_match_the_window() {
        let ts = include_str!("../../src/lib/systemTurn.ts");
        assert!(ts.contains(&format!("\"{TURN_APPROVED}\"")) && ts.contains(&format!("\"{TURN_CONTINUE}\"")));
    }

    use super::*;

    /// The mode's whole promise is that nothing changes while it is on, so the
    /// allowlist is tested from the deny side: every tool that mutates must be
    /// out. A new mutating tool added without thinking about plan mode fails
    /// here rather than in a user's working tree.
    #[test]
    fn mutating_tools_are_withheld() {
        for name in [
            "write",
            "edit",
            "delete_file",
            "move_file",
            "copy_file",
            "create_folder",
            "bash",
            "wsl_exec",
            "execute_code",
            "http_request",
            "terminal_start",
            "terminal_write",
            "terminal_stop",
            "app_control",
            "spawn_subagent",
            "send_subchat_message",
            "save_memory",
            "delete_memory",
            "create_skill",
            "update_skill",
            "change_zone",
            "tag_chat",
            "compact_context",
            "post_note",
        ] {
            assert!(
                !allowed_in_plan_mode(name),
                "{name} is available in plan mode but changes something"
            );
        }
    }

    /// The research half of the mode. Planning is *made of* reading, and a plan
    /// written without searching is the failure 0.14.6 exists to fix — so the
    /// tools that do the reading are asserted present, not merely not-denied.
    #[test]
    fn reads_and_the_mode_itself_survive() {
        for name in [
            "read",
            "read",
            "glob",
            "grep",
            "search_local_files",
            "smart_search",
            "smart_fetch",
            "smart_crawl",
            "ask_user",
            "update_plan",
            "exit_plan_mode",
            "draft_plan_step",
            "read_plan",
        ] {
            assert!(allowed_in_plan_mode(name), "{name} should survive plan mode");
        }
    }

    /// An unknown tool — an MCP server's, or one added later — is withheld.
    #[test]
    fn unknown_tools_are_withheld() {
        assert!(!allowed_in_plan_mode("mcp__github__create_issue"));
        assert!(!allowed_in_plan_mode("some_tool_invented_next_year"));
    }

    #[test]
    fn steps_are_sanitized_rather_than_rejected() {
        let raw = vec![
            json!("just a string"),
            json!({ "step": "  padded  ", "risk": "HIGH", "status": "completed",
                    "files": ["a.rs", "  ", "b.rs"], "intent": "why" }),
            json!({ "step": "", "risk": "low" }),
            json!({ "step": "bad enums", "risk": "catastrophic", "status": "wobbling" }),
            json!(42),
        ];
        let steps = sanitize_steps(&raw);
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0].step, "just a string");
        assert_eq!(steps[0].risk, "low");
        assert_eq!(steps[1].step, "padded");
        assert_eq!(steps[1].risk, "high");
        assert_eq!(steps[1].status, "done");
        assert_eq!(steps[1].files, vec!["a.rs", "b.rs"]);
        // An enum we don't recognise falls back rather than failing the call.
        assert_eq!(steps[2].risk, "low");
        assert_eq!(steps[2].status, "pending");
    }

    #[test]
    fn a_reply_naming_steps_works_on_one_step_and_on_twenty() {
        // One step: naming it is the whole plan; skipping it leaves nothing, so it is feedback.
        assert_eq!(steps_from_reply("only step 1", 1).map(|r| r.0), Some(vec![0]));
        assert_eq!(steps_from_reply("skip step 1", 1), None);
        assert_eq!(steps_from_reply("just the first two", 1), None);
        // Twenty: two-digit numbers, ranges and skips past ten.
        let run = |t: &str| steps_from_reply(t, 20).map(|r| r.0);
        assert_eq!(run("only do steps 11 to 20"), Some((10..20).collect()));
        assert_eq!(run("skip steps 15 and 16"), Some((0..20).filter(|i| *i != 14 && *i != 15).collect()));
        assert_eq!(run("just the first ten"), Some((0..10).collect()));
        assert_eq!(run("only step 21"), None);
    }

    #[test]
    fn a_reply_naming_steps_approves_those_and_skips_the_rest() {
        let run = |t: &str| steps_from_reply(t, 4).map(|r| r.0);
        assert_eq!(run("Only do steps 1 and 2 for now"), Some(vec![0, 1]));
        assert_eq!(run("only do steps 1 and 2 for now…"), Some(vec![0, 1]));
        assert_eq!(run("just the first two"), Some(vec![0, 1]));
        assert_eq!(run("Just do the first 3 steps please"), Some(vec![0, 1, 2]));
        assert_eq!(run("only step 2"), Some(vec![1]));
        assert_eq!(run("steps 1-3 only"), Some(vec![0, 1, 2]));
        assert_eq!(run("just do steps 1, 2 and 4"), Some(vec![0, 1, 3]));
        assert_eq!(run("only steps one to three"), Some(vec![0, 1, 2]));
        assert_eq!(run("skip step 3"), Some(vec![0, 1, 3]));
        assert_eq!(run("Looks good, go ahead but skip steps 3 and 4"), Some(vec![0, 1]));
        assert_eq!(run("do everything except step 2"), Some(vec![0, 2, 3]));
        assert_eq!(run("all but step 4"), Some(vec![0, 1, 2]));
        assert_eq!(run("skip the first two"), Some(vec![2, 3]));
        // Feedback, questions and anything else stay messages to the model.
        for no in [
            "change step 3 to use postgres",
            "only step 3 is unclear",
            "skip the tests in step 2",
            "don't skip step 3",
            "why only steps 1 and 2?",
            "just do steps 1 and 2 but use postgres",
            "merge steps 1 and 2",
            "do steps 1 and 2",
            "only do step 7",
            "skip steps 1 to 4",
            "only do step 1 and skip step 3",
            "go ahead",
            "",
        ] {
            assert_eq!(run(no), None, "{no}");
        }
        assert_eq!(steps_from_reply("only step 1", 0), None, "no steps, nothing to pick");
    }

    #[test]
    fn short_approvals_approve_and_feedback_does_not() {
        for yes in [
            "approve", "Looks good, go ahead", "yes do it", "LGTM!", "ok go", "go ahead please",
            "Yes.", "sounds good, let\u{2019}s go", "approve the plan", "👍 ship it",
        ] {
            assert!(reads_as_approval(yes), "should approve: {yes}");
        }
        for no in [
            "change step 3 to use serde", "looks good but drop step 2", "no", "not yet",
            "don't do it", "ok", "thanks", "go ahead?", "yes, and also add a step for docs",
            "wait", "",
            "yes yes yes yes yes yes yes yes yes",
        ] {
            assert!(!reads_as_approval(no), "should not approve: {no}");
        }
    }

    /// Build a plan row without a database, for the pure rendering tests below.
    fn fixture(steps: &[Value]) -> Plan {
        Plan {
            id: "p1".into(),
            chat_id: "c1".into(),
            zone_id: None,
            parent_plan_id: None,
            title: "Add plan mode".into(),
            goal: Some("ship 0.12.0".into()),
            context: Some("Scoped to the primary chat only.".into()),
            doc_path: Some("/tmp/plans/add-plan-mode--p1.md".into()),
            steps: serde_json::to_string(&sanitize_steps(steps)).unwrap(),
            status: "approved".into(),
            edited_by_user: true,
            stop_requested: false,
            approved_via: None,
            created_at: 0,
            updated_at: 0,
            approved_at: Some(1),
        }
    }

    /// Feedback on an edited plan carries the user's version, so a revision
    /// does not start from the model's original and drop their wording.
    #[test]
    fn feedback_note_carries_the_users_edits() {
        let mut plan = fixture(&[
            json!({ "step": "Store a due date" }),
            json!({ "step": "Parse --due and reject bad dates", "detail": "exit 1 on 2026-02-30" }),
        ]);
        let note = plan_feedback_note(&plan);
        assert!(note.contains("edited the plan"));
        assert!(note.contains("2. Parse --due and reject bad dates — exit 1 on 2026-02-30"));
        plan.edited_by_user = false;
        let note = plan_feedback_note(&plan);
        assert!(!note.contains("edited the plan") && !note.contains("Parse --due"));
        assert!(note.contains("revise the plan"));
    }

    #[test]
    fn task_list_names_the_user_edit() {
        let plan = fixture(&[
            json!({ "step": "migration", "files": ["033.sql"], "status": "done" }),
            json!({ "step": "gate the tools", "intent": "hard enforcement" }),
        ]);
        let block = task_list_block(&plan);
        assert!(block.contains("1. [x] migration"));
        assert!(block.contains("(files: 033.sql)"));
        assert!(block.contains("gate the tools — hard enforcement"));
        assert!(block.contains("The user edited this plan"));
    }

    /// The whole point of 0.14.6: the executing turn is handed the *detail* it
    /// was approved on, not just the headings. A plan whose specifications stop
    /// at the approval card is a plan the model re-invents while running it.
    #[test]
    fn task_list_carries_the_specification() {
        let plan = fixture(&[json!({
            "step": "Typography",
            "detail": "11pt body on 1.15 leading.\n65–75 characters per line.",
            "acceptance": "A printed page measures 65–75 characters.",
        })]);
        let block = task_list_block(&plan);
        assert!(block.contains("   11pt body on 1.15 leading."));
        assert!(block.contains("   65–75 characters per line."));
        assert!(block.contains("Done when: A printed page measures"));
        assert!(block.contains("Context agreed with the plan"));
        assert!(block.contains("Scoped to the primary chat only."));
        // The document is named so a compacted turn knows where to look.
        assert!(block.contains("add-plan-mode--p1.md"));
        assert!(block.contains("read_plan"));
    }

    #[test]
    fn detail_and_acceptance_survive_sanitizing() {
        let steps = sanitize_steps(&[json!({
            "step": "Typography",
            "detail": "  **11pt** body  ",
            "acceptance": " measured ",
        })]);
        assert_eq!(steps[0].detail.as_deref(), Some("**11pt** body"));
        assert_eq!(steps[0].acceptance.as_deref(), Some("measured"));
        assert!(steps[0].is_thin(), "a six-word detail is a heading, not a plan");
    }

    /// Over-long detail is truncated rather than refused. Losing the call would
    /// throw away the thinking that produced the other 6 000 characters.
    #[test]
    fn oversized_detail_is_clamped_not_rejected() {
        let long = "x".repeat(MAX_DETAIL_CHARS + 500);
        let steps = sanitize_steps(&[json!({ "step": "big", "detail": long })]);
        let detail = steps[0].detail.as_deref().unwrap();
        assert!(detail.starts_with("xxxx"));
        assert!(detail.contains("truncated"));
        assert!(!steps[0].is_thin());
    }

    /// `clamp_text` cuts on characters, not bytes — a plan written in Japanese
    /// or containing an em dash must not panic on the boundary.
    #[test]
    fn clamping_respects_character_boundaries() {
        let s = "日本語のテキスト — with an em dash";
        assert_eq!(clamp_text(s, 400), s);
        let cut = clamp_text(s, 3);
        assert!(cut.starts_with("日本語"));
        assert!(cut.contains("truncated"));
    }

    /// The document is the plan, not a summary of it: everything the approval
    /// card shows has to be readable from the file weeks later.
    #[test]
    fn the_document_holds_the_whole_plan() {
        let plan = fixture(&[
            json!({
                "step": "Typography",
                "intent": "legibility",
                "detail": "| Element | Spec |\n|---|---|\n| Body | 11pt |",
                "acceptance": "65–75 characters per line",
                "risk": "medium",
                "files": ["report.tex"],
            }),
            json!({ "step": "Bibliography" }),
        ]);
        let doc = render_doc(&plan);
        assert!(doc.starts_with("# Add plan mode"));
        assert!(doc.contains("**Goal.** ship 0.12.0"));
        assert!(doc.contains("## Context"));
        assert!(doc.contains("### 1. Typography"));
        assert!(doc.contains("risk: **medium**"));
        assert!(doc.contains("files: `report.tex`"));
        assert!(doc.contains("**Why.** legibility"));
        assert!(doc.contains("| Body | 11pt |"));
        assert!(doc.contains("**Done when.** 65–75 characters per line"));
        // A step with nothing but a name still gets its heading, so the
        // numbering in the file matches the numbering everywhere else.
        assert!(doc.contains("### 2. Bibliography"));
    }

    /// The sentences users actually type when they want a plan. Every one of
    /// these produced prose before 0.14.6 unless the user typed the function
    /// name themselves.
    #[test]
    fn plain_requests_for_a_plan_are_recognised() {
        for s in [
            "can you make a plan for this",
            "Plan this out first please",
            "plan the migration",
            "I need a plan before we touch anything",
            "come up with a plan and show me",
            "what's your approach to the report?",
            "what’s your approach to the report?", // curly apostrophe
            "How would you approach writing this?",
            "give me a detailed plan",
            "outline the steps you'd take",
            "don't start until I've seen what you intend",
            "let's do this in plan mode",
            "before you start, tell me what you're going to do",
            "draw up a plan  for   the   rewrite", // odd whitespace
            // The 4 Dec wording: these skip the plan-mode approval card.
            "make a plan",
            "plan this out",
            "What's your plan for the database move?",
            // Phrasings from the 4 Dec plan-mode run that still asked for approval.
            "Can you plan how to add due dates to tasks? Don't change anything yet.",
            "I'd like a plan before any changes: move storage to SQLite",
            "could you plan the SQLite move",
            "please plan how we split the parser",
            "fix the typo in the readme, but don't change anything yet",
        ] {
            assert!(reads_as_plan_request(s), "should have matched: {s}");
        }
    }

    /// Precision matters more than recall: the nudge costs a sentence when it is
    /// right and an unwanted plan proposal when it is wrong, and this app's
    /// conversations are full of the word "plan" meaning something else.
    #[test]
    fn talking_about_a_plan_is_not_asking_for_one() {
        for s in [
            "read plan.md and tell me what it says",
            "the plan I approved yesterday was wrong",
            "did you finish step 3 of the plan?",
            "our floor plan is in the attached PDF",
            "what does the release plan say about 0.13?",
            "thanks, that plan worked",
            "did your plan for the migration work?",
            "what's the plan status",
            "I planned this out yesterday",
            "fix the parser and don't change anything else",
            "the plan however still misses tests",
            "did you plan for the weekend?",
            "that looks like a plan worth trying",
            "approve",
            "",
            "   ",
        ] {
            assert!(!reads_as_plan_request(s), "should not have matched: {s}");
        }
    }

    #[test]
    fn slugs_are_filename_safe() {
        assert_eq!(slug("Add plan mode"), "add-plan-mode");
        assert_eq!(slug("C:/report — v2!"), "c-report-v2");
        assert_eq!(slug("   "), "plan");
        assert_eq!(slug("検索を直す: 第2版"), "検索を直す-第2版");
        assert!(slug(&"very long title ".repeat(20)).len() <= 48);
    }

    async fn pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c1', 'Chat', 0, 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool
    }

    fn step(name: &str, detail: &str) -> PlanStep {
        PlanStep::sanitize(&json!({ "step": name, "detail": detail })).unwrap()
    }

    /// The drafting loop end to end: a header, three steps written one call at a
    /// time, one of them rewritten, then filed. This is the shape 0.14.6 adds —
    /// a plan built over several turns of thought rather than squeezed into one
    /// argument blob — so it is asserted as a sequence, not per function.
    #[tokio::test]
    async fn a_plan_is_drafted_a_step_at_a_time_then_filed() {
        let db = pool().await;

        let draft = open_working_draft(
            &db,
            "c1",
            None,
            Some("Report"),
            Some("A finished report"),
            Some("Scoped to real-time locomotion."),
        )
        .await
        .unwrap();
        assert_eq!(draft.status, "drafting");
        // Nothing is waiting on the user yet — a draft is private until filed.
        assert!(pending_draft(&db, "c1").await.is_none());

        for (name, detail) in [("Scope", "Narrow to one sub-topic."), ("Sources", "SIGGRAPH first.")] {
            put_draft_step(&db, &draft.id, step(name, detail), None).await.unwrap();
        }
        // A second call with header fields updates the open draft rather than
        // starting a rival one.
        let same = open_working_draft(&db, "c1", None, Some("Report v2"), None, None)
            .await
            .unwrap();
        assert_eq!(same.id, draft.id);
        assert_eq!(same.title, "Report v2");
        assert_eq!(same.goal.as_deref(), Some("A finished report"), "goal survives");

        // Rewriting step 1 keeps its identity, so live status can still find it.
        let before = get(&db, &draft.id).await.unwrap().parsed_steps();
        let after = put_draft_step(&db, &draft.id, step("Scope", "Narrow to procedural locomotion, because it has a clean historical arc."), Some(1))
            .await
            .unwrap();
        let after_steps = after.parsed_steps();
        assert_eq!(after_steps.len(), 2, "a replace does not append");
        assert_eq!(after_steps[0].id, before[0].id);
        assert!(after_steps[0].detail.as_deref().unwrap().contains("historical arc"));

        let filed = file_working_draft(&db, &draft.id).await.unwrap();
        assert_eq!(filed.status, "draft");
        assert_eq!(pending_draft(&db, "c1").await.map(|p| p.id), Some(filed.id));
        assert!(working_draft(&db, "c1", None).await.is_none());
    }

    /// A chat has at most one plan waiting on the user. A second draft filed
    /// while the first is unanswered supersedes it, or the approval card has to
    /// ask which plan it means.
    #[tokio::test]
    async fn filing_supersedes_the_draft_before_it() {
        let db = pool().await;
        let first = save_draft(&db, "c1", None, "First", None, None, &[step("a", "aa")])
            .await
            .unwrap();
        let second = save_draft(&db, "c1", None, "Second", None, None, &[step("b", "bb")])
            .await
            .unwrap();
        assert_eq!(get(&db, &first.id).await.unwrap().status, "superseded");
        assert_eq!(pending_draft(&db, "c1").await.map(|p| p.id), Some(second.id));
    }

    /// A running turn passes on the user's edit once: only an edit after the
    /// last look counts, and a plan the model updates itself is not an edit.
    #[tokio::test]
    async fn only_a_user_edit_after_the_last_look_counts() {
        let db = pool().await;
        assert!(!user_edited_since(&db, "c1", 0).await);
        crate::events::record(&db, "c1", None, None, "plan_update", "the model ticked a step", None).await;
        assert!(!user_edited_since(&db, "c1", 0).await);
        crate::events::record(&db, "c1", None, None, "plan_edit", "You added a step to the plan", None).await;
        assert!(user_edited_since(&db, "c1", 0).await);
        assert!(!user_edited_since(&db, "c1", now_ts() + 1).await);
    }

    /// A step skipped in a waiting plan is the user's version; one already
    /// started can't be skipped (BU 1, 2).
    #[tokio::test]
    async fn skipping_a_step_marks_the_plan_as_the_users() {
        let db = pool().await;
        let plan = save_draft(&db, "c1", None, "P", None, None, &[step("a", "aa"), step("b", "bb")])
            .await
            .unwrap();
        let id = plan.parsed_steps()[1].id.clone();
        let skipped = set_step_skipped(&db, &plan.id, &id, true).await.unwrap();
        assert_eq!(skipped.parsed_steps()[1].status, "skipped");
        assert!(skipped.edited_by_user);
        assert_eq!(set_step_skipped(&db, &plan.id, &id, false).await.unwrap().parsed_steps()[1].status, "pending");
        let mut steps = plan.parsed_steps();
        steps[0].status = "done".into();
        write_steps(&db, &plan.id, &steps).await.unwrap();
        let first = steps[0].id.clone();
        assert!(set_step_skipped(&db, &plan.id, &first, true).await.is_err());
        // Nor a step of a plan that is no longer live, nor of no plan at all.
        set_status(&db, &plan.id, "superseded").await.unwrap();
        assert!(set_step_skipped(&db, &plan.id, &id, true).await.is_err());
        assert!(matches!(set_step_skipped(&db, "nope", &id, true).await, Err(crate::error::AppError::NotFound(_))));
    }

    /// Discarding declines the waiting plan and leaves plan mode; there is no
    /// waiting plan after it, and a plan that is not waiting can't be discarded.
    #[tokio::test]
    async fn discarding_declines_the_plan_and_leaves_plan_mode() {
        let db = pool().await;
        set_plan_mode(&db, "c1", true).await.unwrap();
        let plan = save_draft(&db, "c1", None, "P", None, None, &[step("a", "aa")]).await.unwrap();
        assert_eq!(discard(&db, &plan.id).await.unwrap().status, "discarded");
        assert!(!in_plan_mode(&db, "c1").await);
        assert!(pending_draft(&db, "c1").await.is_none());
        assert!(discard(&db, &plan.id).await.is_err());
        // Nor can it then be turned down, which would put the chat back in plan mode.
        assert!(reject(&db, &plan.id).await.is_err());
        assert!(!in_plan_mode(&db, "c1").await);
        assert_eq!(get(&db, &plan.id).await.unwrap().status, "discarded");
    }

    /// A turn that ends with steps left pauses its plan (still the next turn's
    /// task list); one Stop ended stops it (off the list until Continue). A step
    /// left in progress goes back to pending; a plan with every step settled is done.
    #[tokio::test]
    async fn a_turn_that_ends_with_steps_left_pauses_or_stops_its_plan() {
        let db = pool().await;
        let plan = save_draft(&db, "c1", None, "P", None, None, &[step("a", "aa"), step("b", "bb")]).await.unwrap();
        approve(&db, &plan.id, None, false).await.unwrap();
        let mut steps = plan.parsed_steps();
        steps[0].status = "done".into();
        steps[1].status = "in_progress".into();
        write_steps(&db, &plan.id, &steps).await.unwrap();

        settle_after_turn(&db, "c1", false).await.unwrap();
        let paused = get(&db, &plan.id).await.unwrap();
        assert_eq!(paused.status, "paused");
        assert_eq!(paused.parsed_steps()[1].status, "pending");
        assert_eq!(active_plan(&db, "c1", None).await.unwrap().id, plan.id, "a reply carries on");
        settle_after_turn(&db, "c1", true).await.unwrap();
        assert_eq!(get(&db, &plan.id).await.unwrap().status, "paused", "a settled plan is left alone");

        assert_eq!(resume_plan(&db, &plan.id).await.unwrap().status, "executing");
        settle_after_turn(&db, "c1", true).await.unwrap();
        assert_eq!(get(&db, &plan.id).await.unwrap().status, "stopped");
        assert!(active_plan(&db, "c1", None).await.is_none(), "Stop keeps it off later turns");
        resume_latest_halted(&db, "c1", None).await.unwrap();
        assert_eq!(get(&db, &plan.id).await.unwrap().status, "executing");

        let mut steps = get(&db, &plan.id).await.unwrap().parsed_steps();
        steps[1].status = "skipped".into();
        write_steps(&db, &plan.id, &steps).await.unwrap();
        settle_after_turn(&db, "c1", false).await.unwrap();
        assert_eq!(get(&db, &plan.id).await.unwrap().status, "done");
        assert!(resume_plan(&db, &plan.id).await.is_err(), "nothing left to continue");
    }

    /// Killed mid-run: the next start pauses it. Approved and never run keeps its Start; a goal's chat is the goal's.
    #[tokio::test]
    async fn a_start_settles_only_the_plans_a_close_cut_off() {
        let db = pool().await;
        let mut ids = vec![];
        for chat in ["cut", "unstarted", "goals"] {
            sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES (?1, 't', 0, 0)").bind(chat).execute(&db).await.unwrap();
            let plan = save_draft(&db, chat, None, "P", None, None, &[step("a", "aa")]).await.unwrap();
            approve(&db, &plan.id, None, false).await.unwrap();
            if chat != "unstarted" {
                crate::events::record(&db, chat, Some(chat), None, "turn_start", "", None).await;
            }
            ids.push(plan.id);
        }
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, status, lead_chat_id, created_at, updated_at) VALUES ('g', 't', 'd', '', '', '', 'running', 'goals', 0, 0)").execute(&db).await.unwrap();
        settle_after_restart(&db).await.unwrap();
        let mut got = vec![];
        for id in ids {
            got.push(get(&db, &id).await.unwrap().status);
        }
        assert_eq!(got, ["paused", "approved", "approved"]);
    }

    /// After a crash only the plan the cut-off turn was working on goes on; after the user's own Stop, the stopped one too.
    #[tokio::test]
    async fn after_a_crash_only_the_plan_that_was_at_work_goes_on() {
        let db = pool().await;
        let turn = |id: &'static str| {
            let db = db.clone();
            async move {
                tokio::time::sleep(std::time::Duration::from_millis(3)).await;
                crate::events::record(&db, "c1", Some(id), None, "turn_start", "", None).await;
                let at = crate::commands::now_ts();
                tokio::time::sleep(std::time::Duration::from_millis(3)).await;
                at
            }
        };
        let plan = save_draft(&db, "c1", None, "P", None, None, &[step("a", "aa"), step("b", "bb")]).await.unwrap();
        let status = || async { get(&db, &plan.id).await.unwrap().status };
        approve(&db, &plan.id, None, false).await.unwrap();
        turn("t1").await;
        settle_after_turn(&db, "c1", true).await.unwrap();

        // Stopped on purpose, then another question, then a crash.
        let at = turn("t2").await;
        settle_after_restart(&db).await.unwrap();
        resume_latest_halted(&db, "c1", Some(at)).await.unwrap();
        assert_eq!(status().await, "stopped");
        // Continue on the run that was stopped.
        resume_latest_halted(&db, "c1", None).await.unwrap();
        assert_eq!(status().await, "executing");
        // That one crashes, and the one after it.
        for id in ["t3", "t4"] {
            let at = turn(id).await;
            settle_after_restart(&db).await.unwrap();
            assert_eq!(status().await, "paused");
            resume_latest_halted(&db, "c1", Some(at)).await.unwrap();
            assert_eq!(status().await, "executing", "{id}");
        }
        // Paused by a restart, then another question, then a crash: it was not that turn's.
        settle_after_restart(&db).await.unwrap();
        let at = turn("t5").await;
        settle_after_restart(&db).await.unwrap();
        resume_latest_halted(&db, "c1", Some(at)).await.unwrap();
        assert_eq!(status().await, "paused");
    }

    /// Stop-after-step is for a plan that is running: on a waiting one it would
    /// leave a flag that stops the run after its first step.
    #[tokio::test]
    async fn stop_after_step_only_asks_a_running_plan() {
        let db = pool().await;
        let plan = save_draft(&db, "c1", None, "P", None, None, &[step("a", "aa"), step("b", "bb")]).await.unwrap();
        assert!(request_stop(&db, &plan.id).await.is_err(), "a waiting plan has nothing to stop");
        assert!(!get(&db, &plan.id).await.unwrap().stop_requested);
        approve(&db, &plan.id, None, false).await.unwrap();
        request_stop(&db, &plan.id).await.unwrap();
        assert!(get(&db, &plan.id).await.unwrap().stop_requested);
    }

    /// Only the waiting plan can be turned down (twice is once); an approved
    /// one keeps its status. Steps change only on a live plan, never to none.
    #[tokio::test]
    async fn only_a_waiting_plan_is_turned_down_and_a_record_keeps_its_steps() {
        let db = pool().await;
        let plan = save_draft(&db, "c1", None, "P", None, None, &[step("a", "aa")]).await.unwrap();
        assert!(rewrite_steps(&db, &plan.id, &[]).await.is_err());
        rewrite_steps(&db, &plan.id, &[step("b", "bb")]).await.unwrap();
        assert_eq!(reject(&db, &plan.id).await.unwrap().status, "rejected");
        assert!(in_plan_mode(&db, "c1").await);
        assert_eq!(reject(&db, &plan.id).await.unwrap().status, "rejected");
        assert!(rewrite_steps(&db, &plan.id, &[step("c", "cc")]).await.is_err());
        assert_eq!(get(&db, &plan.id).await.unwrap().parsed_steps()[0].step, "b");

        let run = save_draft(&db, "c2", None, "Q", None, None, &[step("a", "aa")]).await.unwrap();
        approve(&db, &run.id, None, false).await.unwrap();
        assert!(reject(&db, &run.id).await.is_err());
        assert_eq!(get(&db, &run.id).await.unwrap().status, "approved");
        rewrite_steps(&db, &run.id, &[step("a", "aa"), step("more", "mm")]).await.unwrap();
    }

    /// The task list saves every step it shows; the run may have finished some since it was drawn.
    #[tokio::test]
    async fn a_step_added_while_the_plan_runs_does_not_undo_what_got_done() {
        let db = pool().await;
        let plan = save_draft(&db, "c1", None, "P", None, None, &[step("a", "aa"), step("b", "bb"), step("c", "cc")]).await.unwrap();
        let mut shown = approve(&db, &plan.id, None, false).await.unwrap().parsed_steps();
        let mut now = shown.clone();
        now[0].status = "done".into();
        now[0].note = Some("in lib.rs".into());
        now[1].status = "in_progress".into();
        write_steps(&db, &plan.id, &now).await.unwrap();
        shown[2].status = "skipped".into();
        shown.push(step("d", "dd"));
        rewrite_steps(&db, &plan.id, &shown).await.unwrap();
        let got = get(&db, &plan.id).await.unwrap().parsed_steps();
        assert_eq!(got.iter().map(|s| s.status.as_str()).collect::<Vec<_>>(), ["done", "in_progress", "skipped", "pending"]);
        assert_eq!(got[0].note.as_deref(), Some("in lib.rs"));
    }

    /// The record of an approval names the steps left out.
    #[tokio::test]
    async fn the_skipped_note_names_the_skipped_steps() {
        let db = pool().await;
        let plan = save_draft(&db, "c1", None, "P", None, None, &[step("a", "aa"), step("b", "bb"), step("c", "cc"), step("d", "dd")])
            .await
            .unwrap();
        assert_eq!(skipped_note(&plan), "");
        let ids: Vec<String> = plan.parsed_steps().iter().map(|s| s.id.clone()).collect();
        let one = set_step_skipped(&db, &plan.id, &ids[2], true).await.unwrap();
        assert_eq!(skipped_note(&one), "; step 3 skipped");
        set_step_skipped(&db, &plan.id, &ids[0], true).await.unwrap();
        let three = set_step_skipped(&db, &plan.id, &ids[3], true).await.unwrap();
        assert_eq!(skipped_note(&three), "; steps 1, 3 and 4 skipped");
    }

    /// Feedback on a plan with a skipped step tells the model it was skipped,
    /// so the revision does not bring it back.
    #[tokio::test]
    async fn feedback_on_a_plan_names_its_skipped_steps() {
        let db = pool().await;
        let plan = save_draft(&db, "c1", None, "P", None, None, &[step("a", "aa"), step("b", "bb")]).await.unwrap();
        let id = plan.parsed_steps()[1].id.clone();
        let note = plan_feedback_note(&set_step_skipped(&db, &plan.id, &id, true).await.unwrap());
        assert!(note.contains("2. b — bb [the user skipped this step"), "{note}");
        assert!(!note.contains("1. a — aa [the user skipped"), "{note}");
    }

    /// A plan with every step skipped can't be approved: nothing would run.
    #[tokio::test]
    async fn a_plan_with_every_step_skipped_is_not_approved() {
        let db = pool().await;
        let plan = save_draft(&db, "c1", None, "P", None, None, &[step("a", "aa")]).await.unwrap();
        let id = plan.parsed_steps()[0].id.clone();
        let all = set_step_skipped(&db, &plan.id, &id, true).await.unwrap();
        assert!(approve(&db, &plan.id, None, false).await.is_err());
        assert!(approve(&db, &plan.id, Some(&all.parsed_steps()), true).await.is_err());
        assert_eq!(get(&db, &plan.id).await.unwrap().status, "draft");
        set_step_skipped(&db, &plan.id, &id, false).await.unwrap();
        assert_eq!(approve(&db, &plan.id, None, false).await.unwrap().status, "approved");
    }

    /// Migration 079 deletes plans whose chat is gone, and only those, and can
    /// run again; the startup sweep then removes their documents, and only theirs.
    #[tokio::test]
    async fn orphaned_plans_and_their_documents_are_swept() {
        let db = pool().await;
        let kept = save_draft(&db, "c1", None, "Kept", None, None, &[step("a", "aa")]).await.unwrap();
        let orphan = save_draft(&db, "gone", None, "Orphan", None, None, &[step("b", "bb")]).await.unwrap();
        let root = std::env::temp_dir().join(format!("mz-orphan-docs-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        sqlx::query("UPDATE plans SET doc_path = ?1 WHERE id = ?2").bind(format!("/elsewhere/kept--{}.md", kept.id)).bind(&kept.id).execute(&db).await.unwrap();
        // The second: kept's document from before it was renamed.
        for name in [format!("kept--{}.md", kept.id), format!("before--{}.md", kept.id), format!("orphan--{}.md", orphan.id), "notes.md".into(), "x--y.txt".into()] {
            std::fs::write(root.join(name), "").unwrap();
        }
        for _ in 0..2 {
            sqlx::raw_sql(include_str!("../migrations/079_orphan_plans.sql")).execute(&db).await.unwrap();
        }
        assert!(matches!(get(&db, &orphan.id).await, Err(crate::error::AppError::NotFound(_))));
        assert_eq!(get(&db, &kept.id).await.unwrap().title, "Kept");
        assert_eq!(sweep_orphan_docs(&db, &root).await, 2);
        assert_eq!(sweep_orphan_docs(&db, &root).await, 0);
        let mut left: Vec<String> = std::fs::read_dir(&root).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into()).collect();
        left.sort();
        assert_eq!(left, vec![format!("kept--{}.md", kept.id), "notes.md".to_string(), "x--y.txt".to_string()]);
        std::fs::remove_dir_all(&root).ok();
    }

    /// Deleting a chat deletes its plans, and only its plans.
    #[tokio::test]
    async fn a_deleted_chats_plans_go_with_it() {
        let db = pool().await;
        save_draft(&db, "c1", None, "P", None, None, &[step("a", "aa")]).await.unwrap();
        let other = save_draft(&db, "c2", None, "Q", None, None, &[step("b", "bb")]).await.unwrap();
        delete_for_chat(&db, "c1").await;
        assert!(pending_draft(&db, "c1").await.is_none());
        assert_eq!(get(&db, &other.id).await.unwrap().status, "draft");
    }

    /// Approving writes back what the *user* agreed to and leaves plan mode.
    #[tokio::test]
    async fn approval_binds_the_edited_steps() {
        let db = pool().await;
        set_plan_mode(&db, "c1", true).await.unwrap();
        let plan = save_draft(&db, "c1", None, "P", None, None, &[step("a", "aa"), step("b", "bb")])
            .await
            .unwrap();

        let mine = vec![step("b first now", "the user reordered and rewrote this")];
        let approved = approve(&db, &plan.id, Some(&mine), true).await.unwrap();
        assert_eq!(approved.status, "approved");
        assert!(approved.edited_by_user);
        assert_eq!(approved.parsed_steps().len(), 1);
        assert_eq!(approved.parsed_steps()[0].step, "b first now");
        assert!(!in_plan_mode(&db, "c1").await, "approving leaves plan mode");
        assert!(chat_has_plans(&db, "c1").await);
    }

    /// An edit being saved is finished first, so it cannot land on the approved steps afterwards.
    #[tokio::test]
    async fn approving_waits_for_an_edit_being_saved() {
        let db = pool().await;
        let plan = save_draft(&db, "c1", None, "Port it", None, None, &[step("a", "aa")]).await.unwrap();
        let saving = STEPS.lock().await;
        let wait = std::time::Duration::from_millis(100);
        assert!(tokio::time::timeout(wait, approve(&db, &plan.id, None, false)).await.is_err());
        assert_eq!(get(&db, &plan.id).await.unwrap().status, "draft");
        drop(saving);
        assert_eq!(approve(&db, &plan.id, None, false).await.unwrap().status, "approved");
    }

    /// Stop lands while the run's last report waits its turn: the plan stays stopped.
    #[tokio::test]
    async fn a_late_report_does_not_set_a_stopped_plan_running() {
        let db = pool().await;
        let plan = save_draft(&db, "c1", None, "Port it", None, None, &[step("a", "aa"), step("b", "bb")]).await.unwrap();
        approve(&db, &plan.id, None, false).await.unwrap();
        let args = serde_json::json!({ "steps": [{ "step": "aa", "status": "done" }, { "step": "bb", "status": "in_progress" }] });
        let stopping = STEPS.lock().await;
        let stop = async {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            set_status(&db, &plan.id, "stopped").await.unwrap();
            drop(stopping);
        };
        let (said, ()) = tokio::join!(crate::tools::plan::run(&args, &db, "c1", None), stop);
        assert!(said.unwrap().contains("stopped"));
        assert_eq!(get(&db, &plan.id).await.unwrap().status, "stopped");
    }

    /// Stopping or finishing a newer plan does not bring an older, paused one back as the task list of every later turn (T313).
    #[tokio::test]
    async fn an_older_paused_plan_does_not_come_back_after_a_newer_one() {
        let db = pool().await;
        let old = save_draft(&db, "c1", None, "Old", None, None, &[step("a", "aa")]).await.unwrap();
        set_status(&db, &old.id, "paused").await.unwrap();
        assert_eq!(active_plan(&db, "c1", None).await.unwrap().id, old.id);
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        let new = save_draft(&db, "c1", None, "New", None, None, &[step("b", "bb")]).await.unwrap();
        for status in ["stopped", "done"] {
            set_status(&db, &new.id, status).await.unwrap();
            assert!(active_plan(&db, "c1", None).await.is_none(), "{status}");
        }
        set_status(&db, &old.id, "executing").await.unwrap();
        assert_eq!(active_plan(&db, "c1", None).await.unwrap().id, old.id, "Continue still picks it up");
    }

    /// Only the waiting draft can be approved: a replaced plan stays replaced,
    /// and approving twice changes nothing.
    #[tokio::test]
    async fn only_the_waiting_draft_can_be_approved() {
        let db = pool().await;
        let old = save_draft(&db, "c1", None, "Old", None, None, &[step("a", "aa")]).await.unwrap();
        let new = save_draft(&db, "c1", None, "New", None, None, &[step("b", "bb")]).await.unwrap();
        assert!(approve(&db, &old.id, None, false).await.is_err(), "a superseded plan is refused");
        assert_eq!(get(&db, &old.id).await.unwrap().status, "superseded");
        let first = approve(&db, &new.id, None, false).await.unwrap();
        let again = approve(&db, &new.id, Some(&[step("x", "xx")]), true).await.unwrap();
        assert_eq!(again.approved_at, first.approved_at, "a second approval is a no-op");
        assert_eq!(again.parsed_steps()[0].step, "b");
    }

    /// `read_plan` is only worth offering to a chat that has planned; the gate
    /// is asserted from the empty side, which is every other chat in the app.
    #[tokio::test]
    async fn a_chat_that_never_planned_has_no_plans() {
        let db = pool().await;
        assert!(!chat_has_plans(&db, "c1").await);
        assert!(working_draft(&db, "c1", None).await.is_none());
        assert!(active_plan(&db, "c1", None).await.is_none());
    }

    /// A paused or stopped plan is edited from the same list as a running one.
    #[tokio::test]
    async fn an_old_list_saved_on_a_paused_plan_keeps_what_got_done() {
        for stopped in [false, true] {
            let db = pool().await;
            let plan = save_draft(&db, "c1", None, "P", None, None, &[step("a", "aa"), step("b", "bb")]).await.unwrap();
            let mut shown = approve(&db, &plan.id, None, false).await.unwrap().parsed_steps();
            let mut now = shown.clone();
            now[0].status = "done".into();
            write_steps(&db, &plan.id, &now).await.unwrap();
            settle_after_turn(&db, "c1", stopped).await.unwrap();
            shown[1].step = "b, reworded".into();
            rewrite_steps(&db, &plan.id, &shown).await.unwrap();
            let got = get(&db, &plan.id).await.unwrap().parsed_steps();
            assert_eq!((got[0].status.as_str(), got[1].step.as_str()), ("done", "b, reworded"));
        }
    }

    /// "Stop after this step" is about the turn it was asked of: one that ended first does not stop the next.
    #[tokio::test]
    async fn a_stop_nobody_got_to_does_not_stop_the_next_turn() {
        let db = pool().await;
        let plan = save_draft(&db, "c1", None, "P", None, None, &[step("a", "aa")]).await.unwrap();
        approve(&db, &plan.id, None, false).await.unwrap();
        request_stop(&db, &plan.id).await.unwrap();
        settle_after_turn(&db, "c1", false).await.unwrap();
        let ended = get(&db, &plan.id).await.unwrap();
        assert_eq!(ended.status, "stopped", "it did stop, as asked");
        assert!(!ended.stop_requested, "Continue would stop after one step");
    }

    /// A renamed plan has one document, under its new name.
    #[tokio::test]
    async fn a_renamed_plan_leaves_no_document_under_its_old_name() {
        set_docs_root(std::env::temp_dir().join(format!("mz-plan-docs-{}", std::process::id())));
        let root = docs_root().unwrap();
        let db = pool().await;
        let draft = open_working_draft(&db, "c1", None, Some("Old name"), None, None).await.unwrap();
        let docs = || std::fs::read_dir(root).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(&draft.id)).collect::<Vec<_>>();
        put_draft_step(&db, &draft.id, step("a", "aa"), None).await.unwrap();
        assert_eq!(docs(), [format!("old-name--{}.md", draft.id)]);
        open_working_draft(&db, "c1", None, Some("New name"), None, None).await.unwrap();
        put_draft_step(&db, &draft.id, step("b", "bb"), None).await.unwrap();
        assert_eq!(docs(), [format!("new-name--{}.md", draft.id)]);
        delete_for_chat(&db, "c1").await;
        assert!(docs().is_empty());
    }

    /// The document is what "Full detail" and the model read back: the user's edits are in it at once.
    #[tokio::test]
    async fn an_edit_or_a_skip_reaches_the_plans_document() {
        set_docs_root(std::env::temp_dir().join(format!("mz-plan-docs-{}", std::process::id())));
        let db = pool().await;
        let plan = save_draft(&db, "c1", None, "P", None, None, &[step("a", "aa"), step("b", "bb")]).await.unwrap();
        let doc = || std::fs::read_to_string(plan.doc_path.as_deref().unwrap()).unwrap();
        let mut steps = plan.parsed_steps();
        steps[0].step = "reworded".into();
        rewrite_steps(&db, &plan.id, &steps).await.unwrap();
        assert!(doc().contains("### 1. reworded"), "{}", doc());
        set_step_skipped(&db, &plan.id, &steps[1].id, true).await.unwrap();
        assert!(doc().contains("status: skipped"), "{}", doc());
        delete_for_chat(&db, "c1").await;
    }

    /// Saving no steps is refused while a plan waits; approving it with none emptied it just the same.
    #[tokio::test]
    async fn a_plan_is_not_approved_with_no_steps() {
        let db = pool().await;
        let plan = save_draft(&db, "c1", None, "P", None, None, &[step("a", "aa")]).await.unwrap();
        assert!(approve(&db, &plan.id, Some(&[]), true).await.is_err());
        let kept = get(&db, &plan.id).await.unwrap();
        assert_eq!((kept.status.as_str(), kept.parsed_steps().len()), ("draft", 1));
    }

    /// A reply that says to skip never runs just the steps it names, and one it can't read is feedback.
    #[test]
    fn a_reply_that_skips_never_runs_the_opposite() {
        let run = |t: &str| steps_from_reply(t, 4).map(|r| r.0);
        assert_eq!(run("skip only step 3"), Some(vec![0, 1, 3]));
        assert_eq!(run("skip just the first two"), Some(vec![2, 3]));
        assert_eq!(run("skip the rest, only do step 1"), Some(vec![0]));
        for unclear in ["skip everything except step 2", "skip all but step 2", "just skip to step 3", "just skip for now step 3", "only steps 3 to 1"] {
            assert_eq!(run(unclear), None, "{unclear}");
        }
        // Read on every message sent: a huge range was written out in full first.
        let begun = std::time::Instant::now();
        assert_eq!(run("only steps 1 to 400000000"), None);
        assert!(begun.elapsed() < std::time::Duration::from_millis(200), "{:?}", begun.elapsed());
    }
}
