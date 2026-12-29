use crate::commands::{message_time, new_id, now_ts};
use crate::db::models::{Chat, Message, Provider, Zone};
use sqlx::SqlitePool;
use crate::error::{AppError, AppResult};
use crate::llm::client::LlmClient;
use crate::llm::streaming::{consume_stream, or_stopped, StreamEvent};
use crate::llm::types::{
    ChatMessage, ChatRequest, ContentPart, ImageUrl, MessageContent, Tool, ToolCall,
};
use crate::state::AppState;
use crate::llm::continuity::{self, Stall};
use crate::llm::thinking::strip_thinking_blocks;
use crate::tools::{self, ThemePalette, ToolContext, ToolId};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};
use tokio::sync::{mpsc, oneshot, RwLock};

mod ahead;
mod hold;
pub(crate) mod context;
pub mod partial;
pub mod resume;
pub use context::*;

/// The user's own `maxToolSteps`, clamped, or `None` when they never set one.
async fn configured_tool_steps(db: &SqlitePool) -> Option<usize> {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .flatten();
    raw.and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("maxToolSteps").and_then(|n| n.as_u64()))
        .map(|n| continuity::clamp_steps(n as usize))
}

/// Per-turn tool-step budget, from the user's `maxToolSteps` setting. Falls back
/// to the default when unset, and is clamped to the supported range either way.
async fn max_tool_steps(db: &SqlitePool) -> usize {
    configured_tool_steps(db).await.unwrap_or(continuity::DEFAULT_MAX_STEPS)
}

/// Whether a project's own `AGENTS.md` / `CLAUDE.md` is read into the system
/// prompt (0.14.5). On unless the user says otherwise: a file written to tell
/// an agent how to work in this repository is the cheapest context there is,
/// and an install that has never opened the setting should get it.
async fn project_instructions_enabled(db: &SqlitePool) -> bool {
    let raw: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
            .fetch_optional(db)
            .await
            .ok()
            .flatten()
            .flatten();
    raw.and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("projectInstructions").and_then(Value::as_bool))
        .unwrap_or(true)
}

/// A field of `app_settings` as stored; null when unset.
pub(crate) async fn app_settings_value(db: &SqlitePool, key: &str) -> Value {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .flatten();
    raw.and_then(|s| serde_json::from_str::<Value>(&s).ok()).and_then(|v| v.get(key).cloned()).unwrap_or(Value::Null)
}

/// A whole number from `app_settings`, if set.
async fn app_settings_u64(db: &SqlitePool, key: &str) -> Option<u64> {
    app_settings_value(db, key).await.as_u64()
}

/// A string from `app_settings`, if set.
pub(crate) async fn app_settings_str(db: &SqlitePool, key: &str) -> Option<String> {
    app_settings_value(db, key).await.as_str().map(String::from)
}

/// A boolean from `app_settings`, `default` when unset — the agent loop's
/// switches (0.22.0: `repairToolCalls`, `correctiveNudge`).
async fn app_flag(db: &SqlitePool, key: &str, default: bool) -> bool {
    let raw: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
            .fetch_optional(db)
            .await
            .ok()
            .flatten()
            .flatten();
    raw.and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get(key).and_then(Value::as_bool))
        .unwrap_or(default)
}

/// Whether the planning offer is the full block or one line (0.18.1). See
/// `plans::plan_offer_line` for why both exist.
async fn plan_offer_full(db: &SqlitePool) -> bool {
    let raw: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
            .fetch_optional(db)
            .await
            .ok()
            .flatten()
            .flatten();
    raw.and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("planOfferFull").and_then(Value::as_bool))
        .unwrap_or(true)
}

/// Tokens of repository map injected at session start (0.14.5). `0` is off.
async fn repo_map_tokens(db: &SqlitePool) -> usize {
    let raw: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
            .fetch_optional(db)
            .await
            .ok()
            .flatten()
            .flatten();
    raw.and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("repoMapTokens").and_then(Value::as_u64))
        .map(|n| n as usize)
        .unwrap_or(crate::repomap::DEFAULT_TOKEN_BUDGET)
        // A map is a map. Past a few thousand tokens it stops being one and
        // becomes an inventory competing with the conversation for room.
        .min(8_000)
}

/// The spend ceiling for this chat's session, in billed tokens. `0` means none.
///
/// **This session's own limit first, the global setting as the default**
/// (0.14.4). Raising the ceiling from the card in one chat used to raise it
/// everywhere, which is the opposite of what lifting a limit to let *this*
/// piece of work finish is supposed to mean.
///
/// Resolved against the session root, since spend is counted across a chat and
/// every sub-agent under it — a sub-agent with a ceiling of its own would be a
/// limit inside a limit, and whichever was smaller would silently win.
///
/// Off by default, deliberately. This is a local-first app where the usual case
/// is a model on the same machine, where a long session costs nothing but time;
/// a cap that stops legitimate work by default would be the wrong trade for the
/// people running Ollama. It exists for the case where tokens are money and a
/// seven-member panel is spending it unattended, and the number belongs to
/// whoever is paying. Loop detection, which is on for everyone, is what catches
/// the runaway *shape*.
pub(crate) async fn max_session_tokens(db: &SqlitePool, chat_id: &str) -> i64 {
    let (own, project) = limit_from(db, chat_id).await;
    limit_in(db, own, project.as_deref()).await
}

/// What decides a chat's limit: its session root's own one, and the project that chat is in.
pub(crate) async fn limit_from(db: &SqlitePool, chat_id: &str) -> (Option<i64>, Option<String>) {
    let Ok(root) = crate::tools::teamwork::session_root(db, chat_id).await else { return (None, None) };
    sqlx::query_as("SELECT spend_limit, project_id FROM chats WHERE id = ?1").bind(&root).fetch_optional(db).await.ok().flatten().unwrap_or_default()
}

/// The limit a chat runs under: its own, else its project's (0.20.0), else the app's. 0 is no limit, and a real
/// answer: a chat or project set to it runs unmetered whatever the app says.
pub(crate) async fn limit_in(db: &SqlitePool, own: Option<i64>, project: Option<&str>) -> i64 {
    let of_project = match (own, project) {
        (None, Some(p)) => sqlx::query_scalar::<_, Option<i64>>("SELECT spend_limit FROM projects WHERE id = ?1").bind(p).fetch_optional(db).await.ok().flatten().flatten(),
        _ => None,
    };
    match own.or(of_project) {
        Some(limit) => limit.max(0),
        None => app_limit(&app_settings_value(db, "maxSessionTokens").await),
    }
}

/// `maxSessionTokens` as it is stored, 0 for none.
pub(crate) fn app_limit(stored: &Value) -> i64 {
    stored.as_i64().unwrap_or(0).max(0)
}

/// Set (or clear, with `None`) a session's own spend limit (0.14.4).
///
/// Always written to the session root: raising the limit from inside a
/// sub-agent's chat is still a statement about the whole session, which is the
/// thing being measured.
#[tauri::command(root = "crate")]
pub async fn set_chat_spend_limit(
    state: State<'_, AppState>,
    chat_id: String,
    limit: Option<i64>,
) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let root = crate::tools::teamwork::session_root(&state.db, &chat_id).await?;
    sqlx::query("UPDATE chats SET spend_limit = ?1, edited_at = ?2 WHERE id = ?3")
        .bind(limit.map(|n| n.max(0)))
        .bind(now_ts())
        .bind(&root)
        .execute(&state.db)
        .await?;
    Ok(())
}

/// One-shot overrides for a single send, chosen from the input bar's advanced
/// menu. They affect only the turn they're passed to — the chat's stored zone
/// is never modified.
#[derive(Clone, Default)]
pub struct TurnOverride {
    /// Zone to answer as for this turn. `Some(SIMPLE_ZONE_ID)` forces a Quick
    /// (no-zone) turn even when the chat has a zone bound. `None` = use the
    /// chat's own zone.
    pub zone_id: Option<String>,
    /// Model to use for this turn, overriding the resolved zone's model.
    pub model: Option<String>,
    /// True when another *agent* drove this turn rather than a person — a leader
    /// spawning or messaging a sub-agent.
    ///
    /// It decides whether `ask_user` survives in a subchat. A sub-agent a leader
    /// is driving has nobody to ask: its question would render in a chat nobody
    /// is looking at and the turn would wait forever, which is why the tool is
    /// stripped. When the *user* sends into that same subchat directly (0.9.11),
    /// they are by definition right there, and taking the question away just
    /// makes the sub-agent guess at something it could have asked.
    ///
    /// Defaults to false, so the seam is opt-in: the subchat tools set it, and
    /// every user-facing path gets the honest answer by doing nothing.
    pub agent_driven: bool,
    /// Nobody is at the window for this turn: a scheduled run, or an API caller
    /// waiting on the reply. Approvals keep their time limit (`approval_timeout`).
    pub unattended: bool,
    /// A note appended to this turn's request and never stored — what a
    /// resumed run is told about the interruption (0.22.0).
    pub note: Option<String>,
    /// Which continue message after a usage limit this turn is (0.23.0), 0
    /// for any other turn: a refused continue counts towards the cap.
    pub limit_attempt: i64,
    /// A continue of a turn an agent asked for: refused again, its wait is still the lead's to stop.
    pub for_lead: bool,
    /// The sender's own id for this message (`clientId`), kept with it so that one sent again is known (`sent_before`).
    pub client_id: Option<String>,
    /// This turn's message carries on the last one (a usage-limit continue),
    /// so it keeps that message's ask for agents.
    pub continues: bool,
    /// The run's own shell sandbox switch (`sandbox` on an API send), which
    /// beats the zone's and the app's settings.
    pub sandbox: Option<bool>,
    /// A scheduled run (later goals and triggers): the sandbox's default counts
    /// it as unattended. Not `unattended`, which an API caller waiting on the
    /// reply also sets.
    pub autonomous: bool,
    /// A guest in a shared chat sent this message (docs/LIVE_SHARING.md): it is
    /// saved under their name and the turn's cost counts against their cap.
    pub guest: Option<crate::remote::share::GuestRef>,
    /// The automation run this turn is a step of, when it carries on after a close: each call with an
    /// effect is noted on the run before it begins (`triggers::restart`).
    pub journal: Option<String>,
    /// Begin with the calls the last turn left unanswered, exactly as they were, instead of a new request.
    pub replay: bool,
    /// An automation handed its answer to this chat: the turn stops between steps at the automation's daily limit
    /// (`triggers::step_over_cap`), said as a notice and not on the guest stream: the chat is the user's.
    pub handed: bool,
    /// A Run once hands its answer to this chat: the turn asks before what has an effect (`triggers::restart::begin_turn`).
    pub asks_first: bool,
    /// Edit & resend: this message and all after it go in the same step that saves the new one, so a send that is refused
    /// leaves them as they were.
    pub replaces: Option<String>,
    /// Not the user's own message, though nothing else here says so: an agent sent it through the app's API. It leaves a
    /// chat that asks first as it is.
    pub not_yours: bool,
    /// The queued messages this turn sends: held again if it fails before they are in the chat.
    pub from_queue: Vec<crate::commands::pending::Pending>,
    /// For a turn asked for on a task of its own: [`stops_so_far`] at that moment. A Stop of its chat since then is for it.
    pub stops_before: Option<u64>,
}

impl TurnOverride {
    /// Marked when an agent's own call to the app sends it.
    pub(crate) fn from_caller(mut self) -> Self {
        self.not_yours |= crate::chat_lock::by_agent();
        self
    }

    fn is_active(&self) -> bool {
        self.zone_id.is_some() || self.model.is_some()
    }
}

use crate::db::models::ZONE_COLS;
// One list, shared with `commands::chats`. It used to be duplicated here, and a
// column added to `Chat` was only added to the other copy — every `send_message`
// then failed to decode a Chat row and the send silently did nothing.
use crate::commands::chats::CHAT_COLS;
const MSG_COLS: &str =
    "id, chat_id, role, content, tool_calls, tool_call_id, reasoning, zone_id, active_zone_id, edited, created_at, consult_id, agents_asked, author, author_id, author_icon, recalled_memories";

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InputPart {
    Text { text: String },
    Image { data_url: String },
    /// Text sent to the model but hidden from the chat UI.
    HiddenText { text: String },
    /// Image sent to the model but hidden from the chat UI.
    HiddenImage { data_url: String },
    /// A recording for a model that hears (0.18.1).
    Audio { data: String, format: String },
    /// A video for a model that watches (0.18.1).
    Video { data_url: String },
}

/// One event of a streamed turn, as the frontend receives it.
///
/// `rename_all_fields` was missing until 0.14.3, and the container-level
/// `rename_all` only renames *variants* — so `message_id` and `zone_id` went
/// out as snake_case while [types.ts](../../../src/lib/types.ts) declared, and
/// every reader used, `messageId` and `zoneName`. Those reads were quietly
/// `undefined`: the routing chip named no zone, and the streaming state carried
/// no message id. Nothing threw, which is why it survived — a wrong field name
/// across this boundary is not a type error on either side of it.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum StreamPayload<'a> {
    UserMessageSaved { message: &'a Message },
    /// `draft`: a research run would send an answer from this step back, so the
    /// window streams its text as a draft step, not as the answer.
    AssistantStart { message_id: String, draft: bool },
    /// `at`: how much of the answer came before it, so a page that missed some can tell.
    Token { delta: String, at: usize },
    ThinkingToken { delta: String, at: usize },
    ToolCallStart { index: usize, id: String, name: String },
    ToolCallArgsDelta { index: usize, delta: String },
    /// Emitted at the start of a Smart-chat routing call (before the LLM picks a zone).
    RoutingStarted,
    /// Emitted once the router has resolved a zone for this turn.
    RoutingDone { zone_id: String, zone_name: String },
    /// Emitted when a tool requires user approval before it can run.
    ///
    /// `diff` carries the change a file-writing tool proposes (0.10.2), so the
    /// prompt can show a reviewable diff instead of a wall of proposed content.
    /// `None` for every other tool, and for a proposal with nothing to show.
    ToolApprovalRequired {
        index: usize,
        name: String,
        arguments: String,
        diff: Option<crate::diffs::FileDiff>,
        requested_at: i64,
    },
    /// `ask_user` is waiting for the user's answer (0.24): the turn is paused inside the call.
    /// Answered over `POST /api/questions/:id/answer`; the call's result then arrives as usual.
    QuestionAsked { id: String, questions: serde_json::Value },
    ToolCallExecuting { index: usize, name: String },
    ToolCallResult { index: usize, name: String, result: String },
    /// This call is done, while one before it still runs (`ahead`): its result follows in its turn.
    ToolCallReady { id: String },
    ToolMessageSaved { message: &'a Message },
    AssistantSaved { message: &'a Message },
    /// These messages are gone: the answer is made again, and its turn has begun.
    AnswerRemoved { ids: Vec<String> },
    /// A message the user queued mid-turn reached the model at a step boundary
    /// (see `commands::pending`). Distinct from `UserMessageSaved` because this
    /// one lands *inside* a turn: it appends to the thread without resetting the
    /// turn's live token/timing counters, which belong to the turn already
    /// running.
    SteerDelivered { id: String, message: &'a Message },
    /// Queued messages that are no longer pending — consumed into the follow-up
    /// turn, or dropped because the turn was cancelled.
    PendingCleared { ids: Vec<String> },
    /// Queued messages a stopped or failed turn left behind: kept as chips with Send now / Discard.
    PendingHeld { items: Vec<PendingHeldItem> },
    /// A send that arrived while this chat's turn was still running was held
    /// back as a queued follow-up instead (see [`run_send_entry`]). The chip
    /// the composer shows for it comes from this event, since the composer
    /// thought it was sending, not queueing.
    PendingQueued { id: String, text: String, mode: crate::commands::pending::Mode, #[serde(flatten)] pick: crate::commands::pending::Pick },
    Cancelled,
    /// The provider was busy (429 / 5xx / dead socket) and the request is being
    /// retried after a wait. Emitted once a second while that wait runs, so the
    /// UI can show a live countdown instead of the app silently stalling — or,
    /// as it used to, refusing to send at all for thirty seconds. The turn's
    /// existing stop button ends it; see `llm::client::RetryHook`.
    /// `attempt` 0 is a server still loading the model.
    Retrying { attempt: u32, max: u32, seconds_left: u64 },
    /// An unattended run is waiting for its provider's free slot (`provider_queue`): the provider's
    /// name, or `None` once it has one. Chat-level, like `Retrying`.
    Queued { provider: Option<String> },
    /// Loop detection stopped the turn (0.14.1). The turn does not end here —
    /// one tool-free step follows so the model can report — but the reason is
    /// surfaced now, while the repeated calls are still on screen.
    Runaway { kind: &'static str, label: String },
    /// The session spend limit stopped the run (0.14.3). Unlike every other
    /// ending this one is a *decision waiting on the user*: nothing more will
    /// run, in this chat or any other in the session, until the limit is raised
    /// or turned off. The numbers travel with it so the prompt can offer a
    /// specific new limit rather than a text box.
    SpendLimit { spent: i64, cap: i64, mid_turn: bool },
    Done,
    /// A one-line aside about this turn (0.23.8): the working folder couldn't be
    /// read in time, so it went without the project's instructions, skills or map.
    Notice { text: String },
    /// The finished turn's changed files were recorded (0.22.1) — sent after
    /// `Done`, so the window re-reads them rather than racing the diff.
    FilesChanged { count: usize },
    /// A research run moved (0.22.x): taken by the turn, charged, noted,
    /// answered or stopped. The whole run travels, so the strip needs no fetch.
    Research { run: &'a crate::research::ResearchRun },
    Error { message: String },
}

/// Lightweight, cloneable bundle of everything the message engine needs from
/// the app state. Both the Tauri `State<AppState>` path and the HTTP API build
/// one of these so the same core loop drives the GUI and the API.
#[derive(Clone)]
pub struct EngineCtx {
    pub db: SqlitePool,
    pub http: reqwest::Client,
    pub active_streams: Arc<RwLock<HashMap<String, Arc<AtomicBool>>>>,
    pub tool_approvals: ApprovalGate,
}

/// How long a tool call waits for an answer before denying itself.
///
/// Named rather than inlined because the pending queue reports a countdown
/// against it: a client showing "expires in 40s" and an engine giving up at
/// some other number would be worse than showing nothing.
pub const APPROVAL_TIMEOUT_SECS: u64 = 300;

/// How long this call's approval waits, or `None` to wait like any question.
/// Asking to plan first is the turn waiting for the user's next input, so it
/// does not expire (30 Nov review, BD 1); Stop still ends it. A turn nobody
/// is at the window for (a scheduled run, a sub-agent, an API caller waiting
/// on the reply) keeps the limit, or it would hold its run, its schedule or
/// its leader forever.
pub fn approval_timeout(tool: &str, unattended: bool) -> Option<u64> {
    // A draft or comment an automation proposed waits for the user however long they are away.
    if crate::tools::always_asks(tool) {
        return None;
    }
    (unattended || tool != "enter_plan_mode").then_some(APPROVAL_TIMEOUT_SECS)
}

/// The pending-approval map: approval key → the call waiting on an answer.
///
/// Named, because it is threaded through `AppState`, `EngineCtx` and the API's
/// own state, and spelling the type out in three places is how the three drift.
pub type ApprovalGate = Arc<tokio::sync::Mutex<HashMap<String, PendingApproval>>>;

/// A tool call blocked on the user, and enough about it to describe it to
/// somebody who is not standing in front of the desktop (0.17.0).
///
/// This used to be a bare `oneshot::Sender` — which is all the *desktop* needs,
/// because the dialog asking the question is the same window that will answer
/// it. From a phone the question and the answer are in different places, and a
/// run that reaches an approval with nobody at the machine simply stalls for
/// five minutes and then denies. The metadata is what makes the queue readable
/// over the API, and therefore what makes leaving a run unattended a decision
/// rather than a gamble.
pub struct PendingApproval {
    pub chat_id: String,
    /// The perspective zone this participant is, or `None` for the primary.
    pub zone_id: Option<String>,
    pub tool: String,
    /// The call's arguments as the model wrote them, JSON.
    pub arguments: String,
    /// What the call would do to a file, when that is a thing it does.
    pub diff: Option<crate::diffs::FileDiff>,
    pub requested_at: i64,
    /// When it stops waiting (`approval_timeout`), by [`crate::util::clock::awake`], so the queue's countdown is the turn's.
    pub ends: Option<std::time::Duration>,
    /// Where the answer goes. Consumed by whoever answers first.
    pub responder: oneshot::Sender<ApprovalAnswer>,
}

/// One pending approval as the API and the GUI see it — the same thing without
/// the channel, which does not serialise and would not mean anything remotely.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingApprovalView {
    /// The map key: the chat id, or `chatId::zoneId` for a perspective zone.
    /// Handed back so a client can answer without reconstructing the rule.
    pub key: String,
    pub chat_id: String,
    pub zone_id: Option<String>,
    pub tool: String,
    pub arguments: String,
    pub diff: Option<crate::diffs::FileDiff>,
    pub requested_at: i64,
    /// Seconds until the five-minute wait gives up and denies this call. A
    /// phone showing a queue needs to say which of these is about to expire —
    /// "denied because nobody answered" is a real outcome and reads like a bug
    /// unless the countdown was visible. `None` for a call that waits until
    /// answered (`approval_timeout`).
    pub expires_in_secs: Option<i64>,
}

/// What the user said when asked to approve a tool call.
///
/// `hunks` is the 0.10.2 addition: a subset of the previewed diff's hunks the
/// user is willing to take. `None` means the call runs as the model wrote it —
/// the answer every non-file tool gives, and the one "Approve" gives when the
/// user didn't narrow anything.
#[derive(Debug, Clone, Default)]
pub struct ApprovalAnswer {
    pub approved: bool,
    pub hunks: Option<Vec<usize>>,
    /// Nobody answered within APPROVAL_TIMEOUT_SECS: not run, and not the
    /// user's "no" either, so the chat and the model are told which.
    pub unanswered: bool,
}

impl ApprovalAnswer {
    fn denied() -> Self {
        Self { approved: false, hunks: None, unanswered: false }
    }
}

impl EngineCtx {
    pub fn from_state(state: &AppState) -> Self {
        Self {
            db: state.db.clone(),
            http: state.http.clone(),
            active_streams: state.active_streams.clone(),
            tool_approvals: state.tool_approvals.clone(),
        }
    }
}

/// Where streamed events go. Always mirrors to the Tauri app (so a chat open in
/// the GUI updates live), and optionally fans the same JSON envelopes out to an
/// SSE channel for an HTTP API caller.
#[derive(Clone)]
pub struct StreamSink {
    app: AppHandle,
    tx: Option<mpsc::UnboundedSender<String>>,
}

impl StreamSink {
    pub fn tauri(app: AppHandle) -> Self {
        Self { app, tx: None }
    }

    pub fn api(app: AppHandle, tx: mpsc::UnboundedSender<String>) -> Self {
        Self { app, tx: Some(tx) }
    }

    fn dispatch(&self, env: Value) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(env.to_string());
        }
        static HOLD: std::sync::LazyLock<hold::Hold> = std::sync::LazyLock::new(Default::default);
        let send = |env: Value| drop(self.app.emit("stream", env));
        if let Some(key) = HOLD.send(env, send) {
            let app = self.app.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(hold::EVERY).await;
                HOLD.flush(&key, |env| drop(app.emit("stream", env)));
            });
        }
    }

    pub(crate) fn emit(&self, chat_id: &str, mut payload: StreamPayload) {
        // A provider's error may quote the key a guest's turn sent (live sharing phase 3).
        if let StreamPayload::Error { message } = &mut payload {
            crate::remote::share::scrub_key(chat_id, message);
        }
        self.dispatch(serde_json::json!({ "chatId": chat_id, "event": payload }));
    }

    fn emit_persp(&self, chat_id: &str, zone_id: &str, payload: StreamPayload) {
        self.dispatch(serde_json::json!({
            "chatId": chat_id,
            "perspectiveZoneId": zone_id,
            "event": payload,
        }));
    }

    /// Emit on the primary channel when `persp` is `None`, or on a perspective
    /// zone's channel when `Some`. Lets one code path drive both kinds of turn.
    fn emit_for(&self, chat_id: &str, persp: Option<&str>, payload: StreamPayload) {
        // A finished turn on a phone on its own is sent to its computer, however it was started.
        if matches!(payload, StreamPayload::Done) {
            crate::sync::kick(&self.app);
        }
        match persp {
            Some(z) => self.emit_persp(chat_id, z, payload),
            None => self.emit(chat_id, payload),
        }
    }

    /// The window handle behind this sink. Tools that need the frontend to do
    /// something the backend can't (rasterizing a PDF page — see `pdf_bridge`)
    /// emit their own request/response events on it.
    pub fn app(&self) -> &AppHandle {
        &self.app
    }

    /// Side-channel app events (tag/title/zone refreshes). GUI-only; no SSE.
    fn emit_event(&self, event: &str, payload: Value) {
        let _ = self.app.emit(event, payload);
    }

    /// Tell an open GUI the chat list changed (e.g. a subchat was created) so
    /// the sidebar refreshes. GUI-only; no SSE.
    pub fn notify_chats_changed(&self) {
        self.emit_event("chats-changed", serde_json::json!({}));
    }

    /// Ask an open GUI to show a chat — a sub-agent the model wants the user
    /// to watch (0.21.0). `show` is "beside" or "window". GUI-only; no SSE.
    pub fn show_chat(&self, chat_id: &str, from_chat_id: &str, show: &str) {
        self.emit_event("show-tab", serde_json::json!({ "tab": format!("chat:{chat_id}"), "fromChatId": from_chat_id, "show": show }));
    }
}

#[tauri::command(root = "crate")]
pub async fn cancel_stream(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
) -> AppResult<()> {
    cancel_chat(&app, &state.active_streams, &state.tool_approvals, &chat_id).await;
    Ok(())
}

/// `ask_user`, served by the engine: the turn waits here for the answer (a card in the chat, or
/// `POST /api/questions/:id/answer` from a phone or a script). `nobody` says why not to wait.
/// The model's own `timeout_secs` or the user's "decide yourself" end the wait as skipped; `None`: Stop did.
async fn ask_call(
    db_for_notify: &SqlitePool,
    sink: &StreamSink,
    chat_id: &str,
    persp: Option<&str>,
    arguments: &str,
    nobody: Option<&str>,
    cancel: &Arc<AtomicBool>,
) -> Option<String> {
    use crate::questions::{self, Reply};
    if let Some(why) = nobody {
        return Some(questions::skipped_result(why));
    }
    let args: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
    let qs = match crate::tools::ask_user::normalize(&args) {
        Ok(q) => Value::Array(q),
        Err(e) => return Some(serde_json::json!({ "error": e }).to_string()),
    };
    let (id, rx) = questions::open(chat_id, persp, qs.clone());
    sink.emit_for(chat_id, persp, StreamPayload::QuestionAsked { id: id.clone(), questions: qs.clone() });
    crate::phone_notify::notify(sink.app(), db_for_notify, chat_id, crate::phone_notify::Kind::Waiting, "A question for you", "").await;
    let wait = args.get("timeout_secs").and_then(Value::as_u64).map(|s| s.max(30));
    let timed_out = async {
        match wait {
            Some(s) => _ = crate::util::clock::Awake(std::time::Duration::from_secs(s)).within(std::future::pending::<()>()).await,
            None => std::future::pending::<()>().await,
        }
    };
    let reply = tokio::select! {
        r = rx => r.ok(),
        _ = timed_out => None,
        _ = crate::llm::streaming::until_cancelled(cancel) => None,
    };
    questions::close(&id);
    match reply {
        Some(Reply::Answers(a)) => Some(questions::answered_result(&qs, &a)),
        _ if cancel.load(Ordering::Relaxed) => None,
        Some(Reply::Skipped) => Some(questions::skipped_result("The user chose to skip.")),
        None => Some(questions::skipped_result("No answer came.")),
    }
}

/// Every question waiting now, or one chat's.
#[tauri::command(root = "crate")]
pub async fn pending_questions(state: State<'_, AppState>, chat_id: Option<String>) -> AppResult<Vec<crate::questions::PendingQuestion>> {
    if let Some(chat) = &chat_id {
        crate::chat_lock::ensure_open(&state.db, chat).await?;
    }
    crate::chat_lock::of_open_chats(&state.db, crate::questions::pending(chat_id.as_deref()), |q| &q.chat_id).await
}

/// Answer a waiting question: `answers` has one entry per question (a string, or an array of
/// strings for a multi-select); `skip` is "decide yourself".
#[tauri::command(root = "crate")]
pub async fn answer_question(state: State<'_, AppState>, id: String, answers: Option<Vec<Value>>, skip: Option<bool>) -> AppResult<()> {
    if let Some(q) = crate::questions::pending(None).into_iter().find(|q| q.id == id) {
        crate::chat_lock::ensure_open(&state.db, &q.chat_id).await?;
    }
    crate::questions::answer(&id, answers.unwrap_or_default(), skip.unwrap_or(false))
        .map(|_| ())
        .ok_or_else(|| AppError::NotFound("no such question is waiting: it was already answered, or its answer ended (GET /api/questions lists what is)".into()))
}

/// Chats whose latest turn an agent asked for: a helper's work for its lead, a continue after a usage limit too, which
/// no list of running helpers has. Kept past the turn's end, so one decided and not yet begun hears a Stop as well.
static LEADS_TURNS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::LazyLock::new(Default::default);

/// The helpers Stop must reach that are not on the list of running ones, at every depth: those waiting for a usage limit,
/// whose waits end, and those whose turn the lead asked for.
async fn detached_helpers(app: Option<&AppHandle>, db: &SqlitePool, chat_id: &str) -> Vec<String> {
    let mut found = crate::limit_resume::end_helpers_waits(db, chat_id).await.unwrap_or_default();
    for id in &found {
        if let Some(app) = app {
            crate::limit_resume::changed(app, id);
        }
    }
    let below = crate::tools::subchat::helpers_of(db, chat_id).await;
    let led = LEADS_TURNS.lock().unwrap();
    found.extend(below.into_iter().filter(|id| led.contains(id)));
    found
}

/// Stop a chat's turn and everything it started. Shared by the window and the
/// HTTP API, which used to only flip the flag — leaving an approval prompt and
/// every background sub-agent running behind a "stopped" chat.
pub async fn cancel_chat(
    app: &AppHandle,
    active_streams: &RwLock<HashMap<String, Arc<AtomicBool>>>,
    tool_approvals: &ApprovalGate,
    chat_id: &str,
) {
    // Background sub-agents (0.9.10) outlive the tool call that started them, so
    // stopping the chat that spawned them has to stop them too — otherwise Stop
    // looks like it did nothing while five detached turns keep streaming tokens
    // into subchats the user can't cancel from anywhere.
    let mut targets = vec![chat_id.to_string()];
    let mut frontier = vec![chat_id.to_string()];
    // Bounded so a cyclic parent link can't spin here.
    for _ in 0..crate::tools::subchat::MAX_CANCEL_DEPTH {
        let mut next = Vec::new();
        for parent in frontier.drain(..) {
            next.extend(crate::tools::subchat::running_children(&parent));
        }
        if next.is_empty() {
            break;
        }
        targets.extend(next.iter().cloned());
        frontier = next;
    }
    // Stop ends the chat's compete run too, and with it the hold on its edits (0.23.3). Its candidates
    // run as their own chats, not as background sub-agents, so they are stopped here by name.
    let db = tauri::Manager::state::<AppState>(app).db.clone();
    if let Some(run) = crate::compete::run::stop_open(&db, chat_id).await {
        targets.extend(run.candidates.iter().map(|c| c.subchat_id.clone()));
        crate::compete::run::announce(app, &run);
    }

    // Stop means stop: what was queued behind the turn is not sent. It is held
    // *now*, not when the turn finishes unwinding (0.18), as chips the user can
    // send or discard, so it is not lost. A message typed after pressing Stop
    // still goes out: the window releases the composer immediately, and
    // anything sent before the backend has caught up is queued behind the
    // dying turn and delivered once it ends. Held before the turn is told to stop, or a turn that
    // unwinds first would take the queue and send it as its follow-up.
    for id in &targets {
        let kept = crate::commands::pending::take_all(id);
        if !kept.is_empty() {
            let _ = app.emit(
                "stream",
                serde_json::json!({ "chatId": id, "event": held_event(&kept) }),
            );
            let ids: Vec<String> = kept.iter().map(|p| p.id.clone()).collect();
            crate::commands::pending::hold(id, kept);
            crate::commands::pending::mark_held(&db, &ids).await;
        }
    }
    // A helper waiting for a usage limit to reset would go on by itself: its wait ends, and it is stopped like a running
    // one, so a continue already on its way hears it.
    targets.extend(detached_helpers(Some(app), &db, chat_id).await);
    stop_turns(active_streams, &mut targets).await;
    // After the turns are told: a question that closes first reads as one the user skipped.
    crate::questions::cancel_chats(&targets);
    // Deny every pending tool approval for the cancelled chats — the primary
    // (keyed by chat id) and any perspective zones (keyed `chat_id::zone_id`) —
    // so no participant's loop is left blocked waiting on the user.
    // Stop also ends a wait for the usage limit to reset (0.23.0).
    crate::limit_resume::cancel(&db, app, chat_id).await;
    // Once the turn has unwound and written its ending, the window offers
    // Continue (0.23.3).
    let app2 = app.clone();
    let id = chat_id.to_string();
    tokio::spawn(async move {
        for _ in 0..600 {
            if !tauri::Manager::state::<AppState>(&app2).active_streams.read().await.contains_key(&id) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        crate::limit_resume::changed(&app2, &id);
    });
    let mut approvals = tool_approvals.lock().await;
    let keys: Vec<String> = approvals
        .keys()
        .filter(|k| targets.iter().any(|id| approval_key_belongs_to_chat(k, id)))
        .cloned()
        .collect();
    for k in keys {
        if let Some(pending) = approvals.remove(&k) {
            let _ = pending.responder.send(ApprovalAnswer::denied());
        }
    }
}

/// Tell the turns of `targets` to stop, one that is asked for and not yet begun too, and add to them the sub-agents those
/// turns started meanwhile.
pub(crate) async fn stop_turns(streams: &RwLock<HashMap<String, Arc<AtomicBool>>>, targets: &mut Vec<String>) {
    let map = streams.read().await;
    let mut at = 0;
    while let Some(id) = targets.get(at).cloned() {
        // Noted before the flag is looked for, and a turn looks here once its flag is there: one of the two sees the other.
        {
            let mut s = STOPS.lock().unwrap();
            s.0 += 1;
            let n = s.0;
            s.1.insert(id.clone(), n);
        }
        if let Some(flag) = map.get(&id) {
            flag.store(true, Ordering::Relaxed);
        }
        // A Claude Code or Codex process parked on the bridge ends too (0.23.2).
        crate::llm::cli::drop_runs(&id);
        let more: Vec<String> = crate::tools::subchat::running_children(&id).into_iter().filter(|c| !targets.contains(c)).collect();
        targets.extend(more);
        at += 1;
    }
}

/// How many stops there have been, and at which one each chat was last told to.
static STOPS: std::sync::LazyLock<std::sync::Mutex<(u64, HashMap<String, u64>)>> = std::sync::LazyLock::new(Default::default);

pub(crate) fn stops_so_far() -> u64 {
    STOPS.lock().unwrap().0
}

pub(crate) fn stopped_since(chat_id: &str, before: u64) -> bool {
    STOPS.lock().unwrap().1.get(chat_id).is_some_and(|n| *n > before)
}

/// Rewrite a file-writing call's arguments to only the hunks the user took.
///
/// Best-effort by design: if the proposal can no longer be computed (the file
/// moved under us between the prompt and the answer), the original arguments
/// are returned and the tool reports the problem in its own words — which is a
/// better failure than silently writing a partial file built from stale state.
async fn narrowed_arguments(
    db: &SqlitePool,
    chat_id: &str,
    name: &str,
    arguments: &str,
    zone_config: &Value,
    project_dir: Option<&str>,
    hunks: &[usize],
) -> String {
    let args: serde_json::Value = match serde_json::from_str(arguments) {
        Ok(v) => v,
        Err(_) => return arguments.to_string(),
    };
    match crate::review::proposal(db, chat_id, name, &args, zone_config, project_dir).await {
        Some(Ok(p)) => crate::review::narrow_arguments(name, &args, &p, hunks).to_string(),
        _ => arguments.to_string(),
    }
}

/// The approval-map key for a participant: the chat id for the primary, or
/// `chat_id::zone_id` for a perspective zone.
fn approval_key(chat_id: &str, persp_zone_id: Option<&str>) -> String {
    match persp_zone_id {
        Some(z) => format!("{chat_id}::{z}"),
        None => chat_id.to_string(),
    }
}

/// True when an approval key targets the given chat (primary or any of its
/// perspective zones).
/// A turn is over: its stream entry goes, and so does any approval it left in
/// the queue. Dropping the answer channel denies a call that is somehow still
/// waiting, the way Stop does in `cancel_chat`.
/// `stopped`: the user's Stop ended it, which leaves an unfinished plan stopped
/// rather than paused (see `plans::settle_after_turn`).
pub(crate) async fn end_turn(ctx: &EngineCtx, sink: &StreamSink, chat_id: &str, stopped: bool) {
    ctx.active_streams.write().await.remove(chat_id);
    after_turn(ctx, sink, chat_id, stopped).await;
}

/// The rest of [`end_turn`], once the chat is free.
async fn after_turn(ctx: &EngineCtx, sink: &StreamSink, chat_id: &str, stopped: bool) {
    crate::keep_alive::sync(sink.app(), &ctx.active_streams).await;
    ctx.tool_approvals.lock().await.retain(|k, _| !approval_key_belongs_to_chat(k, chat_id));
    match crate::plans::settle_after_turn(&ctx.db, chat_id, stopped).await {
        // After the turn's Done, so the window re-reads the plan it changed.
        Ok(true) => crate::limit_resume::changed(sink.app(), chat_id),
        Ok(false) => {}
        Err(e) => tracing::warn!("couldn't settle the plan after a turn in {chat_id}: {e}"),
    }
}

/// Whether a call of `name` in this step did not fail.
fn ran_ok(calls: &[ToolCall], failures: &[(String, String)], name: &str) -> bool {
    calls.iter().filter(|c| c.function.name == name).count() > failures.iter().filter(|(n, _)| n == name).count()
}

fn approval_key_belongs_to_chat(key: &str, chat_id: &str) -> bool {
    key == chat_id || key.starts_with(&format!("{chat_id}::"))
}

/// Called by the frontend to approve or deny a pending tool execution. A
/// `zone_id` targets a specific perspective zone's pending approval; `None`
/// targets the primary turn.
#[tauri::command(root = "crate")]
/// `hunks` (0.10.2) approves only part of a previewed file change: the call
/// still runs, with its arguments rewritten to exactly the content the user
/// agreed to. Omitted, the call runs as the model wrote it.
pub async fn respond_tool_approval(
    state: State<'_, AppState>,
    chat_id: String,
    zone_id: Option<String>,
    approved: bool,
    hunks: Option<Vec<usize>>,
    requested_at: Option<i64>,
) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    answer_approval(&state.tool_approvals, &chat_id, zone_id.as_deref(), approved, hunks, requested_at).await;
    Ok(())
}

/// Answer the call waiting in `chat_id`; `false` when none is (not asked yet,
/// already answered, or expired). Never held for later: an early answer must
/// not approve a call its sender hasn't seen. `asked_at`: the `requested_at` of
/// the call being answered; it answers no other.
pub async fn answer_approval(
    gate: &ApprovalGate,
    chat_id: &str,
    zone_id: Option<&str>,
    approved: bool,
    hunks: Option<Vec<usize>>,
    asked_at: Option<i64>,
) -> bool {
    let key = approval_key(chat_id, zone_id);
    let mut waiting = gate.lock().await;
    if asked_at.is_some_and(|at| waiting.get(&key).is_some_and(|p| p.requested_at != at)) {
        return false;
    }
    match waiting.remove(&key) {
        Some(pending) => pending.responder.send(ApprovalAnswer { approved, hunks, unanswered: false }).is_ok(),
        None => false,
    }
}

/// The plain words for an `app_control` call (`app_words`), for the step's row: the card's own words, also after it ran.
#[tauri::command(root = "crate")]
pub async fn app_call_words(state: State<'_, AppState>, arguments: String, chat_id: String) -> AppResult<Value> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    Ok(crate::tools::app_words::of(&state.db, &arguments, &chat_id).await)
}

/// Every tool call currently blocked on the user, newest request last.
///
/// The queue exists so a run can be left alone: a phone (or a second window, or
/// a script) can see what is waiting and answer it, instead of the run stalling
/// for five minutes at a dialog nobody is standing in front of and then denying
/// itself. Per-category auto-approval (0.14.2) decides what reaches this queue
/// at all; this decides whether reaching it is the end of the run.
#[tauri::command(root = "crate")]
pub async fn pending_approvals(
    state: State<'_, AppState>,
) -> AppResult<Vec<PendingApprovalView>> {
    Ok(live_approvals(&mut *state.tool_approvals.lock().await))
}

/// The queue as it may be shown: a call is dropped once nothing awaits its answer (its five minutes are up, or its turn
/// ended without taking it out), so a banner cannot outlive the question it asks. Only its turn says when the time is up:
/// dropped here by the clock, a question the computer slept through was refused as it woke, as if somebody had said no.
fn live_approvals(map: &mut HashMap<String, PendingApproval>) -> Vec<PendingApprovalView> {
    let now = crate::util::clock::awake();
    map.retain(|_, p| !p.responder.is_closed());
    let mut out: Vec<PendingApprovalView> = map
        .iter()
        .map(|(key, p)| PendingApprovalView {
            key: key.clone(),
            chat_id: p.chat_id.clone(),
            zone_id: p.zone_id.clone(),
            tool: p.tool.clone(),
            arguments: p.arguments.clone(),
            diff: p.diff.clone(),
            requested_at: p.requested_at,
            expires_in_secs: p.ends.map(|e| e.saturating_sub(now).as_secs_f64().ceil() as i64),
        })
        .collect();
    out.sort_by_key(|v| v.requested_at);
    out
}

/// Put `text` in place of a message's own words. Its pictures, sound and files stay.
pub(crate) async fn set_text(db: &SqlitePool, chat_id: &str, message_id: &str, text: String) -> AppResult<()> {
    let was: String = sqlx::query_scalar("SELECT content FROM messages WHERE id = ?1").bind(message_id).fetch_one(db).await?;
    let content = crate::commands::mirror::with_text(&was, &text)?;
    sqlx::query("UPDATE messages SET content = ?1, edited = 1 WHERE id = ?2").bind(&content).bind(message_id).execute(db).await?;
    crate::remote::share::chat_rewritten(chat_id);
    Ok(())
}

/// Replace a message's text content in place and flag it as user-edited.
/// Used by "edit AI response": the new text becomes the message's one text
/// part (its other parts stay), `edited` is set so the UI can show the marker, and the chat's
/// `updated_at` bumps. Returns the updated message. History/order is untouched,
/// so a later branch from this message copies the edited content verbatim.
#[tauri::command(root = "crate")]
pub async fn update_message(
    state: State<'_, AppState>,
    chat_id: String,
    message_id: String,
    text: String,
) -> AppResult<Message> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    // Confirm the message belongs to this chat before mutating it.
    let role: String = sqlx::query_scalar("SELECT role FROM messages WHERE id = ?1 AND chat_id = ?2")
        .bind(&message_id)
        .bind(&chat_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("message {message_id}")))?;
    // A failed answer's card was for the old words: it goes (resume.rs `edited_since`); Retry still runs the edited message.
    if role == "user" {
        crate::events::record(&state.db, &chat_id, None, None, "message_edited", "A message was edited", None).await;
    }

    let now = now_ts();
    set_text(&state.db, &chat_id, &message_id, text).await?;
    sqlx::query("UPDATE chats SET updated_at = ?1 WHERE id = ?2")
        .bind(now)
        .bind(&chat_id)
        .execute(&state.db)
        .await?;

    let updated = sqlx::query_as::<_, Message>(&format!(
        "SELECT {MSG_COLS} FROM messages WHERE id = ?1"
    ))
    .bind(&message_id)
    .fetch_one(&state.db)
    .await?;
    // Edited content changes the mirrored file (0.7.2).
    crate::commands::mirror::mirror_chat_best_effort(&state.db, &chat_id).await;
    Ok(updated)
}

/// Read the OCR language hint from persisted app_settings (0.4.0). Defaults to
/// "eng". Passed to the OCR engine when falling back for vision-incapable models.
async fn ocr_language(db: &SqlitePool) -> String {
    let raw: Option<Option<String>> = sqlx::query_scalar(
        "SELECT value FROM settings WHERE key = 'app_settings'",
    )
    .fetch_optional(db)
    .await
    .ok()
    .flatten();

    raw.flatten()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get("ocrLanguage").and_then(|v| v.as_str()).map(String::from))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "eng".to_string())
}

/// Layer the settings a tool needs but a zone doesn't store onto a zone's own
/// `tool_config`, so every zone reaches the tools with the same global state.
///
/// Re-applied on a zone switch, because both entries depend on which zone (and
/// so which model) is now answering.
async fn inject_global_tool_config(zone_config: &mut Value, db: &SqlitePool, model: &str, chat_id: &str, sandbox: crate::sandbox::Run) {
    inject_grants(zone_config, db, chat_id).await;
    crate::tools::outputs::allow(zone_config, db, chat_id).await;
    // The shell sandbox, decided per zone: a zone switch can change it.
    let app_mode = app_settings_str(db, "shellSandbox").await;
    let on = crate::sandbox::decide(zone_config.get("shell_sandbox").and_then(Value::as_str), app_mode.as_deref(), sandbox);
    crate::sandbox::record(chat_id, on, sandbox);
    // The run's log says what was fenced.
    if on {
        tracing::info!("shell sandbox on for chat {chat_id}: wrapped {}", crate::sandbox::wrapped_tools().join(", "));
    }
    // A PDF read returns page images by default, which is only useful to a model
    // that can see them. For a vision-incapable one the tool extracts text
    // instead — the same call attachments make, and for the same reason:
    // extracting a PDF's own text beats OCR'ing a picture of the page.
    let vision_capable = model_vision_capable(db, model).await;
    let read_allow = app_settings_value(db, crate::secret_places::SETTING).await;
    let bash_cap = app_settings_u64(db, "bashMaxTimeoutSecs").await;
    let line_numbers = crate::tools::filesystem::line_numbers_on(&zone_config.to_string(), app_flag(db, "readLineNumbers", true).await);
    let Some(obj) = zone_config.as_object_mut() else { return };
    // Resolved here (zone override, else the app setting) so `read` consults one place.
    obj.entry("file_system".to_string()).or_insert_with(|| Value::Object(Default::default()))
        .as_object_mut().map(|fs| fs.insert("line_numbers".to_string(), Value::Bool(line_numbers)));
    obj.insert("vision_capable".to_string(), Value::Bool(vision_capable));
    obj.insert(crate::sandbox::ACTIVE_KEY.to_string(), Value::Bool(on));
    // Always written, so a zone's own config can't bring one.
    obj.insert(crate::secret_places::ALLOW_KEY.to_string(), read_allow);
    obj.insert(crate::key_guard::APPROVED_KEY.to_string(), Value::Null);
    obj.insert(crate::key_guard::NOBODY_KEY.to_string(), Value::Bool(sandbox.unattended || sandbox.alone));
    // The longest `timeout` a bash call may ask for (0.23.3).
    if let Some(secs) = bash_cap {
        obj.insert("bash_max_timeout_secs".to_string(), Value::from(secs));
    }
    // The language an image read falls back to OCR in, for the same zones.
    if !vision_capable {
        obj.insert("ocr_language".to_string(), Value::String(ocr_language(db).await));
    }
}

/// A call's arguments as an approval shows them, with the app's own reason for asking in `submits`. The card and the bar trust that field
/// and pick a call's command or path by name, so what the model wrote under any name its tool doesn't take is shown apart. `words` are what
/// the call would do, in plain words (`app_words`), for a tool whose arguments don't read as that.
fn shown_arguments(raw: &str, reason: Option<String>, words: Option<Value>, schema: Option<&Value>) -> String {
    let mut v = match serde_json::from_str(raw) {
        Ok(Value::Object(v)) => v,
        _ if raw.trim().is_empty() => Default::default(),
        // The page's JSON reader takes some text this one doesn't: as text, nothing in it is read as a field.
        _ => serde_json::Map::from_iter([("arguments".to_string(), Value::from(raw))]),
    };
    if let Some(own) = schema.and_then(|s| s["properties"].as_object()).filter(|p| !p.is_empty()) {
        let (known, other): (serde_json::Map<_, _>, serde_json::Map<_, _>) = v.into_iter().partition(|(k, _)| own.contains_key(k) || k == "arguments");
        v = known;
        if !other.is_empty() {
            v.insert("other fields".into(), Value::Object(other));
        }
    }
    for ours in ["submits", tools::app_words::KEY] {
        if let Some(theirs) = v.remove(ours) {
            v.insert(format!("{ours} (from the agent)"), theirs);
        }
    }
    if let Some(why) = reason {
        v.insert("submits".into(), Value::String(why));
    }
    if let Some(words) = words {
        v.insert(tools::app_words::KEY.into(), words);
    }
    Value::Object(v).to_string()
}

/// Write the chat's granted paths (0.19.3, `grants`) into the turn's tool
/// config, where `filesystem::allowed_roots` reads them. Read once per turn and
/// again on a zone switch — never per tool call, so the scope cannot change
/// halfway through a step. The key is replaced, not merged, so a zone config
/// that somehow carried one in never adds to it.
pub(crate) async fn inject_grants(zone_config: &mut Value, db: &SqlitePool, chat_id: &str) {
    let roots = crate::grants::roots(db, chat_id).await;
    let Some(obj) = zone_config.as_object_mut() else { return };
    let fs = obj
        .entry("file_system".to_string())
        .or_insert_with(|| Value::Object(Default::default()));
    if let Some(fs) = fs.as_object_mut() {
        if roots.is_empty() {
            fs.remove("granted_roots");
        } else {
            fs.insert("granted_roots".to_string(), serde_json::json!(roots));
        }
    }
}

/// Can this model accept image input? The user's manual `visionOverrides` entry
/// beats the name heuristic in both directions. One helper because the answer
/// decides three separate things — whether images survive into the history,
/// whether a PDF comes back as pages or text, and whether the tools even offer
/// the model an image (see [`crate::tools::ToolContext::vision_capable`]) — and
/// they must not disagree.
pub(crate) async fn model_vision_capable(db: &SqlitePool, model: &str) -> bool {
    match vision_override(db, model).await.as_deref() {
        Some("on") => true,
        Some("off") => false,
        // what the provider's own model list said, when it was read; else the name
        _ => vision_detected(db, model).await.unwrap_or_else(|| crate::ocr::is_vision_capable(model)),
    }
}

/// The `vision_detected` row: what each provider's model listing said about image input (see `fetch_models`).
pub(crate) async fn vision_detected(db: &SqlitePool, model: &str) -> Option<bool> {
    let raw: Option<Option<String>> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'vision_detected'")
        .fetch_optional(db).await.ok().flatten();
    serde_json::from_str::<serde_json::Value>(&raw.flatten()?).ok()?.get(model)?.as_bool()
}

/// Can this model take audio (or video) as input? The `audioOverrides` /
/// `videoOverrides` app settings beat the name heuristic, exactly as
/// `visionOverrides` does for images (0.18.1).
pub(crate) async fn model_media_capable(db: &SqlitePool, model: &str, kind: MediaKind) -> bool {
    let key = match kind {
        MediaKind::Audio => "audioOverrides",
        MediaKind::Video => "videoOverrides",
    };
    let raw: Option<Option<String>> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
            .fetch_optional(db)
            .await
            .ok()
            .flatten();
    let ov = raw
        .flatten()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get(key)?.get(model)?.as_str().map(String::from));
    match ov.as_deref() {
        Some("on") => true,
        Some("off") => false,
        _ => crate::ocr::is_media_capable(model, kind),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MediaKind {
    Audio,
    Video,
}

/// What decides a model's thinking shape besides its name (0.18.1): the
/// user's `thinkingOverrides` entry for it, what the provider reports about it
/// (0.24), and the models.dev catalogue's `reasoning` flag.
pub(crate) async fn thinking_hint(
    db: &SqlitePool,
    base_url: &str,
    api_key: Option<&str>,
    model: &str,
) -> crate::llm::thinking::Hint {
    let raw: Option<Option<String>> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
            .fetch_optional(db)
            .await
            .ok()
            .flatten();
    let control = raw
        .flatten()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| v.get("thinkingOverrides")?.get(model).cloned())
        .and_then(|v| serde_json::from_value::<crate::llm::thinking::Control>(v).ok());
    // Unit tests run against stub servers that count their requests.
    let detected = if cfg!(test) || control.is_some() {
        None
    } else {
        crate::llm::thinking::detect(base_url, api_key, model).await
    };
    crate::llm::thinking::Hint {
        control,
        detected,
        catalog_reasoning: crate::llm::context_window::catalog_reasoning(model),
    }
}

/// Look up the user's manual vision override for a model, from the
/// `visionOverrides` map in app settings: `Some("on")` = always send images,
/// `Some("off")` = always OCR to text, `None` = auto (use the name heuristic).
pub(crate) async fn vision_override(db: &SqlitePool, model: &str) -> Option<String> {
    let raw: Option<Option<String>> = sqlx::query_scalar(
        "SELECT value FROM settings WHERE key = 'app_settings'",
    )
    .fetch_optional(db)
    .await
    .ok()
    .flatten();

    raw.flatten()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| {
            v.get("visionOverrides")?
                .get(model)?
                .as_str()
                .map(String::from)
        })
        .filter(|s| s == "on" || s == "off")
}

/// Run the agentic loop against the chat's existing history without inserting
/// a new user message. Used by "regenerate" after we've trimmed previous responses.
#[tauri::command(root = "crate")]
pub async fn regenerate_response(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
) -> AppResult<()> {
    let ctx = EngineCtx::from_state(&state);
    let sink = StreamSink::tauri(app);
    run_regenerate_entry(&ctx, &sink, &chat_id).await
}

/// Shared entry point for "regenerate" used by both the Tauri command and the
/// HTTP API: registers a cancel flag, runs the loop + perspectives, cleans up.
/// A 404 for a chat that isn't there: a regenerate answered 200 with nothing,
/// and a participant's failed on the messages table's foreign key (a 500).
pub(crate) async fn require_chat(db: &SqlitePool, chat_id: &str) -> AppResult<()> {
    let found: Option<String> =
        sqlx::query_scalar("SELECT id FROM chats WHERE id = ?1").bind(chat_id).fetch_optional(db).await?;
    found.map(|_| ()).ok_or_else(|| AppError::NotFound(format!("chat {chat_id}")))
}

pub(crate) const BUSY: &str = "This chat is still working: stop it, or wait for it to finish, then try again.";

type Streams = Arc<RwLock<HashMap<String, Arc<AtomicBool>>>>;

/// A chat claimed for one turn. Dropped before [`Held::end`] (the turn panicked, or whoever ran it went away), the chat is
/// let go all the same: it would say "Working…" until a restart, with nothing left to hear Stop.
struct Held {
    streams: Streams,
    chat_id: String,
    cancel: Arc<AtomicBool>,
    /// What else a turn cut off like that needs, once the chat is free.
    lost: Option<Box<dyn FnOnce() + Send>>,
}

impl Held {
    /// If the turn is cut off, have the chat's windows told, and its approvals, plan and queue settled.
    fn tells(&mut self, ctx: &EngineCtx, sink: &StreamSink) {
        let (ctx, sink, chat_id, cancel) = (ctx.clone(), sink.clone(), self.chat_id.clone(), self.cancel.clone());
        self.lost = Some(Box::new(move || {
            tauri::async_runtime::spawn(async move {
                // A quit is no such end: the next start finds the turn as a crash leaves it.
                crate::util::children::hold_if_quitting().await;
                if crate::triggers::restart::was_set_aside(&chat_id) {
                    crate::keep_alive::sync(sink.app(), &ctx.active_streams).await;
                    sink.emit(&chat_id, StreamPayload::Cancelled);
                    return;
                }
                tracing::error!("the turn in {chat_id} was cut off before its end");
                after_turn(&ctx, &sink, &chat_id, cancel.load(Ordering::SeqCst)).await;
                sink.emit(&chat_id, StreamPayload::Error { message: "The answer stopped unexpectedly (a bug in MultiZone)".into() });
                // What was queued behind it is held, as after any failure: nothing is left to send it.
                let queued = crate::commands::pending::take_all(&chat_id);
                if !queued.is_empty() {
                    hold_after_failure(&ctx, &sink, &chat_id, queued).await;
                }
            });
        }));
    }

    /// Whether an agent asked for this turn: then Stop of a chat above reaches it.
    /// A goal's own turns (`autonomous`) keep the goal's rules.
    fn asked_by(&self, ov: &TurnOverride) {
        if (ov.agent_driven || ov.for_lead) && !ov.autonomous {
            LEADS_TURNS.lock().unwrap().insert(self.chat_id.clone());
        }
    }

    /// A Stop from before this turn was there to hear it.
    fn heeds(&self, stops_before: Option<u64>) {
        if stops_before.is_some_and(|n| stopped_since(&self.chat_id, n)) {
            self.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// The turn is over. Returns whether Stop ended it.
    async fn end(self, ctx: &EngineCtx, sink: &StreamSink) -> bool {
        let stopped = self.cancel.load(Ordering::SeqCst);
        end_turn(ctx, sink, &self.chat_id, stopped).await;
        stopped
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let (streams, chat_id, cancel, lost) = (self.streams.clone(), std::mem::take(&mut self.chat_id), self.cancel.clone(), self.lost.take());
        tauri::async_runtime::spawn(async move {
            let mut held = streams.write().await;
            // Ended as it should, or another turn has the chat by now.
            if !held.get(&chat_id).is_some_and(|c| Arc::ptr_eq(c, &cancel)) {
                return;
            }
            held.remove(&chat_id);
            drop(held);
            if let Some(lost) = lost {
                lost();
            }
        });
    }
}

/// Claim the chat for a new turn; None when one is running. Looked at and taken under one lock, so two can't both begin.
async fn take_turn(streams: &Streams, chat_id: &str) -> Option<Held> {
    let mut held = streams.write().await;
    (!held.contains_key(chat_id)).then(|| hold(streams, &mut held, chat_id))
}

/// Claim a chat seen to be free under the same lock, `held` being `streams` locked.
fn hold(streams: &Streams, held: &mut HashMap<String, Arc<AtomicBool>>, chat_id: &str) -> Held {
    let cancel = Arc::new(AtomicBool::new(false));
    held.insert(chat_id.to_string(), cancel.clone());
    // Yours until the claimer says an agent asked (`asked_by`).
    LEADS_TURNS.lock().unwrap().remove(chat_id);
    Held { streams: streams.clone(), chat_id: chat_id.to_string(), cancel, lost: None }
}

pub async fn run_regenerate_entry(
    ctx: &EngineCtx,
    sink: &StreamSink,
    chat_id: &str,
) -> AppResult<()> {
    require_chat(&ctx.db, chat_id).await?;
    // Every turn reads the transcript into a model, so a locked chat runs none
    // until the user opens it — whoever asks (window, API, scheduler).
    crate::chat_lock::ensure_open(&ctx.db, chat_id).await?;
    let mut held = take_turn(&ctx.active_streams, chat_id).await.ok_or_else(|| AppError::Conflict(BUSY.into()))?;
    held.tells(ctx, sink);
    // The answer asked for now is instead of the one waiting for the usage limit to reset.
    crate::limit_resume::cancel(&ctx.db, sink.app(), chat_id).await;
    crate::keep_alive::sync(sink.app(), &ctx.active_streams).await;

    let result = run_regenerate(ctx, sink, chat_id, held.cancel.clone()).await;

    held.end(ctx, sink).await;

    if let Err(e) = &result {
        sink.emit(chat_id, StreamPayload::Error { message: e.to_string() });
    }
    flush_pending_after(ctx, sink, chat_id, turn_failed(chat_id, &result).is_some()).await;
    result
}

async fn run_regenerate(
    ctx: &EngineCtx,
    sink: &StreamSink,
    chat_id: &str,
    cancel: Arc<AtomicBool>,
) -> AppResult<()> {
    let ov = TurnOverride { guest: crate::remote::share::asked_again(&ctx.db, chat_id).await?, ..TurnOverride::default() };
    let _guest_turn = crate::remote::share::GuestTurn::enter(chat_id, ov.guest.as_ref());
    let _room = crate::remote::joined::RoomTurn::enter(&ctx.db, chat_id).await?;
    run_turn(ctx, sink, chat_id, &ov, cancel).await;
    Ok(())
}

/// Re-runs a single participant for the latest round — the primary
/// (`zone_id = None`) or one perspective zone (`Some(z)`) — leaving every other
/// participant's answer untouched. The old answer goes once the turn is ours, so
/// a refusal (409, the chat is working) leaves it where it is.
#[tauri::command(root = "crate")]
pub async fn regenerate_participant(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
    zone_id: Option<String>,
    resume: Option<bool>,
) -> AppResult<()> {
    let ctx = EngineCtx::from_state(&state);
    let sink = StreamSink::tauri(app);
    run_regenerate_participant_entry(&ctx, &sink, &chat_id, zone_id, resume == Some(true)).await
}

/// Shared entry for per-participant regenerate (Tauri + HTTP API): registers a
/// cancel flag, runs just the one participant, cleans up.
/// Why a turn's stream ended early, in words that match what happened: the
/// provider answering with an error (`reported`, e.g. a CLI's "Not logged in")
/// is not a dropped connection, and "send it again" would not help.
fn stream_failure(zone: &str, error: &str, reported: bool, kept: bool) -> String {
    match (reported, kept) {
        (true, false) => format!("{zone} answered with an error: {error}"),
        (true, true) => format!("{zone} answered with an error part-way through: {error}. What had arrived is kept above, but it is unfinished."),
        (false, false) => format!("The connection to {zone} dropped before it sent anything ({error}). No reply was saved. Retry carries on from your message."),
        (false, true) => format!(
            "The connection to {zone} dropped part-way through its answer ({error}). What had arrived is kept above, but it is unfinished."
        ),
    }
}

/// Only a zone answering in this chat (a perspective now, or one with an answer
/// in it) can be re-run: any other would add a voice nobody asked into it.
async fn require_participant(db: &SqlitePool, chat_id: &str, zone_id: &str) -> AppResult<()> {
    let there: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM zones WHERE id = ?1)").bind(zone_id).fetch_one(db).await?;
    if !there {
        return Err(AppError::Invalid("That zone was deleted, so it can't answer again.".into()));
    }
    let found: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM chat_zones WHERE chat_id = ?1 AND zone_id = ?2)
             OR EXISTS (SELECT 1 FROM messages WHERE chat_id = ?1 AND zone_id = ?2)",
    )
    .bind(chat_id)
    .bind(zone_id)
    .fetch_one(db)
    .await?;
    if found { Ok(()) } else { Err(AppError::Invalid(format!("zone {zone_id} isn't answering in this chat"))) }
}

/// The ids of the messages an answer again replaces, the guest whose question it answers, and the joined board's room it is in.
type Again = (Vec<String>, Option<crate::remote::share::GuestRef>, Option<crate::remote::joined::RoomTurn>);

/// Claim the turn, then take out the answer it replaces, in that order: refused, nothing is gone. With the turn come
/// the ids taken out, or why that failed (the turn is claimed, so the caller ends it).
async fn begin_again(ctx: &EngineCtx, chat_id: &str, zone_id: Option<&str>, keep: bool) -> AppResult<(Held, AppResult<Again>)> {
    let held = take_turn(&ctx.active_streams, chat_id).await.ok_or_else(|| AppError::Conflict(BUSY.into()))?;
    let removed = async {
        let guest = crate::remote::share::asked_again(&ctx.db, chat_id).await?;
        let room = crate::remote::joined::RoomTurn::enter(&ctx.db, chat_id).await?;
        let gone = if keep { Vec::new() } else { crate::commands::chats::remove_answer(&ctx.db, chat_id, zone_id).await? };
        Ok((gone, guest, room))
    };
    Ok((held, removed.await))
}

pub async fn run_regenerate_participant_entry(
    ctx: &EngineCtx,
    sink: &StreamSink,
    chat_id: &str,
    zone_id: Option<String>,
    // A side zone's failed answer goes on: what it did stays, so no tool runs twice.
    resume: bool,
) -> AppResult<()> {
    require_chat(&ctx.db, chat_id).await?;
    if let Some(z) = &zone_id {
        require_participant(&ctx.db, chat_id, z).await?;
    }
    crate::chat_lock::ensure_open(&ctx.db, chat_id).await?;
    let (mut held, removed) = begin_again(ctx, chat_id, zone_id.as_deref(), resume).await?;
    held.tells(ctx, sink);
    if zone_id.is_none() {
        crate::limit_resume::cancel(&ctx.db, sink.app(), chat_id).await;
    }
    crate::keep_alive::sync(sink.app(), &ctx.active_streams).await;
    note_watched(&ctx.db, chat_id, &TurnOverride::default()).await;

    let result = match removed {
        Err(e) => Err(e),
        Ok((ids, guest, _room)) => {
            if !ids.is_empty() {
                sink.emit_for(chat_id, zone_id.as_deref(), StreamPayload::AnswerRemoved { ids });
            }
            let ov = TurnOverride { guest, ..TurnOverride::default() };
            let _guest_turn = crate::remote::share::GuestTurn::enter(chat_id, ov.guest.as_ref());
            match &zone_id {
                Some(z) => {
                    let note = if resume { Some(resume::lane_note(&ctx.db, chat_id, z).await) } else { None };
                    run_perspective(ctx, sink, chat_id, z, note, held.cancel.clone()).await
                }
                None => run_agentic_loop(ctx, sink, chat_id, &ov, held.cancel.clone()).await,
            }
        }
    };

    held.end(ctx, sink).await;

    if let Err(e) = &result {
        sink.emit_for(chat_id, zone_id.as_deref(), StreamPayload::Error { message: e.to_string() });
    }
    // This path bypasses run_turn, so mirror here too (0.7.2).
    crate::commands::mirror::mirror_chat_best_effort(&ctx.db, chat_id).await;
    flush_pending_after(ctx, sink, chat_id, turn_failed(chat_id, &result).is_some()).await;
    result
}

/// What a chat's last run left behind: whether it is running, an interrupted
/// run to resume, and its loop-guard stops (0.22.0).
#[tauri::command(root = "crate")]
pub async fn chat_turn_state(state: State<'_, AppState>, chat_id: String) -> AppResult<resume::TurnState> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    Ok(resume::turn_state(&EngineCtx::from_state(&state), &chat_id).await)
}

/// Every recently interrupted run, newest first (0.22.0).
#[tauri::command(root = "crate")]
pub async fn list_interrupted_runs(state: State<'_, AppState>) -> AppResult<Vec<resume::Interrupted>> {
    Ok(resume::list_interrupted(&EngineCtx::from_state(&state)).await)
}

/// Pick up the chat's interrupted run from its last completed step (0.22.0).
#[tauri::command(root = "crate")]
pub async fn resume_run(app: AppHandle, state: State<'_, AppState>, chat_id: String) -> AppResult<()> {
    let ctx = EngineCtx::from_state(&state);
    let sink = StreamSink::tauri(app);
    resume::run_resume_entry(&ctx, &sink, &chat_id).await
}

#[tauri::command(root = "crate")]
pub async fn send_message(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
    parts: Vec<InputPart>,
    override_zone_id: Option<String>,
    override_model: Option<String>,
    replaces: Option<String>,
) -> AppResult<()> {
    let ctx = EngineCtx::from_state(&state);
    let sink = StreamSink::tauri(app);
    let ov = TurnOverride {
        replaces,
        zone_id: override_zone_id.filter(|s| !s.is_empty()),
        model: override_model.filter(|s| !s.trim().is_empty()),
        // A person is on the other end of this one, including when they send
        // into a subchat a leader started.
        agent_driven: false,
        unattended: false,
        note: None,
        limit_attempt: 0,
        continues: false,
        sandbox: None,
        autonomous: false,
        guest: None,
        ..Default::default()
    };
    run_send_entry(&ctx, &sink, &chat_id, parts, ov).await
}

/// Shared entry point for "send" used by both the Tauri command and the HTTP
/// API: registers a cancel flag, runs the send, cleans up.
///
/// Runs again for anything the user queued while the turn was in flight (see
/// `commands::pending`) — the `next`-mode messages plus any steer the model
/// finished before reaching. That is a loop rather than recursion so a user who
/// keeps typing can't grow the stack, and it is here rather than in the Tauri
/// command so the HTTP API and sub-agent turns behave the same way.
pub async fn run_send_entry(
    ctx: &EngineCtx,
    sink: &StreamSink,
    chat_id: &str,
    mut parts: Vec<InputPart>,
    ov: TurnOverride,
) -> AppResult<()> {
    if let Err(e) = crate::chat_lock::ensure_open(&ctx.db, chat_id).await {
        if !ov.from_queue.is_empty() {
            hold_after_failure(ctx, sink, chat_id, ov.from_queue).await;
        }
        return Err(e);
    }
    // A new message replaces a wait for the usage limit to reset (0.23.0). The wait's own continue ends it once saved.
    if ov.limit_attempt == 0 {
        crate::limit_resume::cancel(&ctx.db, sink.app(), chat_id).await;
    }
    // The one-shot zone/model override belongs to the message it was set for.
    // A queued follow-up is a plain user turn against the chat's own zone.
    let mut ov = ov.from_caller();
    let mut first = true;
    loop {
        // One turn per chat at a time — enforced here, where every sender
        // (GUI, HTTP API, sub-agents) passes, rather than trusted to the
        // composer's idea of whether the chat is busy. The window this closes
        // is a real one: between the model asking for a tool and the tool
        // answering, the transcript ends on an assistant message with
        // `tool_calls`, and a user message persisted there splits the call
        // from its result. Every provider then rejects the next request
        // ("assistant message with 'tool_calls' must be followed by tool
        // messages"), and the chat is wedged until someone deletes the
        // message. So a send into a running turn is held as a `next` follow-up
        // — the same thing the composer does on purpose — and delivered when
        // the turn ends. Only text can be held (the queue carries text and hidden
        // text), so a send with attachments is refused with a reason instead.
        let mut held = match take_turn(&ctx.active_streams, chat_id).await {
            Some(held) => held,
            None => {
                // A shared chat's guest message is not queued: it would run later as the host's own (no guest name, no
                // cost to the guest) after the guest page was told "sent". Say so on the stream; the page shows it and frees Send.
                if !queues_when_busy(&ov) {
                    let why = "The agent was still answering, so that message was not sent. Send it again.";
                    sink.emit(chat_id, StreamPayload::Error { message: why.into() });
                    return Err(AppError::Other(why.into()));
                }
                let mut text = Vec::new();
                let mut hidden = Vec::new();
                if first {
                    hidden.extend(joined_board(ctx, chat_id, &ov).await);
                }
                let mut has_media = false;
                for p in &parts {
                    match p {
                        InputPart::Text { text: t } => text.push(t.as_str()),
                        InputPart::HiddenText { text: t } => hidden.push(t.clone()),
                        _ => has_media = true,
                    }
                }
                if ov.replaces.is_some() {
                    return Err(AppError::Conflict("This chat is still answering. Stop it or wait for it to finish, then send the edit.".into()));
                }
                if has_media {
                    return Err(AppError::Other(
                        "This chat is still working on the previous message. Wait for it to finish before sending attachments."
                            .into(),
                    ));
                }
                let text = text.join("

");
                if text.trim().is_empty() && !parts.iter().any(|p| matches!(p, InputPart::HiddenText { .. })) {
                    return Ok(());
                }
                let asks = crate::triggers::restart::turn_asks(&ctx.db, chat_id, &ov, true).await;
                // Also what tells the queue that you didn't write it.
                let since = ov.stops_before.or_else(|| (!crate::triggers::restart::by_you(&ov, true)).then(stops_so_far));
                let mode = crate::commands::pending::Mode::Next;
                let pick = crate::commands::pending::Pick::new(ov.zone_id.clone(), ov.model.clone());
                let tell = |id: &str| sink.emit(chat_id, StreamPayload::PendingQueued { id: id.into(), text: text.clone(), mode, pick: pick.clone() });
                if crate::commands::pending::queue_if_running(&ctx.db, &ctx.active_streams, chat_id, None, text.clone(), hidden, mode, pick.clone(), asks, ov.agent_driven, since, tell).await.is_none() {
                    continue; // the turn ended meanwhile: this one is ours
                }
                // Queued again under a new id (another turn got there first): the old row would offer it twice.
                let old: Vec<String> = ov.from_queue.iter().map(|p| p.id.clone()).collect();
                crate::commands::pending::forget(&ctx.db, &old).await;
                // It is queued whatever happens here: at worst a repeat isn't known as one.
                if let Ok(mut db) = ctx.db.acquire().await {
                    let _ = note_sent(&mut db, chat_id, &ov).await;
                }
                return Ok(());
            }
        };
        held.tells(ctx, sink);
        held.asked_by(&ov);
        held.heeds(ov.stops_before);
        let cancel = held.cancel.clone();
        crate::keep_alive::sync(sink.app(), &ctx.active_streams).await;
        let room = crate::remote::joined::RoomTurn::enter(&ctx.db, chat_id).await;
        // With the chat claimed: the board's host may take long to answer, and only a claimed chat hears Stop.
        if std::mem::take(&mut first) {
            if let Some(Some(text)) = or_stopped(&cancel, joined_board(ctx, chat_id, &ov)).await {
                parts.insert(0, InputPart::HiddenText { text });
            }
        }

        // Held for this one turn: what it costs is the guest's (`share::charge`).
        let guest_turn = crate::remote::share::GuestTurn::enter(chat_id, ov.guest.as_ref());
        FAILED_TURNS.lock().unwrap().remove(chat_id);
        let result = match &room {
            Ok(_) => run_send(ctx, sink, chat_id, parts, &ov, cancel.clone()).await,
            Err(e) => Err(AppError::Other(e.to_string())),
        };
        drop((guest_turn, room));
        // A provider error is reported on the stream and the turn still returns Ok, so `result` alone misses it.
        let failed = turn_failed(chat_id, &result);

        let stopped = held.end(ctx, sink).await;
        if !stopped && !ov.agent_driven && !ov.unattended {
            let (title, body) = match &failed {
                None => ("Finished", String::new()),
                Some(why) => ("Couldn't finish the answer", why.chars().take(160).collect()),
            };
            crate::phone_notify::notify(sink.app(), &ctx.db, chat_id, crate::phone_notify::Kind::Finished, title, &body).await;
        }

        if let Err(e) = &result {
            sink.emit(chat_id, StreamPayload::Error { message: e.to_string() });
        }

        // An error from `run_send` means nothing was saved: what it was to send from the queue is nowhere else.
        let mut queued = if result.is_err() { std::mem::take(&mut ov.from_queue) } else { Vec::new() };
        let (stops, waiting) = next_up(ctx, sink, chat_id).await;
        queued.extend(waiting);
        if queued.is_empty() {
            return result;
        }
        // A failed turn must not swallow what was lined up behind it, and
        // retrying on its own could fail the same way: hold it as chips with
        // Send now / Discard. (`cancel_chat` holds a stop's queue at the moment
        // of the stop, so what is here after a stop was sent after it.)
        if failed.is_some() {
            hold_after_failure(ctx, sink, chat_id, queued).await;
            return result;
        }
        let queued = crate::commands::pending::alike(chat_id, queued);
        let ids: Vec<String> = queued.iter().map(|p| p.id.clone()).collect();
        sink.emit(chat_id, StreamPayload::PendingCleared { ids });

        crate::tools::subchat::keep_follow_up(&ctx.db, chat_id, &queued).await;
        parts = crate::commands::pending::as_parts(&queued);
        ov = TurnOverride { stops_before: Some(stops), ..crate::commands::pending::turn_of(&queued) };
    }
}

/// What waited for the turn's end and goes out now. What a Stop was for is held instead: an agent's message, or a continue,
/// asked for before it and queued after it. With it the `stops_so_far` before the queue was taken: a later Stop finds
/// nothing in it to hold.
async fn next_up(ctx: &EngineCtx, sink: &StreamSink, chat_id: &str) -> (u64, Vec<crate::commands::pending::Pending>) {
    let stops = stops_so_far();
    let (late, queued): (Vec<_>, Vec<_>) = crate::commands::pending::take_all(chat_id).into_iter().partition(|p| p.stopped(chat_id));
    if !late.is_empty() {
        hold_after_failure(ctx, sink, chat_id, late).await;
    }
    (stops, queued)
}

/// The room chat of a board joined from another app: the agent reads the board as it is now, as a host's room does
/// (it has no board_read there: the board's text is someone else's).
async fn joined_board(ctx: &EngineCtx, chat_id: &str, ov: &TurnOverride) -> Option<String> {
    if ov.guest.is_some() {
        return None;
    }
    let bid = crate::remote::joined::room(&ctx.db, chat_id).await?;
    if let Some(j) = crate::remote::joined::get(&ctx.db, &bid).await {
        let _ = crate::remote::joined::fetch(&ctx.db, &j).await;
    }
    let board = crate::commands::boards::get(&ctx.db, &bid).await.ok()?;
    Some(crate::handover::board_material(&crate::tools::boards::read_text_for(chat_id, &board)))
}

/// Chats whose running turn's main loop ended in an error (reported on the stream, not returned).
static FAILED_TURNS: std::sync::LazyLock<std::sync::Mutex<HashMap<String, String>>> = std::sync::LazyLock::new(Default::default);

fn note_failed(chat_id: &str, why: &AppError) {
    let mut why = why.to_string();
    // As on the stream: it may quote the key a guest's turn sent.
    crate::remote::share::scrub_key(chat_id, &mut why);
    FAILED_TURNS.lock().unwrap().insert(chat_id.to_string(), why);
}

#[derive(Debug, Clone, Serialize)]
pub struct PendingHeldItem {
    id: String,
    text: String,
    #[serde(flatten)]
    pick: crate::commands::pending::Pick,
}

async fn hold_after_failure(ctx: &EngineCtx, sink: &StreamSink, chat_id: &str, queued: Vec<crate::commands::pending::Pending>) {
    let ids: Vec<String> = queued.iter().map(|p| p.id.clone()).collect();
    // Written again rather than marked: the row of one that was being sent is gone.
    crate::commands::pending::keep_held(&ctx.db, chat_id, queued).await;
    let held: Vec<_> = crate::commands::pending::list(chat_id).into_iter().filter(|p| ids.contains(&p.id)).collect();
    sink.emit(chat_id, held_event(&held));
}

/// Why a turn that just ended failed, if it did: an error returned, or one reported on the stream.
fn turn_failed<T>(chat_id: &str, result: &AppResult<T>) -> Option<String> {
    let reported = FAILED_TURNS.lock().unwrap().remove(chat_id);
    result.as_ref().err().map(ToString::to_string).or(reported)
}

fn held_event(queued: &[crate::commands::pending::Pending]) -> StreamPayload<'static> {
    StreamPayload::PendingHeld { items: queued.iter().map(|p| PendingHeldItem { id: p.id.clone(), text: p.text.clone(), pick: p.pick.clone() }).collect() }
}

/// The zone to hand a failed turn to, if it may be handed on: once a turn, and never one a guest pays with their own key.
fn fallback_of(chat_id: &str, zone: &Zone, used: bool) -> Option<String> {
    zone.fallback_zone_id.clone().filter(|_| !used && !crate::remote::share::on_own_key(chat_id))
}

/// Who answers for a zone that failed over and whose provider has not answered a probe since (0.22, `fallback`): the turn
/// goes to the fallback at once rather than pay the dead provider's failure again. The probe brings the zone back.
/// Not on a guest's own key, which is for this provider alone.
async fn stand_in(db: &SqlitePool, chat_id: &str, turn_id: &str, persp: Option<&str>, zone: &Zone) -> Option<(Zone, Provider)> {
    let fid = crate::fallback::standing_in(&zone.id).filter(|_| !crate::remote::share::on_own_key(chat_id))?;
    let (fz, fp) = load_zone_and_provider(db, &fid).await.ok()?;
    crate::events::record(
        db,
        chat_id,
        Some(turn_id),
        persp,
        "zone_fallback",
        format!("{} is still not answering — {} is answering for it", zone.name, fz.name),
        Some(serde_json::json!({ "from": zone.name, "to": fz.name, "standing": true })),
    )
    .await;
    Some((fz, fp))
}

/// Whether the app asks the zone's lead by itself when a turn repeats itself. Never on a guest's, or in a joined board's room: the lead is shown the
/// host's uncommitted changes, and its answer goes into the turn.
async fn asks_lead_itself(db: &SqlitePool, chat_id: &str, zone: &Zone) -> bool {
    crate::tools::lead::setting(&zone.tool_config).is_some() && !crate::remote::share::as_a_guest(db, chat_id).await
}

/// The approved plan a running turn follows. The host's plans stay the host's on a guest's turn, whatever is done to them meanwhile.
async fn turns_plan(db: &SqlitePool, chat_id: &str, zone_id: &str) -> Option<crate::plans::Plan> {
    if crate::remote::share::is_guest_turn(chat_id) {
        return None;
    }
    crate::plans::active_plan(db, chat_id, Some(zone_id)).await
}

/// Whether a send into a running turn waits as a follow-up (the host's own messages do; a guest's does not).
fn queues_when_busy(ov: &TurnOverride) -> bool {
    ov.guest.is_none()
}

/// Send anything the user queued during a turn that did not go through
/// [`run_send_entry`] (regenerate, and per-participant regenerate). Same rule:
/// the queue a stop left behind was dropped by `cancel_chat`, so whatever is
/// here now is delivered as a new turn.
async fn flush_pending_after(ctx: &EngineCtx, sink: &StreamSink, chat_id: &str, failed: bool) {
    let (stops, queued) = next_up(ctx, sink, chat_id).await;
    if queued.is_empty() {
        return;
    }
    // A failed regenerate holds the queue like a failed send: retrying could fail the same way.
    if failed {
        hold_after_failure(ctx, sink, chat_id, queued).await;
        return;
    }
    let queued = crate::commands::pending::alike(chat_id, queued);
    let ids: Vec<String> = queued.iter().map(|p| p.id.clone()).collect();
    sink.emit(chat_id, StreamPayload::PendingCleared { ids });
    let parts = crate::commands::pending::as_parts(&queued);
    if let Err(e) = run_send_entry(ctx, sink, chat_id, parts, TurnOverride { stops_before: Some(stops), ..crate::commands::pending::turn_of(&queued) }).await {
        tracing::warn!("queued follow-up for {chat_id} failed: {e}");
    }
}

async fn run_send(
    ctx: &EngineCtx,
    sink: &StreamSink,
    chat_id: &str,
    parts: Vec<InputPart>,
    ov: &TurnOverride,
    cancel: Arc<AtomicBool>,
) -> AppResult<()> {
    // Validate the chat exists before persisting anything. A missing zone is
    // fine — the chat runs in "simple" mode against the default provider — but
    // we resolve it now so we fail fast if no model can be determined.
    sqlx::query_as::<_, Chat>(&format!(
        "SELECT {CHAT_COLS} FROM chats WHERE id = ?1"
    ))
    .bind(chat_id)
    .fetch_optional(&ctx.db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("chat {chat_id}")))?;
    if let Some(id) = &ov.replaces {
        crate::commands::chats::sent_at(&mut *ctx.db.acquire().await?, chat_id, id).await?;
    }
    let shown = parts.iter().any(|p| !matches!(p, InputPart::HiddenText { .. } | InputPart::HiddenImage { .. }));

    // Resolve the mode now (honouring any override) so we fail fast before
    // persisting. Smart/Simple both just need a usable default provider+model
    // (Smart uses it as the router); a fixed zone must load.
    let always_research = match resolve_turn_mode(&ctx.db, chat_id, ov).await? {
        TurnMode::Zone(z) => crate::research::always(&load_zone_and_provider(&ctx.db, &z).await?.0.tool_config),
        TurnMode::Simple | TurnMode::Smart => {
            let p = default_provider(&ctx.db).await?;
            simple_zone(&p)?;
            false
        }
    };

    let mut parts = parts;
    // `/research` (or a zone that always researches) arms a run before the
    // message is saved, so the word never reaches the model.
    if let Some(InputPart::Text { text }) = parts.iter_mut().find(|p| matches!(p, InputPart::Text { .. })) {
        if let Some(run) = crate::research::arm(&ctx.db, chat_id, text, always_research).await? {
            sink.emit(chat_id, StreamPayload::Research { run: &run });
        }
    }

    // Sub-agents only when asked (0.24): `/agents` (taken out of the message,
    // like `/research`), words that ask for agents, or a `/skill` that uses
    // them bring the agent tools back for this turn. Words count only from a
    // person, not from a leader briefing its sub-agent.
    let mut agents_asked = false;
    for p in parts.iter_mut() {
        match p {
            InputPart::Text { text } => {
                // `/agents compete <task>` (0.23.3) arms a run: asking for agents, and more.
                if crate::compete::run::take_command(text) {
                    let run = crate::compete::run::arm(&ctx.db, chat_id, text).await?;
                    crate::compete::run::announce(sink.app(), &run);
                    agents_asked = true;
                }
                agents_asked |= crate::agent_gate::take_command(text)
                    || (!ov.agent_driven && crate::agent_gate::reads_as_request(text));
            }
            InputPart::HiddenText { text } => agents_asked |= crate::agent_gate::skill_uses_agents(text),
            _ => {}
        }
    }
    // Read before this message is saved, while the one it continues is the latest.
    if ov.continues {
        agents_asked |= crate::agent_gate::latest_asked(&ctx.db, chat_id).await;
    }
    // Team research (0.23.3) starts sub-agents, so choosing it is asking.
    agents_asked |= crate::research::armed_team(&ctx.db, chat_id).await;
    // So is a compete run armed from the window or the API (0.23.3).
    agents_asked |= crate::compete::run::open(&ctx.db, chat_id).await.is_some_and(|r| r.status == "armed");
    // Kept on the message, so a regenerate or resume asks again (the loop
    // reads it: `agent_gate::ask_from_message`).

    // "Looks good, go ahead" in reply to a waiting plan approves it (0.22.1),
    // before the message is saved, so this very turn runs the plan.
    // Neither is a guest's to do.
    if ov.guest.is_none() {
        if let Some(note) = approve_plan_from_reply(&ctx.db, chat_id, &parts).await {
            parts.push(InputPart::HiddenText { text: note });
        }
        // "B" in reply to a Teach next check question answers it, as a click
        // would; the message still goes to the model.
        answer_check_from_reply(&ctx.db, sink, chat_id, &parts).await;
    }

    // Convert input parts to ContentParts and save user message
    let content_parts: Vec<ContentPart> = parts
        .into_iter()
        .map(|p| match p {
            InputPart::Text { text } => ContentPart::Text { text },
            InputPart::Image { data_url } => ContentPart::ImageUrl {
                image_url: ImageUrl { url: data_url, detail: None },
            },
            InputPart::HiddenText { text } => ContentPart::HiddenText { text },
            InputPart::HiddenImage { data_url } => ContentPart::HiddenImage {
                image_url: ImageUrl { url: data_url, detail: None },
            },
            InputPart::Audio { data, format } => ContentPart::InputAudio {
                input_audio: crate::llm::types::InputAudio { data, format },
            },
            InputPart::Video { data_url } => ContentPart::VideoUrl {
                video_url: crate::llm::types::VideoUrl { url: data_url },
            },
        })
        .collect();
    let content_json = serde_json::to_string(&content_parts)?;

    let user_msg_id = new_id();
    let user_now = now_ts();
    // Only now, with nothing left that can refuse the message: one that isn't sent changes nothing.
    crate::triggers::restart::begin_turn(&ctx.db, chat_id, ov, shown).await?;
    let (user_msg, removed) = save_sent(&ctx.db, chat_id, ov, &user_msg_id, user_now, &content_json, agents_asked).await?;
    // A message in an archived chat brings it back. A sub-agent's own chat is left to the chat it works for.
    // `autonomous` marks what a schedule, automation or goal sends; `continues` the app's own carry-on after a limit.
    let by_a_person = !ov.autonomous && !ov.continues && ov.guest.is_none();
    // It is saved: an error from here on would send it again (`from_queue`, the composer's draft).
    if !ov.agent_driven && crate::archive::posted(&ctx.db, chat_id, by_a_person).await.unwrap_or(false) {
        let _ = sink.app().emit("chats-changed", serde_json::json!({}));
    }
    if let Some((from, ids)) = removed {
        crate::commands::chats::note_removed(&ctx.db, chat_id, from, ids.len()).await;
        sink.emit(chat_id, StreamPayload::AnswerRemoved { ids });
    }

    sink.emit(chat_id, StreamPayload::UserMessageSaved { message: &user_msg });
    if ov.limit_attempt > 0 {
        crate::limit_resume::changed(sink.app(), chat_id);
    }

    run_turn(ctx, sink, chat_id, ov, cancel).await;
    Ok(())
}

/// A usage-limit continue ends its wait here. Remember a sent message by its sender's id. A phone offers one it holds for 30 days (`unsentStore.ts`).
async fn note_sent(db: &mut sqlx::SqliteConnection, chat_id: &str, ov: &TurnOverride) -> AppResult<()> {
    if ov.limit_attempt > 0 {
        crate::limit_resume::sent(db, chat_id).await?;
    }
    let Some(id) = &ov.client_id else { return Ok(()) };
    sqlx::query("DELETE FROM sent_ids WHERE sent_at < ?1").bind(now_ts() - 40 * 24 * 3600_000).execute(&mut *db).await?;
    sqlx::query("INSERT OR IGNORE INTO sent_ids (chat_id, client_id, sent_at) VALUES (?1, ?2, ?3)").bind(chat_id).bind(id).bind(now_ts()).execute(&mut *db).await?;
    Ok(())
}

/// Was a message with this id saved in (or queued for) this chat before?
pub async fn sent_before(db: &SqlitePool, chat_id: &str, client_id: &str) -> AppResult<bool> {
    let found = sqlx::query_scalar::<_, i64>("SELECT 1 FROM sent_ids WHERE chat_id = ?1 AND client_id = ?2").bind(chat_id).bind(client_id);
    Ok(found.fetch_optional(db).await?.is_some())
}

/// Save a sent message and, for an edit sent again, delete what it replaces: all of it or nothing, so an error here always
/// means nothing was sent. The write lock is taken before the first read; another chat answering would refuse it after.
/// Returns it as saved, and what was deleted: from when, and which messages.
async fn save_sent(
    db: &SqlitePool,
    chat_id: &str,
    ov: &TurnOverride,
    id: &str,
    now: i64,
    content: &str,
    agents_asked: bool,
) -> AppResult<(Message, Option<(i64, Vec<String>)>)> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let removed = match &ov.replaces {
        Some(id) => Some(crate::commands::chats::remove_from(&mut tx, chat_id, id).await?),
        None => None,
    };
    let at = message_time(&mut *tx, chat_id, now).await?;
    sqlx::query(
        "INSERT INTO messages (id, chat_id, role, content, tool_calls, tool_call_id, reasoning, created_at, agents_asked, author, author_id, author_icon)
         VALUES (?1, ?2, 'user', ?3, NULL, NULL, NULL, ?4, ?5, ?6, ?7, ?8)",
    )
    .bind(id)
    .bind(chat_id)
    .bind(content)
    .bind(at)
    .bind(agents_asked)
    .bind(ov.guest.as_ref().map(|g| g.name.as_str()))
    .bind(ov.guest.as_ref().map(|g| g.id.as_str()))
    .bind(ov.guest.as_ref().and_then(|g| g.icon.as_deref()))
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE chats SET updated_at = ?1 WHERE id = ?2").bind(now).bind(chat_id).execute(&mut *tx).await?;
    note_sent(&mut tx, chat_id, ov).await?;
    // A queued message leaves the queue's table only here: a quit before this brings it back, one after finds it in the chat.
    for p in &ov.from_queue {
        sqlx::query("DELETE FROM pending_messages WHERE id = ?1").bind(&p.id).execute(&mut *tx).await?;
    }
    let saved = sqlx::query_as::<_, Message>(&format!("SELECT {MSG_COLS} FROM messages WHERE id = ?1")).bind(id).fetch_one(&mut *tx).await?;
    tx.commit().await?;
    Ok((saved, removed))
}

/// Approve the chat's waiting plan when the user's reply reads as approving it
/// (`plans::reads_as_approval`), and say so to the model. Text only: a reply
/// carrying an attachment is showing the model something, not saying yes. Off
/// with the `planApproveByMessage` setting.
async fn approve_plan_from_reply(db: &SqlitePool, chat_id: &str, parts: &[InputPart]) -> Option<String> {
    let mut text = String::new();
    for p in parts {
        match p {
            InputPart::Text { text: t } => text.push_str(t),
            InputPart::HiddenText { .. } => {}
            _ => return None,
        }
    }
    let whole = crate::plans::reads_as_approval(&text);
    // Before any query: most messages are neither.
    if !whole && crate::plans::steps_from_reply(&text, 99).is_none() {
        return None;
    }
    if !app_flag(db, "planApproveByMessage", true).await {
        return None;
    }
    let plan = crate::plans::pending_draft(db, chat_id).await?;
    // "only do steps 1 and 2" (BU 1): those steps approved, the rest marked skipped, no second round.
    let mut steps = plan.parsed_steps();
    let keep = if whole { None } else { Some(crate::plans::steps_from_reply(&text, steps.len())?) };
    if let Some(keep) = &keep {
        for (i, s) in steps.iter_mut().enumerate() {
            // "skip step 3" says nothing of a step the user had skipped already: it stays so.
            s.status = if keep.0.contains(&i) && !(keep.1 && s.status == "skipped") { "pending" } else { "skipped" }.into();
        }
    }
    let plan = crate::plans::approve(db, &plan.id, keep.as_ref().map(|_| steps.as_slice()), plan.edited_by_user).await.ok()?;
    let _ = sqlx::query("UPDATE plans SET approved_via = 'message' WHERE id = ?1")
        .bind(&plan.id)
        .execute(db)
        .await;
    crate::events::record(
        db,
        chat_id,
        None,
        plan.zone_id.as_deref(),
        "plan_approved",
        format!("You approved “{}” in your message{}", plan.title, crate::plans::skipped_note(&plan)),
        Some(plan.to_json()),
    )
    .await;
    Some(match keep {
        None => "[MultiZone] The user approved the plan with this message — carry out the plan.".into(),
        Some(_) => {
            let n: Vec<String> = steps.iter().enumerate().filter(|(_, s)| s.status == "pending").map(|(i, _)| (i + 1).to_string()).collect();
            format!(
                "[MultiZone] The user approved only step{} {} of the plan with this message; the other steps are \
                 marked skipped. Carry out those steps and nothing else.",
                if n.len() == 1 { "" } else { "s" },
                n.join(", ")
            )
        }
    })
}

async fn answer_check_from_reply(db: &SqlitePool, sink: &StreamSink, chat_id: &str, parts: &[InputPart]) {
    let [InputPart::Text { text }] = parts else { return };
    let Some(chosen) = crate::study::reads_as_letter_answer(text) else { return };
    let Some((question_id, options)) = crate::study::pending_check(db, chat_id).await else { return };
    if (chosen as usize) < options && crate::study::answer_question(db, &question_id, chosen).await.is_ok() {
        let _ = sink.app().emit("study-changed", serde_json::json!({ "chatId": chat_id }));
    }
}

/// Load a zone and its provider by zone id. Shared by the agentic loop (initial
/// load + reload after a mid-turn zone switch).
pub(crate) async fn load_zone_and_provider(
    db: &SqlitePool,
    zone_id: &str,
) -> AppResult<(Zone, Provider)> {
    let zone = sqlx::query_as::<_, Zone>(&format!(
        "SELECT {ZONE_COLS} FROM zones WHERE id = ?1"
    ))
    .bind(zone_id)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| AppError::NotFound(format!("zone {zone_id}")))?;
    resolve_zone_model(db, zone).await
}

/// A perspective's or a consult's zone (one answering `ask_zone`): loaded
/// live, then given the chat's snapshot of it like the chat's own zone (0.23.3).
pub(crate) async fn participant_zone(db: &SqlitePool, chat_id: &str, zone_id: &str) -> AppResult<(Zone, Provider)> {
    let (mut zone, provider) = load_zone_and_provider(db, zone_id).await?;
    crate::zone_snapshot::apply(db, chat_id, &mut zone, true).await;
    Ok((zone, provider))
}

/// The zone answering in this chat as its turn has it: the chat's own, or another (`zone`) beside it or picked for the message.
pub(crate) async fn answering_zone(db: &SqlitePool, chat_id: &str, zone: Option<&str>) -> AppResult<(Zone, Provider)> {
    if zone == Some(SIMPLE_ZONE_ID) {
        return base_zone_and_provider(db).await;
    }
    let other: Option<String> = sqlx::query_scalar("SELECT id FROM zones WHERE id = ?1 AND id IS NOT (SELECT zone_id FROM chats WHERE id = ?2)")
        .bind(zone)
        .bind(chat_id)
        .fetch_optional(db)
        .await?;
    match other {
        Some(z) => participant_zone(db, chat_id, &z).await,
        None => effective_zone_and_provider(db, chat_id).await,
    }
}

/// Fill in what a zone leaves to the chat (0.20.0). A zone is a role first:
/// with no provider it runs on the base zone's provider and model (else the
/// first provider's default), so adding a provider needs no new zones. A zone
/// that names a provider but no model runs that provider's default model.
async fn resolve_zone_model(db: &SqlitePool, mut zone: Zone) -> AppResult<(Zone, Provider)> {
    let provider = match zone.provider_id.clone().filter(|p| !p.trim().is_empty()) {
        Some(pid) => sqlx::query_as::<_, Provider>(
            "SELECT id, name, base_url, api_key, default_model, created_at, max_parallel FROM providers WHERE id = ?1",
        )
        .bind(&pid)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("provider {pid}")))?,
        None => {
            let (provider, model) = inherited_provider_and_model(db, &zone.id).await?;
            zone.model = model;
            provider
        }
    };
    if zone.model.trim().is_empty() {
        zone.model = provider
            .default_model
            .clone()
            .filter(|m| !m.trim().is_empty())
            .ok_or_else(|| {
                AppError::Invalid(format!("zone {} has no model and its provider no default model", zone.name))
            })?;
    }
    zone.provider_id = Some(provider.id.clone());
    Ok((zone, provider))
}

/// The provider and model an inheriting zone runs on: the base zone's, when the
/// base zone pins a provider (and is not the zone asking), else the first
/// provider with its default model. The model may be empty; the caller fills it.
async fn inherited_provider_and_model(db: &SqlitePool, asking_zone: &str) -> AppResult<(Provider, String)> {
    if let Some(bid) = base_zone_id(db).await.filter(|b| b != asking_zone) {
        let pinned: Option<(Option<String>, String)> =
            sqlx::query_as("SELECT provider_id, model FROM zones WHERE id = ?1")
                .bind(&bid)
                .fetch_optional(db)
                .await?;
        if let Some((Some(pid), model)) = pinned {
            let provider = sqlx::query_as::<_, Provider>(
                "SELECT id, name, base_url, api_key, default_model, created_at, max_parallel FROM providers WHERE id = ?1",
            )
            .bind(&pid)
            .fetch_optional(db)
            .await?;
            if let Some(p) = provider {
                return Ok((p, model));
            }
        }
    }
    Ok((default_provider(db).await?, String::new()))
}

/// Synthetic zone id used for "quick"/simple chats that aren't bound to a zone.
pub const SIMPLE_ZONE_ID: &str = "__simple__";
/// Sentinel zone id meaning "Smart chat" — route to a zone per turn.
pub const SMART_ZONE_ID: &str = "__smart__";

/// Read the `baseZoneId` from app_settings, if one has been configured.
async fn base_zone_id(db: &SqlitePool) -> Option<String> {
    sqlx::query_scalar::<_, Option<String>>(
        "SELECT value FROM settings WHERE key = 'app_settings'",
    )
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
    .flatten()
    .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
    .and_then(|v| {
        v.get("baseZoneId")
            .and_then(|d| d.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(String::from)
    })
}

/// Resolve the provider used for simple (no-zone) chats when no base zone is
/// configured: the oldest provider.
///
/// This used to consult a separate `defaultProviderId` app setting, which sat
/// alongside the base zone answering the same question ("what runs a Quick
/// chat?") one rung lower. The base zone is now the single answer, and this is
/// only the floor under it (0.9.9).
async fn default_provider(db: &SqlitePool) -> AppResult<Provider> {
    sqlx::query_as::<_, Provider>(
        "SELECT id, name, base_url, api_key, default_model, created_at, max_parallel FROM providers ORDER BY created_at ASC LIMIT 1",
    )
    .fetch_optional(db)
    .await?
    .ok_or_else(|| AppError::Invalid("no provider configured for quick chat".into()))
}

/// Build the in-memory synthetic zone for a simple chat from its provider's
/// default model. No system prompt, no tools — fast, approximate answers.
fn simple_zone(provider: &Provider) -> AppResult<Zone> {
    let model = provider
        .default_model
        .clone()
        .filter(|m| !m.trim().is_empty())
        .ok_or_else(|| {
            AppError::Invalid("the quick-chat provider has no default model set".into())
        })?;
    Ok(quick_zone(provider, model))
}

/// Quick chat's role on this model: no prompt, and the safe tools.
pub(crate) fn quick_zone(provider: &Provider, model: String) -> Zone {
    Zone {
        id: SIMPLE_ZONE_ID.to_string(),
        name: "Quick chat".to_string(),
        provider_id: Some(provider.id.clone()),
        model,
        system_prompt: None,
        temperature: Some(0.7),
        max_tokens: None,
        top_p: None,
        // Quick chat gets every safe tool by default (date/time, ask-user,
        // tagging, graphs/diagrams) so the default model is useful immediately.
        tools_enabled: serde_json::to_string(&tools::safe_tool_ids())
            .unwrap_or_else(|_| "[]".to_string()),
        tool_config: "{}".to_string(),
        thinking_enabled: true,
        thinking_effort: "medium".to_string(),
        include_thinking_in_context: false,
        icon: None,
        accent_color: None,
        is_leader: false,
        // Nothing to fall back to: quick chat *is* the fallback — one provider,
        // its own default model, chosen in settings.
        fallback_zone_id: None,
        // No overrides: quick chat answers under the global approval policy.
        approvals: None,
        library_entry_id: None,
        chat_id: None,
        created_at: 0,
        updated_at: 0,
    }
}

/// Resolve a chat's effective zone + provider. When the chat has a zone bound,
/// that zone is loaded as usual. When it doesn't (simple/quick chat), a
/// synthetic zone is built from the default provider's default model.
pub async fn effective_zone_and_provider(
    db: &SqlitePool,
    chat_id: &str,
) -> AppResult<(Zone, Provider)> {
    let zone_id: Option<String> = sqlx::query_scalar::<_, Option<String>>(
        "SELECT zone_id FROM chats WHERE id = ?1",
    )
    .bind(chat_id)
    .fetch_optional(db)
    .await?
    .flatten();

    let (mut zone, provider) = match zone_id {
        Some(zid) => load_zone_and_provider(db, &zid).await?,
        None => match base_zone_id(db).await {
            Some(zid) => match load_zone_and_provider(db, &zid).await {
                Ok(zp) => zp,
                Err(_) => {
                    let p = default_provider(db).await?;
                    (simple_zone(&p)?, p)
                }
            },
            None => {
                let p = default_provider(db).await?;
                (simple_zone(&p)?, p)
            }
        },
    };
    // An existing snapshot applies; only a turn takes one.
    crate::zone_snapshot::apply(db, chat_id, &mut zone, false).await;
    let provider = spec_provider(db, crate::tools::subchat::apply_agent_spec(db, chat_id, &mut zone).await, provider).await?;
    Ok((zone, provider))
}

/// The provider a one-off agent's spec names, when it names another one.
async fn spec_provider(db: &SqlitePool, spec: Option<String>, provider: Provider) -> AppResult<Provider> {
    match spec {
        Some(pid) if pid != provider.id => sqlx::query_as::<_, Provider>(
            "SELECT id, name, base_url, api_key, default_model, created_at, max_parallel FROM providers WHERE id = ?1",
        )
        .bind(&pid)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("provider {pid}"))),
        _ => Ok(provider),
    }
}

/// The zone and provider a chat with no zone would use: the base zone if one
/// is configured, else the default provider's model with no prompt or tools.
/// For one-off requests that belong to no chat (drawing a project's icon from
/// its settings).
pub async fn base_zone_and_provider(db: &SqlitePool) -> AppResult<(Zone, Provider)> {
    if let Some(zid) = base_zone_id(db).await {
        if let Ok(zp) = load_zone_and_provider(db, &zid).await {
            return Ok(zp);
        }
    }
    let provider = default_provider(db).await?;
    let zone = simple_zone(&provider)?;
    Ok((zone, provider))
}

/// How a single turn picks its zone.
#[derive(Clone)]
enum TurnMode {
    /// A specific zone id.
    Zone(String),
    /// Quick chat — synthetic zone from the default provider's model.
    Simple,
    /// Smart chat — a router model picks the zone for this turn.
    Smart,
}

/// Decide the turn's mode from any one-shot override, falling back to the
/// chat's stored state (smart flag → zone → quick).
async fn resolve_turn_mode(
    db: &SqlitePool,
    chat_id: &str,
    ov: &TurnOverride,
) -> AppResult<TurnMode> {
    match ov.zone_id.as_deref() {
        Some(SMART_ZONE_ID) => Ok(TurnMode::Smart),
        Some(SIMPLE_ZONE_ID) => Ok(TurnMode::Simple),
        Some(z) => Ok(TurnMode::Zone(z.to_string())),
        None => {
            let row: Option<(Option<String>, bool)> = sqlx::query_as(
                "SELECT zone_id, smart_routing FROM chats WHERE id = ?1",
            )
            .bind(chat_id)
            .fetch_optional(db)
            .await?;
            Ok(match row {
                Some((_, true)) => TurnMode::Smart,
                Some((Some(z), false)) => TurnMode::Zone(z),
                _ => TurnMode::Simple,
            })
        }
    }
}

/// Materialise a turn mode into a concrete zone + provider, applying any model
/// override. Smart mode runs the router; if it can't pick (no zones, no router
/// model, or the pick fails to load) it falls back to a Quick/simple zone.
async fn zone_for_mode(
    db: &SqlitePool,
    http: &reqwest::Client,
    chat_id: &str,
    mode: &TurnMode,
    model_override: Option<&str>,
) -> AppResult<(Zone, Provider)> {
    let (mut zone, provider) = match mode {
        TurnMode::Zone(z) => load_zone_and_provider(db, z).await?,
        TurnMode::Simple => {
            // Try the configured base zone first; fall back to the legacy
            // default-provider + synthetic zone when none is set.
            if let Some(zid) = base_zone_id(db).await {
                if let Ok(zp) = load_zone_and_provider(db, &zid).await {
                    zp
                } else {
                    let p = default_provider(db).await?;
                    (simple_zone(&p)?, p)
                }
            } else {
                let p = default_provider(db).await?;
                (simple_zone(&p)?, p)
            }
        }
        TurnMode::Smart => match route_zone_id(db, http, chat_id).await.ok().flatten() {
            Some(zid) => match load_zone_and_provider(db, &zid).await {
                Ok(zp) => zp,
                Err(_) => {
                    let p = default_provider(db).await?;
                    (simple_zone(&p)?, p)
                }
            },
            None => {
                let p = default_provider(db).await?;
                (simple_zone(&p)?, p)
            }
        },
    };
    // The chat's snapshot of the zone (0.23.3), then a one-off sub-agent's
    // spec (0.20.0), which rides on its chat, not its zone, and lays over last.
    crate::zone_snapshot::apply(db, chat_id, &mut zone, true).await;
    let provider = spec_provider(db, crate::tools::subchat::apply_agent_spec(db, chat_id, &mut zone).await, provider).await?;
    if let Some(m) = model_override {
        zone.model = m.to_string();
    }
    Ok((zone, provider))
}

/// Smart-chat router: ask the default model to pick the best zone for the
/// latest user message. Returns the chosen zone id, or `None` to fall back.
async fn route_zone_id(
    db: &SqlitePool,
    http: &reqwest::Client,
    chat_id: &str,
) -> AppResult<Option<String>> {
    let zones = sqlx::query_as::<_, Zone>(&format!("SELECT {ZONE_COLS} FROM zones WHERE chat_id IS NULL ORDER BY name"))
        .fetch_all(db)
        .await?;
    if zones.is_empty() {
        return Ok(None);
    }

    let provider = default_provider(db).await?;
    let model = match provider.default_model.clone().filter(|m| !m.trim().is_empty()) {
        Some(m) => m,
        None => return Ok(None),
    };

    // Latest user message text drives the routing decision.
    let user_text = sqlx::query_scalar::<_, String>(
        "SELECT content FROM messages WHERE chat_id = ?1 AND role = 'user' ORDER BY created_at DESC LIMIT 1",
    )
    .bind(chat_id)
    .fetch_optional(db)
    .await?
    .map(|c| extract_text_parts(&c))
    .unwrap_or_default();
    if user_text.trim().is_empty() {
        return Ok(None);
    }

    let mut list = String::new();
    for (i, z) in zones.iter().enumerate() {
        let blurb = z
            .system_prompt
            .as_deref()
            .map(first_line)
            .filter(|s| !s.is_empty())
            .unwrap_or("general assistant");
        list.push_str(&format!("{}. {} — {}\n", i + 1, z.name, blurb));
    }

    let prompt = format!(
        "You are a router that picks the single best assistant to handle a user's message. \
         The available assistants are:\n\n{list}\nUser message:\n\"\"\"\n{user}\n\"\"\"\n\n\
         Reply with ONLY the number of the best assistant — nothing else.",
        list = list,
        user = user_text.trim(),
    );

    let req = ChatRequest {
        model: crate::llm::cli::side_model(&provider.base_url, &model),
        messages: vec![ChatMessage {
            role: "user".into(),
            content: Some(MessageContent::Text(prompt)),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            reasoning_content: None,
        }],
        temperature: Some(0.0),
        max_tokens: Some(2048),
        top_p: None,
        tools: None,
        tool_choice: None,
        reasoning_effort: None,
        chat_template_kwargs: None,
        thinking_extra: Default::default(),
        thinking_ask: None,
        stream_options: None,
        stream: false,
    };

    // Routing is a real request against a real model, once per turn. Booking it
    // here is the difference between a spend figure that matches the provider's
    // dashboard and one that quietly runs under it.
    let measure = {
        let cpt = crate::llm::tokens::chars_per_token(db, &req.model).await;
        crate::llm::tokens::measure_request(&req, cpt)
    };

    crate::remote::share::refuse_cli(db, chat_id, &provider.base_url).await?;
    let client =
        LlmClient::new(http, &provider.base_url, crate::remote::share::key_for(chat_id, &provider)?.as_deref()).for_chat(chat_id);
    let resp = client.chat_completion(&req).await?;
    crate::llm::tokens::record_request(db, chat_id, &provider.id, &req.model, &measure, resp.usage.as_ref()).await;
    let raw = resp
        .choices
        .first()
        .and_then(|c| match &c.message.content {
            Some(MessageContent::Text(s)) => Some(s.clone()),
            Some(MessageContent::Parts(parts)) => Some(
                parts
                    .iter()
                    .filter_map(|p| match p {
                        ContentPart::Text { text } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            None => None,
        })
        .unwrap_or_default();
    let answer = crate::llm::thinking::strip_thinking_of_reply(&raw);

    // Prefer the first number in the reply (1-based index into `zones`).
    if let Some(idx) = first_number(&answer) {
        if idx >= 1 && idx <= zones.len() {
            return Ok(Some(zones[idx - 1].id.clone()));
        }
    }
    // Fall back to a case-insensitive name match.
    let lower = answer.to_lowercase();
    if let Some(z) = zones.iter().find(|z| lower.contains(&z.name.to_lowercase())) {
        return Ok(Some(z.id.clone()));
    }
    Ok(None)
}

/// First line of a string, trimmed.
fn first_line(s: &str) -> &str {
    s.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("")
}

/// First base-10 integer appearing in `s`, if any.
fn first_number(s: &str) -> Option<usize> {
    let mut digits = String::new();
    for ch in s.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
        } else if !digits.is_empty() {
            break;
        }
    }
    digits.parse().ok()
}

/// The text of a chat's latest user message — what memory recall ranks
/// against outside a turn (the meter, the recall route).
pub(crate) async fn latest_user_text(db: &SqlitePool, chat_id: &str) -> String {
    sqlx::query_scalar::<_, String>(
        "SELECT content FROM messages WHERE chat_id = ?1 AND role = 'user' ORDER BY created_at DESC LIMIT 1",
    )
    .bind(chat_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
    .map(|c| extract_text_parts(&c))
    .unwrap_or_default()
}

/// Join the text parts of a stored message's content JSON.
pub(crate) fn extract_text_parts(content_json: &str) -> String {
    let parts: Vec<ContentPart> = serde_json::from_str(content_json).unwrap_or_default();
    parts
        .iter()
        .filter_map(|p| match p {
            ContentPart::Text { text } | ContentPart::HiddenText { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Drives a full turn: the primary zone plus any perspective zones. In
/// `parallel` mode they all stream concurrently as equal participants; in
/// `sequential` mode the primary runs first, then each perspective in turn.
/// Every participant shares the one cancel flag, so cancelling stops them all.
async fn run_turn(
    ctx: &EngineCtx,
    sink: &StreamSink,
    chat_id: &str,
    ov: &TurnOverride,
    cancel: Arc<AtomicBool>,
) {
    note_watched(&ctx.db, chat_id, ov).await;
    run_turn_inner(ctx, sink, chat_id, ov, cancel).await;
    // After the turn (primary + any perspectives have all completed), refresh
    // the on-disk markdown mirror if the user has it enabled (0.7.2).
    crate::commands::mirror::mirror_chat_best_effort(&ctx.db, chat_id).await;
}

async fn run_turn_inner(
    ctx: &EngineCtx,
    sink: &StreamSink,
    chat_id: &str,
    ov: &TurnOverride,
    cancel: Arc<AtomicBool>,
) {
    let persp_ids: Vec<String> =
        sqlx::query_scalar("SELECT zone_id FROM chat_zones WHERE chat_id = ?1 ORDER BY rowid")
            .bind(chat_id)
            .fetch_all(&ctx.db)
            .await
            .unwrap_or_default();

    // No perspective zones → ordinary single-zone turn.
    if persp_ids.is_empty() {
        if let Err(e) = run_agentic_loop(ctx, sink, chat_id, ov, cancel).await {
            note_failed(chat_id, &e);
            sink.emit(chat_id, StreamPayload::Error { message: e.to_string() });
        }
        return;
    }

    let mode = resolve_perspective_mode(&ctx.db, chat_id).await;

    if mode == "parallel" {
        // Primary + every perspective stream at once. They're all blind to the
        // current round's sibling answers (history is snapshotted before any of
        // this round's assistant turns are saved).
        let mut handles = Vec::new();
        {
            let ctx = ctx.clone();
            let sink = sink.clone();
            let chat_id = chat_id.to_string();
            let ov = ov.clone();
            let cancel = cancel.clone();
            // `carry`: the turn's tools check locks as whoever started it.
            handles.push(tokio::spawn(crate::chat_lock::carry(async move {
                if let Err(e) = run_agentic_loop(&ctx, &sink, &chat_id, &ov, cancel).await {
                    note_failed(&chat_id, &e);
                    sink.emit(&chat_id, StreamPayload::Error { message: e.to_string() });
                }
            })));
        }
        for zone_id in persp_ids {
            let ctx = ctx.clone();
            let sink = sink.clone();
            let chat_id = chat_id.to_string();
            let cancel = cancel.clone();
            handles.push(tokio::spawn(crate::chat_lock::carry(async move {
                if let Err(e) = run_perspective(&ctx, &sink, &chat_id, &zone_id, None, cancel).await {
                    tracing::warn!("perspective zone {zone_id} error: {e}");
                    sink.emit_persp(
                        &chat_id,
                        &zone_id,
                        StreamPayload::Error { message: e.to_string() },
                    );
                }
            })));
        }
        for h in handles {
            let _ = h.await;
        }
    } else {
        // Sequential: primary first, then one perspective at a time (gentler on
        // local model VRAM). Each still only sees prior rounds.
        if let Err(e) = run_agentic_loop(ctx, sink, chat_id, ov, cancel.clone()).await {
            note_failed(chat_id, &e);
            sink.emit(chat_id, StreamPayload::Error { message: e.to_string() });
        }
        for zone_id in persp_ids {
            if cancel.load(Ordering::Relaxed) {
                match keep_unsaid(&ctx.db, chat_id, &zone_id).await {
                    Ok(Some(saved)) => {
                        crate::events::record(&ctx.db, chat_id, None, Some(&zone_id), "cancelled", "You stopped the turn", crate::events::stopped_at(&ctx.db, chat_id).await).await;
                        sink.emit_persp(chat_id, &zone_id, StreamPayload::AssistantSaved { message: &saved });
                    }
                    Ok(None) => {}
                    Err(e) => tracing::warn!("the answer {zone_id} never started was not marked as stopped: {e}"),
                }
                sink.emit_persp(chat_id, &zone_id, StreamPayload::Cancelled);
                continue;
            }
            if let Err(e) = run_perspective(ctx, sink, chat_id, &zone_id, None, cancel.clone()).await {
                tracing::warn!("perspective zone {zone_id} error: {e}");
                sink.emit_persp(
                    chat_id,
                    &zone_id,
                    StreamPayload::Error { message: e.to_string() },
                );
            }
        }
    }
}

/// Stop came before this zone's first word, or while it waited its turn: an empty answer, which with the log's "stopped"
/// after it has its column say so and be asked again. No history sends an empty answer to a model. None when the zone has
/// said something to the latest question.
async fn keep_unsaid(db: &SqlitePool, chat_id: &str, zone_id: &str) -> AppResult<Option<Message>> {
    let id = new_id();
    sqlx::query(
        "INSERT INTO messages (id, chat_id, role, content, zone_id, created_at)
         SELECT ?1, ?2, 'assistant', '[]', ?3, ?4 WHERE NOT EXISTS (
             SELECT 1 FROM messages WHERE chat_id = ?2 AND role = 'assistant' AND zone_id = ?3 AND consult_id IS NULL
                AND created_at >= COALESCE((SELECT MAX(created_at) FROM messages WHERE chat_id = ?2 AND role = 'user'), 0))",
    )
    .bind(&id)
    .bind(chat_id)
    .bind(zone_id)
    .bind(message_time(db, chat_id, now_ts()).await?)
    .execute(db)
    .await?;
    Ok(sqlx::query_as::<_, Message>(&format!("SELECT {MSG_COLS} FROM messages WHERE id = ?1")).bind(&id).fetch_optional(db).await?)
}

/// The chats whose latest turn nobody watches: an automation's, a goal's, a scheduled one, and what those start. Not the
/// sandbox's `unattended`, which follows a setting. In memory: a run picked up after a restart says it again.
static NOBODY: std::sync::Mutex<Option<std::collections::HashSet<String>>> = std::sync::Mutex::new(None);

fn nobody_watches(chat_id: &str) -> bool {
    NOBODY.lock().is_ok_and(|n| n.as_ref().is_some_and(|n| n.contains(chat_id)))
}

/// Before a turn. A sub-agent follows the chat that started it; a continue after a usage limit, the turn it carries on.
async fn note_watched(db: &SqlitePool, chat_id: &str, ov: &TurnOverride) {
    let nobody = ov.autonomous
        || (ov.continues && nobody_watches(chat_id))
        || (ov.agent_driven && {
            let parent: Option<Option<String>> = sqlx::query_scalar("SELECT parent_chat_id FROM chats WHERE id = ?1").bind(chat_id).fetch_optional(db).await.unwrap_or_default();
            parent.flatten().is_some_and(|p| nobody_watches(&p))
        });
    if let Ok(mut n) = NOBODY.lock() {
        let n = n.get_or_insert_with(Default::default);
        if nobody {
            n.insert(chat_id.to_string());
        } else {
            n.remove(chat_id);
        }
    }
}

/// Distinguishes a participant in a turn: the primary zone or a perspective.
struct TurnParticipant {
    zone: Zone,
    provider: Provider,
    /// `None` = primary turn (events on the main channel; assistant messages
    /// stored with `active_zone_id`, `zone_id` NULL). `Some(id)` = perspective
    /// turn (events on the per-zone channel; messages stored with `zone_id`).
    persp_zone_id: Option<String>,
    /// Honour a mid-turn `change_zone` switch (primary, zone mode, no override).
    allow_zone_switch: bool,
    /// Carried from [`TurnOverride::agent_driven`]: whether a leader drove this
    /// turn rather than a person. Decides whether `ask_user` survives in a
    /// subchat — see the strip site below.
    agent_driven: bool,
    /// Carried from [`TurnOverride::unattended`].
    unattended: bool,
    /// The run's side of the shell sandbox decision.
    sandbox: crate::sandbox::Run,
    /// Another zone's `ask_zone` question, when this participant is answering
    /// one in its own lane. Appended to the request, never stored.
    consult_note: Option<String>,
    /// Carried from [`TurnOverride::journal`] and [`TurnOverride::replay`].
    journal: Option<String>,
    replay: bool,
    handed: bool,
    /// Kept up to date for whoever started the turn: a usage limit is put down to these.
    on: Arc<std::sync::Mutex<Answering>>,
}

/// Who a turn is with, by zone id and provider address.
#[derive(Clone, Default)]
struct Answering {
    /// The chat's zone, which `change_zone` moves.
    chats: (String, String),
    /// The one answering: that zone, or its fallback.
    now: (String, String),
}

/// Primary-zone wrapper: resolves the turn's mode (override → chat state →
/// smart/simple/zone), emits routing events, then runs the shared loop.
async fn run_agentic_loop(
    ctx: &EngineCtx,
    sink: &StreamSink,
    chat_id: &str,
    ov: &TurnOverride,
    cancel: Arc<AtomicBool>,
) -> AppResult<()> {
    // The message this turn answers asked for agents: every way in (send,
    // regenerate, resume) passes here, so the ask is read once, from it.
    let _agents_asked = crate::agent_gate::ask_from_message(&ctx.db, chat_id).await;
    // Resolve the turn's mode (override → chat state) and materialise its zone.
    // Smart mode routes here via the default model.
    let mode = resolve_turn_mode(&ctx.db, chat_id, ov).await?;
    let is_zone_mode = matches!(mode, TurnMode::Zone(_));
    let is_smart = matches!(mode, TurnMode::Smart);
    if is_smart {
        sink.emit(chat_id, StreamPayload::RoutingStarted);
    }
    // Smart routing is a model call of its own, so it is as stoppable as the
    // turn it precedes.
    let routed = tokio::select! {
        r = zone_for_mode(&ctx.db, &ctx.http, chat_id, &mode, ov.model.as_deref()) => Some(r),
        _ = crate::llm::streaming::until_cancelled(&cancel) => None,
    };
    let Some(routed) = routed else {
        sink.emit(chat_id, StreamPayload::Cancelled);
        return Ok(());
    };
    let (zone, provider) = routed?;
    if is_smart {
        sink.emit(chat_id, StreamPayload::RoutingDone {
            zone_id: zone.id.clone(),
            zone_name: zone.name.clone(),
        });
    }
    let who = (zone.id.clone(), provider.base_url.clone());
    let on = Arc::new(std::sync::Mutex::new(Answering { chats: who.clone(), now: who }));
    let participant = TurnParticipant {
        zone,
        provider,
        persp_zone_id: None,
        allow_zone_switch: !ov.is_active() && is_zone_mode,
        agent_driven: ov.agent_driven,
        unattended: ov.unattended,
        sandbox: crate::sandbox::Run { explicit: ov.sandbox, unattended: ov.autonomous, ..Default::default() },
        consult_note: ov.note.clone(),
        journal: ov.journal.clone(),
        replay: ov.replay,
        handed: ov.handed,
        on: on.clone(),
    };
    let result = run_participant_turn(ctx, sink, chat_id, participant, cancel.clone()).await;
    // An unattended run's browser goes with it, profile and all (docs/BROWSER.md).
    if ov.autonomous {
        // It may take ten seconds to quit, which nothing here waits for.
        let id = chat_id.to_string();
        let closing = tokio::spawn(async move { crate::browser::run_ended(&id).await });
        let _ = tokio::time::timeout(std::time::Duration::from_secs(1), closing).await;
    }
    // Refused on the plan's usage limit: wait for the reset and continue (0.23.0).
    if let Err(e) = &result {
        // A guest's turn isn't continued: that turn would be the host's own.
        if !cancel.load(Ordering::Relaxed) && ov.guest.is_none() {
            let e = e.to_string();
            let goal_turn = ov.autonomous && crate::goals::is_goal_chat(&ctx.db, chat_id).await;
            let Answering { chats, now } = on.lock().unwrap().clone();
            crate::limit_resume::on_turn_error(ctx, sink, chat_id, (&chats.0, &chats.1), (&now.0, &now.1), &e, ov.limit_attempt, goal_turn, ov.agent_driven || ov.for_lead).await;
        }
    }
    result
}

/// Appends an out-of-band instruction (step budget, stall recovery) to the
/// request being built for this step.
///
/// Sent as `user` rather than `system` on purpose. A mid-conversation system
/// message is fine on the big hosted APIs but is rejected outright by the strict
/// chat templates some local servers apply (Gemma's, notably, allows a system
/// turn only as the very first message) — and a note the model never receives is
/// worse than a slightly odd-looking role. Nothing here is persisted: these live
/// only in this turn's request body, so the stored conversation is untouched and
/// the next turn rebuilds cleanly from the database.
/// The text of the last user message in a built history — what this turn is
/// actually answering. Attachments and images are skipped; only prose can carry
/// an instruction like "plan this first".
fn last_user_text(api_messages: &[ChatMessage]) -> Option<String> {
    let msg = api_messages.iter().rev().find(|m| m.role == "user")?;
    match msg.content.as_ref()? {
        MessageContent::Text(t) => Some(t.clone()),
        MessageContent::Parts(parts) => {
            let joined = parts
                .iter()
                .filter_map(|p| match p {
                    ContentPart::Text { text } | ContentPart::HiddenText { text } => {
                        Some(text.as_str())
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
            (!joined.trim().is_empty()).then_some(joined)
        }
    }
}

/// Mark a tool result as coming from a repaired call (0.22.0). An object gets a
/// `repaired` field; text gets a first line; a content-parts array (an image)
/// is left alone — the event log still has it.
fn annotate_repair(result: String, fixes: &[String]) -> String {
    let what = fixes.join("; ");
    match serde_json::from_str::<Value>(&result) {
        Ok(Value::Object(mut o)) => {
            o.insert("repaired".into(), Value::String(format!("MultiZone fixed this call before running it: {what}")));
            Value::Object(o).to_string()
        }
        Ok(Value::Array(_)) => result,
        _ => format!("[MultiZone fixed this call before running it: {what}]\n{result}"),
    }
}

/// The note sent after a step whose tool calls failed (0.22.0): each failure,
/// short, with what the tool takes. `None` when there is nothing new to say.
/// Whether the turn's message is the user's own request for a plan. A message a
/// leader or a parent agent wrote is not the user asking, as with `/agents`.
fn user_asked_for_plan(agent_driven: bool, latest_user_text: Option<&str>) -> bool {
    !agent_driven && latest_user_text.is_some_and(crate::plans::reads_as_plan_request)
}

/// How a tool's call ended: its result, an error, or a panic.
type Outcome = Result<AppResult<String>, Box<dyn std::any::Any + Send>>;

fn outcome(name: &str, out: Outcome) -> String {
    out.unwrap_or_else(|_| Err(AppError::Other(format!("{name} failed unexpectedly (a bug in MultiZone)"))))
        .unwrap_or_else(|e| serde_json::json!({ "error": e.to_string() }).to_string())
}

/// The result of a call Stop ended while it ran, with what a shell had
/// printed by then.
fn stopped_result(output: Option<Value>) -> String {
    let mut v = serde_json::json!({
        "error": "The user pressed Stop while this call was running, so it was ended before it finished. \
                  It may have taken partial effect.",
        "error_kind": "stopped",
    });
    for (k, x) in output.as_ref().and_then(Value::as_object).into_iter().flatten() {
        v[k] = x.clone();
    }
    v.to_string()
}

/// The result of a call Stop came before: it waited for the user's answer, and never ran.
fn stopped_waiting(what: &str) -> String {
    serde_json::json!({
        "error": format!("The user pressed Stop while {what}. They did not answer it, and nothing ran."),
        "error_kind": "stopped",
        "ran": false,
    })
    .to_string()
}

/// Why a call did not run, when the reply ran out of output tokens while
/// writing it (0.23.3): "not valid JSON" alone made the model send the same
/// over-long call again, to the same cut, until the loop guard stopped it.
fn cut_off_note(finish_reason: Option<&str>, why: String) -> String {
    if finish_reason != Some("length") {
        return why;
    }
    "Your reply reached the output-token limit while writing this call's arguments, so it was cut off \
     and not run. Sending it again the same way will be cut off again: send less per call — write a \
     long file in parts (the first part with `write`, the rest appended with `edit`), or shorten it."
        .to_string()
}

/// Arguments that are not JSON are never sent back, repair on or off: a strict gateway refuses the whole request over them,
/// and every one after it. Such a call is refused, not run; one with no arguments at all runs as it did.
fn empty_unreadable(calls: &mut [ToolCall], invalid: &mut HashMap<String, String>, finish_reason: Option<&str>) {
    for tc in calls.iter_mut().filter(|tc| serde_json::from_str::<Value>(&tc.function.arguments).is_err()) {
        if !std::mem::replace(&mut tc.function.arguments, "{}".into()).trim().is_empty() {
            let why = format!("The arguments for `{}` were not valid JSON, so it was not run. Send one JSON object.", tc.function.name);
            invalid.entry(tc.id.clone()).or_insert_with(|| cut_off_note(finish_reason, why));
        }
    }
}

fn corrective_note(failures: &[&(String, String)], tools: &[Tool], shown: &mut std::collections::HashSet<String>) -> Option<String> {
    if failures.is_empty() {
        return None;
    }
    let mut lines = vec!["Your last step did not work:".to_string()];
    for (name, err) in failures {
        let text = serde_json::from_str::<Value>(err)
            .ok()
            .and_then(|v| v.get("error").and_then(Value::as_str).map(str::to_string))
            .unwrap_or_else(|| err.clone());
        lines.push(format!("- `{name}` failed: {}", crate::llm::repair::clip(text.trim(), 300)));
        // The schema line, once per tool per turn (`shown` is also what the
        // refusal's own schema and example mark), unless the error carries it.
        if shown.insert(name.clone()) {
            if let Some(t) = tools.iter().find(|t| &t.function.name == name) {
                let hint = crate::llm::repair::schema_hint(name, &t.function.parameters);
                if !text.contains(&hint) {
                    lines.push(format!("  {hint}"));
                }
            }
        }
    }
    lines.push(
        "Read the error, then fix the call or take a different approach. Do not repeat the same call unchanged."
            .into(),
    );
    Some(lines.join("\n"))
}

/// The approved plan as this turn's task list (0.12.0), under the zone whose
/// tools filed it. A note, not a system snippet: its step statuses change as
/// the plan runs, and a changed system prompt costs every provider its prefix
/// cache and a CLI zone its whole process, every turn.
async fn task_list_note(db: &SqlitePool, chat_id: &str, zone_id: &str) -> Option<String> {
    crate::plans::active_plan(db, chat_id, Some(zone_id)).await.map(|p| crate::plans::task_list_block(&p))
}

/// Tools are withheld on the final step so the model has no option but to
/// answer. Every other step offers the full set — except a planning turn's
/// last step, which keeps exactly the tools that end it properly (see
/// `plan_endgame`). A CLI provider keeps them all: its process was started with
/// the tool set, so a different one starts a fresh CLI on the whole transcript,
/// and the next turn another; the final-step note already says to answer.
fn step_tools(tools: &[Tool], final_step: bool, plan_endgame: bool, cli: bool) -> Option<Vec<Tool>> {
    if tools.is_empty() {
        None
    } else if cli || !final_step {
        Some(tools.to_vec())
    } else if plan_endgame {
        let filing: Vec<Tool> = tools
            .iter()
            .filter(|t| matches!(t.function.name.as_str(), "exit_plan_mode" | "draft_plan_step"))
            .cloned()
            .collect();
        if filing.is_empty() { None } else { Some(filing) }
    } else {
        None
    }
}

/// A call to a tool this step did not offer: one the zone has switched off, an
/// MCP server's that is turned off, a name from an earlier turn, or any tool on a
/// step that withholds them (the last step, a plan's endgame). It is not run. (A CLI runs its own tools and refuses unknown names itself.)
fn not_offered(name: &str, step: &[Tool], turn: &[Tool]) -> Option<String> {
    if step.iter().any(|t| t.function.name == name) {
        return None;
    }
    // The zone has it, this step held it back: say so, or a continued turn steers clear of a tool it has.
    let error = if turn.iter().any(|t| t.function.name == name) {
        format!("`{name}` is not offered on this step (the last of the turn), so it was not run. Answer with what you have.")
    } else {
        let near = crate::llm::repair::nearest_names(name, turn, 3);
        let near = if near.is_empty() { String::new() } else { format!(" Nearest: {}.", near.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ")) };
        format!("`{name}` is not one of the tools this zone offers here, so it was not run. Use only the tools you were given.{near}")
    };
    Some(serde_json::json!({ "error": error, "error_kind": "not_offered" }).to_string())
}

/// [`not_offered`], except that a study project's withheld web tool keeps its
/// own reason (answer from the sources, or say they don't cover it).
async fn unoffered_refusal(db: &SqlitePool, chat_id: &str, name: &str, step: &[Tool], turn: &[Tool]) -> Option<String> {
    let why = not_offered(name, step, turn)?;
    if let Some(held) = crate::compete::run::refusal(db, chat_id, name).await {
        return Some(held);
    }
    if let Some(waits) = crate::mcp::trust::waiting_refusal(db, name).await {
        return Some(serde_json::json!({ "error": waits, "error_kind": "not_offered" }).to_string());
    }
    if crate::study::withholds(name) && crate::study::study_project_for_chat(db, chat_id).await.is_some() {
        return Some(crate::study::refusal(name));
    }
    Some(why)
}

/// One `consult_lead` call: refused past the zone's cap, else the lead's answer.
#[allow(clippy::too_many_arguments)]
async fn lead_call(
    ctx: &EngineCtx,
    chat_id: &str,
    zone: &Zone,
    project_dir: Option<&str>,
    api_messages: &[ChatMessage],
    arguments: &str,
    note: Option<&str>,
    count: &mut u32,
) -> String {
    let Some(s) = crate::tools::lead::setting(&zone.tool_config) else {
        return serde_json::json!({ "error": "This zone has no lead." }).to_string();
    };
    if let Some(r) = crate::tools::lead::refusal(*count, &s) {
        return r;
    }
    *count += 1;
    let args: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
    crate::tools::lead::consult(&ctx.db, &ctx.http, chat_id, zone, project_dir, api_messages, &args, note).await
}

/// Saves a call's result as the chat's next message and shows it; returns it as the model reads it.
#[allow(clippy::too_many_arguments)]
async fn save_result(
    ctx: &EngineCtx,
    sink: &StreamSink,
    chat_id: &str,
    persp: Option<&str>,
    store_zone: Option<&str>,
    consult_id: Option<&str>,
    call_id: &str,
    result: &str,
) -> AppResult<MessageContent> {
    let id = new_id();
    let (parts, api_content) = parse_tool_result_content(result);
    sqlx::query(
        "INSERT INTO messages (id, chat_id, role, content, tool_calls, tool_call_id, reasoning, zone_id, created_at, consult_id)
         VALUES (?1, ?2, 'tool', ?3, NULL, ?4, NULL, ?5, ?6, ?7)",
    )
    .bind(&id)
    .bind(chat_id)
    .bind(serde_json::to_string(&parts)?)
    .bind(call_id)
    .bind(store_zone)
    .bind(message_time(&ctx.db, chat_id, now_ts()).await?)
    .bind(consult_id)
    .execute(&ctx.db)
    .await?;
    let saved = sqlx::query_as::<_, Message>(&format!("SELECT {MSG_COLS} FROM messages WHERE id = ?1"))
        .bind(&id)
        .fetch_one(&ctx.db)
        .await?;
    sink.emit_for(chat_id, persp, StreamPayload::ToolMessageSaved { message: &saved });
    Ok(api_content)
}

/// A tool call the turn makes on the model's behalf (the loop guard's consult of
/// the lead): saved and streamed as an assistant step and its result, as if the
/// model had made it, so the chat and the transcript show it like any call.
#[allow(clippy::too_many_arguments)]
async fn save_injected_call(
    ctx: &EngineCtx,
    sink: &StreamSink,
    chat_id: &str,
    persp: Option<&str>,
    store_zone: Option<&str>,
    consult_id: Option<&str>,
    zone_id: &str,
    call: crate::llm::types::ToolCall,
    result: String,
    api_messages: &mut Vec<ChatMessage>,
) -> AppResult<()> {
    let asst_id = new_id();
    let active_zone: Option<&str> = if persp.is_some() { None } else { Some(zone_id) };
    sqlx::query(
        "INSERT INTO messages (id, chat_id, role, content, tool_calls, tool_call_id, reasoning, zone_id, active_zone_id, created_at, consult_id)
         VALUES (?1, ?2, 'assistant', '[]', ?3, NULL, NULL, ?4, ?5, ?6, ?7)",
    )
    .bind(&asst_id)
    .bind(chat_id)
    .bind(serde_json::to_string(&vec![&call])?)
    .bind(store_zone)
    .bind(active_zone)
    .bind(message_time(&ctx.db, chat_id, now_ts()).await?)
    .bind(consult_id)
    .execute(&ctx.db)
    .await?;
    let saved = sqlx::query_as::<_, Message>(&format!("SELECT {MSG_COLS} FROM messages WHERE id = ?1"))
        .bind(&asst_id)
        .fetch_one(&ctx.db)
        .await?;
    sink.emit_for(chat_id, persp, StreamPayload::AssistantSaved { message: &saved });
    let api_content = save_result(ctx, sink, chat_id, persp, store_zone, consult_id, &call.id, &result).await?;
    api_messages.push(ChatMessage { role: "assistant".into(), content: None, tool_calls: Some(vec![call.clone()]), tool_call_id: None, name: None, reasoning_content: None });
    api_messages.push(ChatMessage { role: "tool".into(), content: Some(api_content), tool_call_id: Some(call.id), tool_calls: None, name: None, reasoning_content: None });
    Ok(())
}

/// Told in the chat when its older messages begin to be left out, and when many more were (`LeftOut::news`).
fn left_out_notice(model: &str, more_room: &str, first: bool) -> String {
    let what = if first {
        format!("This chat is now longer than {model} has room for, so it no longer gets the oldest messages")
    } else {
        format!("{model} gets still fewer of this chat's older messages now, as it has no room for them")
    };
    format!("{what}. You can still see them here. {more_room} for it to get more")
}

/// Whether a call the model only wrote out is run. Off unless the user switches it on: such text is the
/// same whether the model means it or is quoting a web page, a file, an email or a guest, so whoever
/// wrote that text could have a tool run just by being quoted.
async fn rescue_on(db: &SqlitePool) -> bool {
    app_flag(db, "repairToolCalls", true).await && app_flag(db, "rescueTextCalls", false).await
}

/// The user's last message asks to be shown or told about a call, so a call
/// written out in the reply is the answer, not a miss.
fn asked_for_example(api_messages: &[ChatMessage]) -> bool {
    let text = api_messages.iter().rev().find(|m| m.role == "user" && !crate::llm::cli::is_note(m)).and_then(|m| match &m.content {
        Some(MessageContent::Text(t)) => Some(t.to_lowercase()),
        _ => None,
    });
    text.is_some_and(|t| ["show me", "example", "sample", "demonstrate", "syntax", "snippet", "what would", "how would", "how do you call"].iter().any(|k| t.contains(k)))
}

/// What a turn that never wrote an answer says instead.
fn no_answer_text(last_failure: Option<&(String, String)>, found: Option<String>) -> String {
    let mut text = String::from("**No answer was written.** The model stopped without writing one.");
    if let Some((tool, result)) = last_failure {
        let v: Value = serde_json::from_str(result).unwrap_or(Value::Null);
        let why = v.get("error").and_then(Value::as_str).unwrap_or(result);
        text.push_str(&format!(" Its last tool call, `{tool}`, had failed: {}", crate::llm::repair::clip(why, 400)));
    }
    text.push_str("\n\nSend \"continue\" to have it try again from here.");
    if let Some(found) = found {
        text.push_str("\n\n");
        text.push_str(&found);
    }
    text
}

/// What a turn is told beside the question it answers (memories, the task list, a nudge): before it, and after it.
type Beside = (Vec<ChatMessage>, Vec<ChatMessage>);

/// Take them from a request whose history alone had `built` messages.
fn told_beside(api_messages: &[ChatMessage], built: usize) -> Beside {
    let tail = &api_messages[built.saturating_sub(1).min(api_messages.len())..];
    let asked = tail.iter().position(|m| !crate::llm::cli::is_note(m)).unwrap_or(tail.len());
    (tail[..asked].to_vec(), tail.iter().skip(asked + 1).cloned().collect())
}

/// The history from the database again, in the middle of a turn (it was condensed), with what the turn was told back in its place.
async fn rebuild_history(db: &SqlitePool, chat_id: &str, zone: &Zone, beside: &Beside) -> AppResult<Vec<ChatMessage>> {
    let mut out = build_message_history(db, chat_id, zone, None).await?;
    if let Some(asked) = out.iter().rposition(|m| m.role == "user") {
        out.splice(asked + 1..asked + 1, beside.1.iter().cloned());
        out.splice(asked..asked, beside.0.iter().cloned());
    }
    Ok(out)
}

/// A server may give its calls no id, or the same one every time ("call_0"). A result is matched to its call by it, in the
/// request and in the chat, so such a call gets one of its own. `used`: every id of the chat, those no request holds any
/// more (it was condensed, another zone's) too.
fn own_ids(calls: &mut [crate::llm::types::ToolCall], used: &mut std::collections::HashSet<String>) {
    for c in calls {
        if c.id.is_empty() || used.contains(&c.id) {
            c.id = format!("call_{}", new_id());
        }
        used.insert(c.id.clone());
    }
}

async fn call_ids(db: &SqlitePool, chat_id: &str) -> std::collections::HashSet<String> {
    let ids: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT json_extract(c.value, '$.id') FROM messages m, json_each(CASE WHEN json_valid(m.tool_calls) THEN m.tool_calls ELSE '[]' END) c
          WHERE m.chat_id = ?1 AND m.tool_calls IS NOT NULL",
    )
    .bind(chat_id)
    .fetch_all(db)
    .await
    .unwrap_or_default();
    ids.into_iter().flatten().collect()
}

type CallIds = Arc<std::sync::Mutex<std::collections::HashSet<String>>>;

/// The ids of the chat's calls, shared by its turns that run now: side by side, two zones on one server are each sent
/// "call_0", and neither's is saved yet when the other looks.
async fn used_call_ids(db: &SqlitePool, chat_id: &str) -> CallIds {
    static LIVE: std::sync::LazyLock<std::sync::Mutex<HashMap<String, std::sync::Weak<std::sync::Mutex<std::collections::HashSet<String>>>>>> = std::sync::LazyLock::new(Default::default);
    let saved = call_ids(db, chat_id).await;
    let mut live = LIVE.lock().unwrap();
    live.retain(|_, ids| ids.strong_count() > 0);
    let ids: CallIds = live.get(chat_id).and_then(std::sync::Weak::upgrade).unwrap_or_default();
    live.insert(chat_id.into(), Arc::downgrade(&ids));
    ids.lock().unwrap().extend(saved);
    ids
}

fn push_system_note(api_messages: &mut Vec<ChatMessage>, text: String) {
    let note = ChatMessage {
        role: "user".into(),
        content: Some(MessageContent::Text(text)),
        tool_calls: None,
        tool_call_id: None,
        name: None,
        reasoning_content: None,
    };
    crate::llm::cli::mark_note(&note);
    api_messages.push(note);
}

/// Every cutoff that changes what the history builder sends, as one value to
/// compare between steps.
async fn compaction_epoch(db: &SqlitePool, chat_id: &str) -> (Option<i64>, Option<i64>) {
    sqlx::query_as("SELECT context_summary_through, smart_compact_through FROM chats WHERE id = ?1")
        .bind(chat_id)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .unwrap_or((None, None))
}

/// The chat that spawned this one, when it is a sub-agent's subchat rather than
/// a branch. Branches share the `parent_chat_id` link and have no owning zone,
/// which is what `initiated_by_zone_id` distinguishes.
async fn subchat_parent(db: &SqlitePool, chat_id: &str) -> Option<String> {
    sqlx::query_scalar::<_, Option<String>>(
        "SELECT parent_chat_id FROM chats
          WHERE id = ?1 AND initiated_by_zone_id IS NOT NULL",
    )
    .bind(chat_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
    .flatten()
}

/// What a running turn is told of a message sent into it: not, on a guest's, what it carries out of sight (their page doesn't show that).
fn steer_words(p: &crate::commands::pending::Pending, chat_id: &str) -> String {
    let hidden = p.hidden.iter().filter(|_| !crate::remote::share::is_guest_turn(chat_id));
    std::iter::once(&p.text).chain(hidden).cloned().collect::<Vec<_>>().join("\n\n")
}

/// Hand the model anything the user queued as a *steer* while this turn was
/// running (see `commands::pending`).
///
/// Called at the top of each step, which is the whole point: a step boundary is
/// where the model is deciding what to do next, so a correction lands where it
/// can still change the plan instead of interrupting a half-written sentence.
///
/// Unlike the out-of-band notes above, this *is* persisted — the user really did
/// say it, and it has to be in the transcript and in the next turn's history.
/// Only the copy in this request body carries the "sent while you were working"
/// framing; the stored message is exactly what they typed.
async fn deliver_steers(
    ctx: &EngineCtx,
    sink: &StreamSink,
    chat_id: &str,
    api_messages: &mut Vec<ChatMessage>,
) -> AppResult<()> {
    let queued = crate::commands::pending::take_steers(chat_id);
    for (i, p) in queued.iter().enumerate() {
        let mut content = vec![ContentPart::Text { text: p.text.clone() }];
        content.extend(p.hidden.iter().map(|t| ContentPart::HiddenText { text: t.clone() }));
        let content_json = serde_json::to_string(&content)?;
        let msg_id = new_id();
        let now = now_ts();
        // Out of the queue and into the chat in one step.
        let saved: AppResult<Message> = async {
            let mut tx = ctx.db.begin_with(crate::db::WRITE).await?;
            let at = message_time(&mut *tx, chat_id, now).await?;
            sqlx::query(
                "INSERT INTO messages (id, chat_id, role, content, tool_calls, tool_call_id, reasoning, created_at)
                 VALUES (?1, ?2, 'user', ?3, NULL, NULL, NULL, ?4)",
            )
            .bind(&msg_id)
            .bind(chat_id)
            .bind(&content_json)
            .bind(at)
            .execute(&mut *tx)
            .await?;
            sqlx::query("DELETE FROM pending_messages WHERE id = ?1").bind(&p.id).execute(&mut *tx).await?;
            sqlx::query("UPDATE chats SET updated_at = ?1 WHERE id = ?2")
                .bind(now)
                .bind(chat_id)
                .execute(&mut *tx)
                .await?;
            let msg = sqlx::query_as::<_, Message>(&format!("SELECT {MSG_COLS} FROM messages WHERE id = ?1"))
                .bind(&msg_id)
                .fetch_one(&mut *tx)
                .await?;
            tx.commit().await?;
            Ok(msg)
        }
        .await;
        let msg = match saved {
            Ok(msg) => msg,
            // The turn ends on this, and then holds what it was sent.
            Err(e) => {
                crate::commands::pending::put_back(chat_id, queued[i..].to_vec());
                return Err(e);
            }
        };
        crate::remote::share::note_steer(&ctx.db, chat_id, &msg_id).await;
        sink.emit(chat_id, StreamPayload::SteerDelivered { id: p.id.clone(), message: &msg });
        // The model got it as the note below, not as this message, so a CLI
        // run's next turn must not count it as a turn it never saw.
        crate::llm::cli::mark_note(&ChatMessage {
            role: "user".into(),
            content: Some(MessageContent::Parts(content)),
            tool_calls: None,
            tool_call_id: None,
            name: None,
            reasoning_content: None,
        });
        push_system_note(
            api_messages,
            format!(
                "The user sent this just now, while you were working. It is more recent than \
                 anything above and it is not a new task — take it into account before you decide \
                 your next step:\n\n{}",
                steer_words(p, chat_id)
            ),
        );
    }
    Ok(())
}

/// The shared agentic loop run by both the primary zone and each perspective
/// zone. Streams tokens/tools, executes tool calls (with per-participant
/// approval), and persists messages tagged for the right participant.
/// One participant's turn, and the line in the event log that says how it
/// ended (0.22.0). The loop records its own ending on the ordinary path; every
/// early return — a stop mid-stream, a provider error — is caught here, so a
/// turn with no ending in the log is one the app itself did not finish: a crash
/// or a forced quit, which is what makes it resumable (see `resume`).
async fn run_participant_turn(
    ctx: &EngineCtx,
    sink: &StreamSink,
    chat_id: &str,
    participant: TurnParticipant,
    cancel: Arc<AtomicBool>,
) -> AppResult<()> {
    let turn_id = new_id();
    let persp = participant.persp_zone_id.clone();
    let agent_driven = participant.agent_driven;
    let mut research = false;
    // An armed research run (0.22.x) belongs to the chat's own answer, never a
    // perspective's.
    if persp.is_none() {
        if let Some(run) = crate::research::begin(&ctx.db, chat_id, &turn_id).await {
            research = true;
            sink.emit_for(chat_id, None, StreamPayload::Research { run: &run });
        }
        crate::compete::run::begin(&ctx.db, chat_id, &turn_id).await;
    }
    let turn = {
        let (ctx, sink, chat_id, cancel, turn_id) = (ctx.clone(), sink.clone(), chat_id.to_string(), cancel.clone(), turn_id.clone());
        crate::chat_lock::carry(async move { run_participant_turn_inner(&ctx, &sink, &chat_id, participant, cancel, &turn_id).await })
    };
    let result = match crate::llm::streaming::end_when_stopped(&cancel, turn).await {
        Some(Ok(r)) => r,
        // A panic fails the turn like any error.
        Some(Err(_)) => Err(AppError::Other("the answer stopped unexpectedly (a bug in MultiZone)".into())),
        None => {
            tracing::warn!("the turn in {chat_id} did not end within a second of Stop; it was left");
            if let Err(e) = partial::keep_stopped(&ctx.db, &turn_id).await {
                tracing::warn!("what a stopped turn had said was not kept: {e}");
            }
            sink.emit_for(chat_id, persp.as_deref(), StreamPayload::Cancelled);
            Ok(())
        }
    };
    // What a quit broke off has not ended: the next start finds it as a crash leaves it.
    crate::util::children::hold_if_quitting().await;
    // Every ending, a stop or an error included, gets its changed files (0.22.1).
    // After `Done`, so the window is told separately to re-read them.
    if let Some(run) = crate::research::end_turn(&ctx.db, &turn_id).await {
        sink.emit_for(chat_id, None, StreamPayload::Research { run: &run });
    }
    for run in crate::compete::run::end_turn(&ctx.db, &turn_id).await {
        // Candidates go on past the `compete` call now (BZ 6): a turn ending mid-run stops them.
        for c in run.candidates.iter().filter(|c| matches!(c.status.as_str(), "working" | "testing")) {
            cancel_chat(sink.app(), &ctx.active_streams, &ctx.tool_approvals, &c.subchat_id).await;
        }
        crate::compete::run::announce(sink.app(), &run);
    }
    // What the ending is, as owned values, for the work that may outlive this call.
    let stopped = cancel.load(Ordering::Relaxed);
    let finished = result.is_ok() && !stopped;
    // The chat's own answer has its card for this, and a zone another one asked (`zone~consult`) has no column.
    if let Some(zone_id) = persp.as_deref().filter(|z| stopped && result.is_ok() && !z.contains('~')) {
        match keep_unsaid(&ctx.db, chat_id, zone_id).await {
            Ok(Some(saved)) => {
                sink.emit_persp(chat_id, zone_id, StreamPayload::AssistantSaved { message: &saved });
                sink.emit_persp(chat_id, zone_id, StreamPayload::Cancelled);
            }
            Ok(None) => {}
            Err(e) => tracing::warn!("the answer {zone_id} was stopped before was not marked as stopped: {e}"),
        }
    }
    // Before this returns, never in the detached work below: an automation reads how its turn ended from this line.
    if !resume::turn_ended(&ctx.db, chat_id, &turn_id).await {
        let (kind, label, detail) = match result.as_ref().err() {
            Some(e) => (
                "turn_error",
                format!("The turn failed: {}", crate::llm::repair::clip(first_line(&e.to_string()), 160)),
                Some(serde_json::json!({ "error": e.to_string(), "transient": resume::is_transient(e) })),
            ),
            None if stopped => ("cancelled", "You stopped the turn".to_string(), crate::events::stopped_at(&ctx.db, chat_id).await),
            None => ("turn_end", "Turn finished".to_string(), None),
        };
        crate::events::record(&ctx.db, chat_id, Some(&turn_id), persp.as_deref(), kind, label, detail).await;
    }
    // The changed-files diff walks the working folder, which can take seconds on a big one. The chat is "answering" until
    // this returns, and a shared chat's next question is refused meanwhile: past 200 ms the rest carries on detached.
    let (ctx, sink, chat_id, turn_id) = (ctx.clone(), sink.clone(), chat_id.to_string(), turn_id.clone());
    let tail = tokio::spawn(crate::chat_lock::carry(async move {
        let (ctx, sink, chat_id) = (&ctx, &sink, chat_id.as_str());
        let changed = crate::turn_changes::finish(&ctx.db, chat_id, &turn_id, persp.as_deref()).await;
        if !changed.is_empty() {
            sink.emit_for(chat_id, persp.as_deref(), StreamPayload::FilesChanged { count: changed.len() });
        }
        // The optional reviewer (0.24): once per response that changed something.
        let review_turn = crate::reviewer::Turn {
            lane: persp.is_some(),
            agent_driven,
            research,
            finished,
            changed_files: changed.len(),
        };
        crate::reviewer::after_turn(ctx, sink, chat_id, &turn_id, review_turn);
    }));
    let _ = tokio::time::timeout(std::time::Duration::from_millis(200), tail).await;
    result
}

/// Records a loop-guard stop in the chat's event log and shows it, and raises it
/// to the parent chat when this chat is a sub-agent (0.14.1).
#[allow(clippy::too_many_arguments)]
async fn report_runaway(
    ctx: &EngineCtx,
    sink: &StreamSink,
    chat_id: &str,
    turn_id: &str,
    persp: Option<&str>,
    zone_name: &str,
    kind: &'static str,
    label: String,
) {
    crate::events::record(
        &ctx.db,
        chat_id,
        Some(turn_id),
        persp,
        "runaway",
        label.clone(),
        Some(serde_json::json!({ "kind": kind })),
    )
    .await;
    sink.emit_for(
        chat_id,
        persp,
        StreamPayload::Runaway {
            kind,
            label: label.clone(),
        },
    );
    // Raised to the parent when this is a sub-agent. A background one is
    // the case that matters: nobody is watching its stream, its wrap-up
    // lands in a transcript nobody has open, and the leader would
    // otherwise collect a plausible-sounding paragraph with no sign that
    // the run behind it went nowhere.
    if let Some(parent_id) = subchat_parent(&ctx.db, chat_id).await {
        crate::events::record(
            &ctx.db,
            &parent_id,
            None,
            None,
            "runaway",
            format!("Sub-agent {} — {}", zone_name, label.to_lowercase()),
            Some(serde_json::json!({
                "kind": kind,
                "subchatId": chat_id,
                "zone": zone_name,
            })),
        )
        .await;
        sink.emit_for(
            &parent_id,
            None,
            StreamPayload::Runaway {
                kind,
                label: format!("{} — {}", zone_name, label.to_lowercase()),
            },
        );
    }
}

async fn run_participant_turn_inner(
    ctx: &EngineCtx,
    sink: &StreamSink,
    chat_id: &str,
    participant: TurnParticipant,
    cancel: Arc<AtomicBool>,
    turn_id: &str,
) -> AppResult<()> {
    let TurnParticipant {
        mut zone,
        mut provider,
        persp_zone_id,
        allow_zone_switch,
        agent_driven,
        unattended,
        mut sandbox,
        consult_note,
        journal,
        replay,
        handed,
        on,
    } = participant;
    let persp = persp_zone_id.as_deref();
    // A sub-agent follows the run that started it; a perspective or consult, its chat's turn.
    let from = if agent_driven {
        crate::sandbox::inherited(&ctx.db, chat_id).await
    } else if persp.is_some() {
        crate::sandbox::following(chat_id)
    } else {
        Default::default()
    };
    sandbox.unattended |= from.unattended;
    sandbox.alone |= from.alone;
    sandbox.explicit = sandbox.explicit.or(from.explicit);
    let mut routed_to_fallback = false;
    // The zone the chat is set to, whichever answers for it: `change_zone` moves the chat, a fallback does not.
    let mut chats_zone = zone.id.clone();
    if let Some((fz, fp)) = stand_in(&ctx.db, chat_id, turn_id, persp, &zone).await {
        zone = fz;
        provider = fp;
        on.lock().unwrap().now = (zone.id.clone(), provider.base_url.clone());
        routed_to_fallback = true;
    }
    // A lane is a zone id, or `<zone id>~<consult id>` for a zone answering
    // another's `ask_zone` beside its own reply. Rows store the two apart.
    let (store_zone, consult_id) = match persp.map(|l| l.split_once('~')) {
        Some(Some((z, c))) => (Some(z), Some(c)),
        Some(None) => (persp, None),
        None => (None, None),
    };
    // Rebuilt on a zone switch below: the new zone's model may not see images,
    // and the tools it is offered have to match the model that will answer.
    let mut tool_ctx = load_tool_context(&ctx.db, Some(chat_id), Some(&zone.model)).await;

    // Project knowledge (RAG) is offered as the read-only `search_knowledge`
    // tool when this chat opted in AND its project has a non-empty index. It's
    // independent of the zone's `tools_enabled`, so it's appended after every
    // (re)build of the toolset below rather than going through `build_tools_for_zone`.
    let knowledge_available = knowledge_available(&ctx.db, chat_id).await;

    // A sub-agent turn that a *leader* is driving suppresses `ask_user`: the
    // question would render in a chat nobody is watching, and the turn would
    // wait on an answer that can never come. A turn the user sent into that same
    // subchat themselves (0.9.11) keeps it — they are right there, and making
    // the sub-agent guess instead of ask would be the worse outcome.
    //
    // Computed once here; the flag also gates the tool rebuild after a mid-turn
    // zone switch below.
    let suppress_ask_user: bool = agent_driven
        && sqlx::query_scalar::<_, Option<String>>(
            "SELECT initiated_by_zone_id FROM chats WHERE id = ?1",
        )
        .bind(chat_id)
        .fetch_optional(&ctx.db)
        .await?
        .flatten()
        .is_some();

    // Rolling context (0.18): the primary of a single-conversation chat only,
    // which is the only history the builder rolls.
    let rolling_limit = if persp.is_none() && rolling_active(&ctx.db, chat_id).await {
        crate::tools::rolling::limit(&ctx.db, chat_id).await
    } else {
        0
    };
    // Writing its own reply: what `ask_zone`'s wait mode waits on. A zone that
    // is answering a question is neither marked nor offered the tool.
    let _busy = consult_id.is_none().then(|| crate::tools::ask_zone::busy(chat_id, &zone.id));
    let ask_zone_tool = match consult_id {
        None => crate::tools::ask_zone::offer(&ctx.db, chat_id, &zone.id).await,
        Some(_) => None,
    };
    let mut extras = TurnExtras {
        knowledge: knowledge_available,
        ask_zone: ask_zone_tool,
        rolling: rolling_limit > 0,
        no_ask_user: suppress_ask_user,
    };
    // Plan mode (0.12.0). Re-evaluated after every tool batch below, because the
    // model can move the chat in or out of it mid-turn.
    // Held for the rest of the turn once a loaded skill asks for agents.
    let mut skill_ask: Option<crate::agent_gate::Asked> = None;
    // A step whose call changed what the turn offers: a loaded skill that asks for
    // agents, or a compete run moving on (the pick offered, then the hold released).
    let mut tools_changed = false;
    let (mut tools, mut planning) =
        turn_toolset(&ctx.db, chat_id, &zone, &tool_ctx, &extras, persp.is_some()).await;
    // This turn is a research run (0.22.x); `turn_toolset` has already cut
    // the tools down to the run's three.
    let research_run = if persp.is_none() { crate::research::running(&ctx.db, chat_id).await } else { None };
    let researching = research_run.is_some();
    // Per-zone MCP tool danger levels, refreshed on zone switch, consulted by the
    // approval gate alongside built-in `tool_safety_by_name`.
    let mut mcp_danger = {
        let ids: Vec<String> = serde_json::from_str(&zone.tools_enabled).unwrap_or_default();
        crate::mcp::danger_for_ids(&ctx.db, &ids).await
    };
    let mut zone_config: Value =
        serde_json::from_str(&zone.tool_config).unwrap_or(Value::Object(Default::default()));

    inject_global_tool_config(&mut zone_config, &ctx.db, &zone.model, chat_id, sandbox).await;

    // The directory that scopes the filesystem tools. Resolved with the tool
    // context above, so the descriptions the model sees and the roots the tools
    // enforce can't disagree about which directory a path resolves against.
    let project_dir: Option<String> = tool_ctx.project_dir.clone();

    // Diff the chat's folders across the turn (0.22.1), so files a command
    // created are listed too, not only the file tools' writes.
    {
        let mut dirs: Vec<String> = project_dir.iter().cloned().collect();
        dirs.extend(crate::grants::roots(&ctx.db, chat_id).await);
        crate::turn_changes::begin(turn_id, dirs);
    }

    // Build initial messages array (full history)
    let mut api_messages = build_message_history(&ctx.db, chat_id, &zone, persp).await?;
    let built = api_messages.len();
    if let Some(dir) = project_dir.as_deref().map(std::path::Path::new).filter(|d| crate::util::folder_read::stuck(d)) {
        sink.emit_for(chat_id, persp, StreamPayload::Notice { text: crate::util::folder_read::note(dir) });
    }
    // The user's own message asked for a plan (4 Dec): `enter_plan_mode` then
    // needs no approval card. Read before any note is appended as a user message.
    let latest = api_messages.last().filter(|m| m.role == "user").and_then(|_| last_user_text(&api_messages));
    let asked_for_plan = user_asked_for_plan(agent_driven, latest.as_deref())
        && app_flag(&ctx.db, "planAskedSkipsApproval", true).await;
    let for_guest = crate::remote::share::as_a_guest(&ctx.db, chat_id).await;
    // What was recalled, kept on each answer row of this turn ("Used 2 memories").
    let mut recalled: Option<String> = None;
    // Memories relevant to this message, within `memoryBudgetTokens` (pinned
    // ones are already in the system prompt and count first). A note, not a
    // snippet: it changes with every message, and in the system prompt that
    // would cost the cache for the whole conversation behind it. Here it costs
    // re-reading the last turn at most. Placed just before the message, so
    // the message stays the last thing the model reads. Same switch as the
    // pinned block.
    if api_messages.last().is_some_and(|m| m.role == "user")
        && !sections_off(&ctx.db, &zone.tool_config).await.contains("memory")
        && !for_guest
        && !crate::remote::share::is_shared(&ctx.db, chat_id).await
    {
        let query = last_user_text(&api_messages).unwrap_or_default();
        if let Ok(r) = crate::tools::memory::recall(&ctx.db, chat_id, &query).await {
            if let Some(note) = crate::tools::memory::recall_note(&r) {
                push_system_note(&mut api_messages, note);
                let n = api_messages.len();
                api_messages.swap(n - 1, n - 2);
                recalled = serde_json::to_string(&r.recalled.iter().map(|(m, _)| &m.id).collect::<Vec<_>>()).ok();
            }
        }
    }

    // The host's plans stay the host's on a guest's turn.
    if !planning && !for_guest {
        if let Some(note) = task_list_note(&ctx.db, chat_id, &zone.id).await {
            push_system_note(&mut api_messages, note);
            let n = api_messages.len();
            if n >= 2 && api_messages[n - 2].role == "user" {
                api_messages.swap(n - 1, n - 2);
            }
        }
    }

    // The calls a close left unanswered run first; the note follows their results.
    let mut replay = if replay {
        resume::own_ids_in_last_step(&ctx.db, chat_id).await?;
        resume::unanswered_calls(&ctx.db, chat_id).await?
    } else {
        None
    };
    if let Some(note) = consult_note.as_ref().filter(|_| replay.is_none()) {
        push_system_note(&mut api_messages, note.clone());
    }
    if let Some(run) = &research_run {
        let searches: Vec<String> = tools.iter().filter(|t| tools::smart_search::is_web_search(t)).map(|t| t.function.name.clone()).collect();
        let brief = crate::research::brief(run, crate::research::required(&ctx.db).await);
        push_system_note(&mut api_messages, brief + &crate::research::searches_brief(&searches));
    }

    // "Plan this out first" should reach the tool without the user having to
    // name it (0.14.6). The standing snippet says planning exists; this says the
    // message you just received is probably asking for it — which is what the
    // snippet alone was not enough for, since a general instruction about when
    // to plan competes with everything else in a long system prompt at exactly
    // the moment it matters.
    //
    // A note appended to the messages rather than another system snippet: it
    // varies per message, and a volatile snippet at the front of the system
    // prompt costs the prefix cache for the whole conversation behind it. It
    // only ever reminds — the mode is still the model's to enter, so a false
    // positive is one wasted sentence rather than a plan nobody asked for.
    // Keyed on the tool being offered: under "Only when I ask" it is not, and
    // the nudge would point at nothing.
    // A plan is waiting and this message did not approve it (run_send would
    // have): it is feedback or a question, and the model should not guess.
    if let Some(plan) = crate::plans::pending_draft(&ctx.db, chat_id).await {
        if !for_guest && api_messages.last().is_some_and(|m| m.role == "user") {
            push_system_note(&mut api_messages, crate::plans::plan_feedback_note(&plan));
        }
    }

    if !planning && tools.iter().any(|t| t.function.name == "enter_plan_mode") {
        if let Some(text) = last_user_text(&api_messages) {
            if crate::plans::reads_as_plan_request(&text) {
                push_system_note(&mut api_messages, crate::plans::plan_request_nudge());
            }
        }
    }

    let beside = told_beside(&api_messages, built);

    // With a fallback still to hand the turn to, a refused connection fails
    // over at once instead of spending the retry budget on a dead host.
    let mut client = LlmClient::new(&ctx.http, &provider.base_url, crate::remote::share::key_for(chat_id, &provider)?.as_deref())
        .for_chat(chat_id)
        .in_dir(project_dir.as_deref())
        .fail_fast(fallback_of(chat_id, &zone, routed_to_fallback).is_some());

    // Agentic loop. The budget is a user setting rather than a constant, and its
    // last two steps are spent finishing: one warned step, then a final step with
    // tools switched off so the turn always ends in an answer instead of falling
    // silently off the end of a tool result (see `llm::continuity`).
    // A planning turn gets a larger budget: its whole output is reading, none of
    // it can change anything, and a plan filed because the loop ran out mid-
    // research is the thin plan 0.14.6 exists to stop. Fixed for the turn — the
    // loop bound is evaluated once — so a chat that enters plan mode *mid*-turn
    // keeps the ordinary budget and is caught instead by the final-step
    // exception below, which leaves `exit_plan_mode` reachable.
    let max_steps = {
        let base = max_tool_steps(&ctx.db).await;
        match &research_run {
            // Room for every search and page the run may be required to make,
            // with a note after each (4 Dec review); reading only, like planning.
            Some(r) => continuity::clamp_steps(base + 2 * (r.max_searches + r.max_fetches) as usize),
            None if planning => continuity::plan_mode_steps(base),
            None => base,
        }
    };
    // 0 = no ceiling, which is the default (see `max_session_tokens`).
    let spend_cap = max_session_tokens(&ctx.db, chat_id).await;
    // Path-triggered rules (0.14.5): the directories whose own instructions this
    // turn has already answered for, carrying the ones that turned out to hold
    // nothing as well — a model working through twenty files in one folder pays
    // for the lookup once. Per turn, because the note lives only in this turn's
    // request body; the next turn rebuilds from the database, where it was
    // deliberately never stored.
    let project_instructions = project_instructions_enabled(&ctx.db).await;
    let mut instructions_seen: std::collections::HashSet<std::path::PathBuf> =
        std::collections::HashSet::new();
    // Project checks (0.14.5): did this turn actually change any files, and
    // have the checks already had their one run? Both per turn — a turn that
    // only read things has nothing to check, and a suite that runs after every
    // repair attempt spends the whole step budget on the same tests.
    let mut edits_landed = false;
    let mut checks_ran = false;
    // Stall recovery state, tracked across the whole turn.
    let mut used_tools_this_turn = false;
    let mut nudges_used = 0usize;
    // The "asked instead of acted" re-prompt is sent at most once a turn (14 Dec).
    let mut ask_nudged = false;
    // So is the one after calls written as text.
    let mut fake_calls_told = false;
    // Whether the user was told that a reply was stopped for them: the step that then wraps up often does it again.
    let mut fake_calls_shown = false;
    // A research run's early answers sent back, and its searches + pages at the last.
    let (mut research_nudges, mut research_spent_then) = (0usize, None::<i64>);
    // Did any step of this turn yield something the user can see? Drives the
    // empty-response check after the loop.
    let mut produced_output = false;
    // Whether the turn, ending now, would end without a word to the user, and what its last tool step failed on.
    let mut no_answer = false;
    let mut last_failure: Option<(String, String)> = None;
    // A turn the user stopped is an empty result on purpose, not a failure.
    let mut cancelled_turn = false;
    // The size of the last request this turn sent, as the provider counted it
    // (or as we estimated it, for providers that report nothing). What decides
    // whether the chat is condensed before the next turn (0.18).
    let mut last_context_tokens: i64 = 0;
    // Set when the user asked the run to stop after the step in flight (0.12.1).
    // The next step runs with no tools, so it can only answer.
    let mut stop_after_step = false;
    // When the plan was last shown to the model: the system prompt carries it
    // from turn start, and a user edit after that is passed on as a note.
    let mut plan_shown_at = now_ts();
    // Loop detection (0.14.1), per turn — a call repeated across two turns is
    // the user asking twice, not an agent stuck.
    let mut loop_guard = crate::llm::runaway::LoopGuard::new();
    // Consults of the zone's lead this turn (leader and worker, option A).
    let mut lead_consults: u32 = 0;
    // The loop manager (0.22.0): malformed calls repaired against their
    // schema, and one corrective note per distinct failure. Both on by default.
    let repair_calls = app_flag(&ctx.db, "repairToolCalls", true).await;
    let rescue_calls = rescue_on(&ctx.db).await;
    let corrective_nudge = app_flag(&ctx.db, "correctiveNudge", true).await;
    // The reply guard (0.23.3): a reply of fake tool calls or one repeating
    // itself is cut off mid-stream. On by default.
    let reply_guard = app_flag(&ctx.db, "replyGuard", true).await;
    let mut nudged_failures: std::collections::HashSet<String> = std::collections::HashSet::new();
    // Tools whose schema and example this turn already sent after a bad call.
    let mut schema_shown: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut rescued_calls = 0usize;
    // The ids of the chat's calls, read at the turn's first call.
    let mut used_ids: Option<CallIds> = None;
    // Whether this turn has said that the model's own server had no room for all of it.
    let mut told_no_room = false;
    // Whether this turn has already spent its one fallback zone (0.14.1).
    let mut used_fallback = routed_to_fallback;
    // Overflow recovery (0.18): a provider refusing the request as too long is
    // compacted and retried once per turn, whatever the configured window says.
    let mut compacted_for_overflow = false;
    let mut trimmed_for_overflow = false;
    // Whether this turn has asked the user's own server how much room it has: before its first request, and once more when that was refused.
    let (mut asked_room, mut asked_room_again) = (false, false);
    // What the request came to before older messages were left out of it, for a chat that is then summed up after the answer.
    let mut whole_context: i64 = 0;
    // An error a provider sent inside its stream before any words: a refusal like one it answers with, and handled as one.
    let mut refused: Option<String> = None;
    // Whether a model that went silent has been asked this step once more.
    let mut asked_again = false;
    // What the history was built against. A compaction mid-turn — the model's
    // own tool call, or the user's button while the turn runs — moves one of
    // these, and the next step rebuilds from the database so it takes effect
    // now rather than next turn (0.18).
    let mut context_epoch = compaction_epoch(&ctx.db, chat_id).await;
    // Citation numbering for this turn. Every citing tool numbers its own
    // results from 1, so without a shared counter a search and a `read` in
    // the same turn would both tell the model to write `[1]`. See
    // `tools::citations`.
    let mut next_citation_ref = resume::next_source(&ctx.db, chat_id, store_zone, consult_id).await?;
    // Groups every tool call of this turn, so the checkpoint taken before the
    // turn's first file change is the one every later change extends (0.10.0).
    // Per turn rather than per step: the user reverts "what the assistant just
    // did", which spans the whole agentic loop, not one iteration of it.
    let turn_id = turn_id.to_string();

    let for_lead = persp.is_none() && LEADS_TURNS.lock().unwrap().contains(chat_id);
    // The zones to answer beside it: one a close leaves waiting is taken up by Continue (`resume`).
    let columns: Vec<String> = if persp.is_none() {
        sqlx::query_scalar("SELECT zone_id FROM chat_zones WHERE chat_id = ?1").bind(chat_id).fetch_all(&ctx.db).await.unwrap_or_default()
    } else {
        Vec::new()
    };
    // The session event log (0.12.2). Written alongside the turn rather than
    // derived from it afterwards, because the things worth replaying — an
    // approval denied, a zone switched, a turn that died on a provider error —
    // leave nothing behind in the transcript to derive from.
    crate::events::record(
        &ctx.db,
        chat_id,
        Some(&turn_id),
        persp,
        "turn_start",
        format!("{} started a turn", zone.name),
        Some(serde_json::json!({ "zoneId": zone.id, "model": zone.model, "forLead": for_lead, "beside": columns })),
    )
    .await;

    let clock = partial::turn_began(chat_id, persp);
    // Asking the same step again (condensed, on the fallback, after a silence) sets the start back: each such ask is made
    // once a turn, or once a step for a silence and `MAX_NUDGES_PER_TURN` times for an empty last step, so it ends.
    let mut steps = 0..max_steps;
    while let Some(step) = steps.next() {
        if cancel.load(Ordering::Relaxed) {
            sink.emit_for(chat_id, persp, StreamPayload::Cancelled);
            return Ok(());
        }

        if persp.is_none() && step > 0 {
            let epoch = compaction_epoch(&ctx.db, chat_id).await;
            // A rolling chat that has outgrown its limit mid-turn is rebuilt
            // too: the builder moves the cutoff, and a long agentic turn is
            // exactly where the limit is reached (0.18).
            let outgrown = rolling_limit > 0
                && crate::tools::rolling::conversation_weight(
                    &api_messages,
                    crate::tools::rolling::rate(&ctx.db, &zone.model).await,
                ) > rolling_limit;
            // Several zones' history is never condensed, and leaves out this turn's own steps: rebuilt here, they were lost.
            if (epoch != context_epoch || outgrown) && !is_multi_model(&ctx.db, chat_id).await {
                api_messages = rebuild_history(&ctx.db, chat_id, &zone, &beside).await?;
                context_epoch = compaction_epoch(&ctx.db, chat_id).await;
            }
        }

        // Only the primary reads the user's mid-turn notes. A perspective zone
        // is answering the same question in its own lane; a correction aimed at
        // the main answer would land in every lane at once and be saved to the
        // transcript once per participant.
        if persp.is_none() {
            deliver_steers(ctx, sink, chat_id, &mut api_messages).await?;
        }

        // The session spend ceiling (0.14.1, made a real stop in 0.14.3).
        //
        // Checked at the step boundary, and what happens there is a **hard
        // stop**: the loop ends here, with no further request to the provider.
        //
        // 0.14.1 gave the model one more tool-free step to explain itself, the
        // same wrap-up the step budget uses. That was wrong, and the reason is
        // the whole point of this setting: another step is *another paid
        // request*, and the largest kind — a wrap-up re-sends the entire
        // context. A limit that spends past itself to apologise for spending is
        // not a limit. The user is told instead, by the app, for free.
        if spend_cap > 0 {
            match crate::commands::usage::session_spent_tokens(&ctx.db, chat_id).await {
                Ok(spent) if spent >= spend_cap => {
                    tracing::info!("session spend limit reached: {spent}/{spend_cap} tokens");
                    crate::events::record(
                        &ctx.db,
                        chat_id,
                        Some(&turn_id),
                        persp,
                        "spend_limit",
                        format!(
                            "Stopped: this session has spent {spent} tokens of its {spend_cap} limit"
                        ),
                        Some(serde_json::json!({ "spent": spent, "cap": spend_cap, "midTurn": step > 0 })),
                    )
                    .await;
                    sink.emit_for(
                        chat_id,
                        persp,
                        StreamPayload::SpendLimit {
                            spent,
                            cap: spend_cap,
                            // Mid-turn: work was done and is in the transcript
                            // above, which changes what the user is deciding
                            // about.
                            mid_turn: step > 0,
                        },
                    );
                    sink.emit_for(chat_id, persp, StreamPayload::Done);
                    return Ok(());
                }
                Ok(_) => {}
                // A limit that cannot be read must not end the turn — a failed
                // count is our problem, not the user's run.
                Err(e) => tracing::warn!("spend limit check failed: {e}"),
            }
        }

        // An automation's handed-on turn stops at its daily cap, between steps like the session limit above.
        if handed {
            if let Some(note) = crate::triggers::step_over_cap(&ctx.db, chat_id).await {
                // Said in the chat, now and after a reload (`turn_state`). Not on the guest stream.
                crate::events::record(&ctx.db, chat_id, Some(&turn_id), persp, "spend_limit", "Stopped: the automation's daily cap was reached", Some(serde_json::json!({ "note": note }))).await;
                sink.emit(chat_id, StreamPayload::Notice { text: note });
                sink.emit_for(chat_id, persp, StreamPayload::Done);
                return Ok(());
            }
        }

        // A guest's turn stops at the share's daily limit too, in every lane: they all spend from the one.
        if let Some(why) = crate::remote::share::turn_over_cap(&ctx.db, chat_id).await {
            crate::events::record(&ctx.db, chat_id, Some(&turn_id), persp, "spend_limit", "Stopped: the guests' daily limit was reached", Some(serde_json::json!({ "error": why }))).await;
            sink.emit_for(chat_id, persp, StreamPayload::Error { message: why });
            return Ok(());
        }

        // So does a goal's own turn at the goal's limit: a long one could spend several times what is left. Its sub-agents' turns
        // too (`alone`, also with the sandbox off).
        if sandbox.unattended || sandbox.alone {
            if let Some(why) = crate::goals::over_cap(&ctx.db, chat_id).await {
                crate::events::record(&ctx.db, chat_id, Some(&turn_id), persp, "spend_limit", "Stopped: the goal's spending limit was reached", Some(serde_json::json!({ "error": why }))).await;
                sink.emit_for(chat_id, persp, StreamPayload::Error { message: why });
                return Ok(());
            }
            // And an automation's step at the daily limit.
            if let Some(why) = crate::triggers::step_over_cap(&ctx.db, chat_id).await {
                crate::events::record(&ctx.db, chat_id, Some(&turn_id), persp, "spend_limit", "Stopped: the automation's daily limit was reached", Some(serde_json::json!({ "error": why }))).await;
                sink.emit_for(chat_id, persp, StreamPayload::Error { message: why });
                return Ok(());
            }
        }

        // Budget signalling. The wrap-up warning lands one step before the end so
        // the model can choose what to spend its last call on; the final step
        // both warns and withholds the tools, which is what actually guarantees
        // prose comes back.
        let final_step = continuity::is_final_step(step, max_steps) || stop_after_step;
        // A planning turn's last step keeps the tools that *file* the plan. The
        // whole point of the mode is that the answer arrives as a row the user
        // can edit; a turn that runs out of budget and writes the plan into the
        // transcript instead has failed in the specific way the mode exists to
        // prevent. `stop_after_step` is excluded — that one is the user asking
        // for the work to end, and it should.
        let plan_endgame = final_step && planning && !stop_after_step;
        let nudges_from = api_messages.len();
        if plan_endgame {
            push_system_note(&mut api_messages, continuity::final_step_plan_nudge(max_steps));
        } else if final_step && !stop_after_step {
            push_system_note(&mut api_messages, continuity::final_step_nudge(max_steps));
        } else if final_step {
            // The turn is ending early — the user asked it to stop (0.12.1), or
            // loop detection stopped it (0.14.1). Both already pushed a note
            // saying why; "you have used all N tool steps" on top of that is
            // simply false, and a model told two different reasons picks one.
        } else if continuity::is_wrapup_step(step, max_steps) {
            push_system_note(
                &mut api_messages,
                continuity::wrapup_nudge(max_steps - step, max_steps),
            );
        }

        let nudges = api_messages.len() - nudges_from;

        let replaying = replay.take();
        let assistant_msg_id = replaying.as_ref().map_or_else(new_id, |(id, _)| id.clone());
        let draft = researching
            && crate::research::would_send_back(&ctx.db, chat_id, research_nudges, research_spent_then, final_step).await;
        if replaying.is_none() {
            sink.emit_for(
                chat_id,
                persp,
                StreamPayload::AssistantStart {
                    message_id: assistant_msg_id.clone(),
                    draft,
                },
            );
        }

        let cli = crate::llm::cli::Cli::from_base_url(&provider.base_url).is_some();
        // At every step: the chat may be shared, or a fallback have taken over, part-way.
        crate::remote::share::refuse_cli(&ctx.db, chat_id, &provider.base_url).await?;
        let (mut req, in_text) = step_request(
            &ctx.db,
            &zone,
            &provider,
            api_messages.clone(),
            step_tools(&tools, final_step, plan_endgame, cli),
        )
        .await;

        // The last thing before the request goes out, deliberately: `req` is
        // fully assembled here, so measuring it counts the system prompt, the
        // skills catalog, the memories, the tool schemas, this step's nudge and
        // any steer delivered above — without a second code path being asked to
        // predict what the builder produced.
        let cpt = crate::llm::tokens::chars_per_token(&ctx.db, &zone.model).await;
        // A server that leaves out what it has no room for also counts only the rest: what it taught reads long chats as short.
        let room_cpt = cpt.min(crate::llm::tokens::DEFAULT_CHARS_PER_TOKEN);
        let size = |req: &ChatRequest| crate::llm::tokens::measure_request(req, room_cpt).input_tokens;
        let mut room = crate::llm::context_window::loaded(&provider.base_url, &zone.model);
        let outgrown = |req: &ChatRequest, room: &Option<crate::llm::context_window::ContextWindow>| room.as_ref().is_some_and(|w| w.outgrown(size(req)));
        if (!asked_room && size(&req) > 2_000) || outgrown(&req, &room) {
            // It may never have been looked up, or been loaded anew since with more or less.
            asked_room = true;
            room = or_stopped(&cancel, crate::llm::context_window::loaded_soon(&ctx.http, &provider, &zone.model)).await.flatten().or(room);
        }
        if let Some(w) = room.as_ref().filter(|w| crate::tools::rolling::nearly_full(size(&req), w.tokens)) {
            use crate::tools::rolling;
            let (window, whole) = (w.tokens, size(&req));
            // What the last request with a cut left out stays out; more goes only when that is too long as well.
            let mut out = rolling::LeftOut::of(&ctx.db, chat_id, persp, &zone.model, window).await;
            if !rolling::is_cut(&api_messages) {
                out.count = rolling::hold_cut(&mut api_messages, whole, window, room_cpt, out.count);
                req.messages = api_messages.clone();
            }
            let more = if outgrown(&req, &room) { rolling::make_room(&mut api_messages, size(&req), window, room_cpt) } else { 0 };
            if rolling::is_cut(&api_messages) && !w.cuts_silently() {
                whole_context = whole_context.max(whole);
            }
            if more > 0 {
                req.messages = api_messages.clone();
                out.count += more;
                let note = out.news().map(|first| left_out_notice(&zone.model, w.more_room(""), first));
                if let Some(text) = &note {
                    sink.emit_for(chat_id, persp, StreamPayload::Notice { text: text.clone() });
                }
                let mut detail = serde_json::json!(out);
                detail["note"] = serde_json::json!(note); // shown again after a reload (`resume::turn_state`)
                let label = format!("Older messages left out: {}. {} is loaded with room for {window} tokens", out.count, zone.model);
                crate::events::record(&ctx.db, chat_id, Some(&turn_id), persp, "compacted", label, Some(detail)).await;
            }
        }
        let mut measure = crate::llm::tokens::measure_request(&req, cpt);

        let mut agg = if let Some((_, calls)) = &replaying {
            crate::llm::streaming::StreamAggregate { tool_calls: calls.clone(), ..Default::default() }
        } else {
        // Nobody is there to press Stop on a run that waits for ever. A CLI agent has its own limits, and is rightly
        // silent through a long build.
        let quiet = crate::llm::streaming::Quiet::new(if nobody_watches(chat_id) && !cli {
            let minutes = crate::limit_resume::app_setting(&ctx.db, "unattendedSilenceMinutes").await.as_f64();
            crate::llm::streaming::silence_limit(minutes, crate::llm::streaming::own_server(&provider.base_url), measure.input_tokens.max(0) as u64)
        } else {
            None
        })
        .far(!cli && !crate::llm::streaming::own_server(&provider.base_url));
        // The retry countdown goes to the UI on this participant's own channel,
        // and the stop button comes back the same way: one flag, checked each
        // second, so stopping a retry is the same gesture as stopping a stream.
        let on_retry = |attempt: u32, max: u32, seconds_left: u64| {
            if cancel.load(Ordering::Relaxed) {
                return false;
            }
            quiet.heard();
            sink.emit_for(chat_id, persp, StreamPayload::Retrying { attempt, max, seconds_left });
            true
        };

        // Stop has to work before the first byte too (0.18). A local server
        // prefilling a long prompt, or a provider that never answers, holds this
        // await for minutes — and until 0.18 the flag was only read once the
        // stream opened, so Stop did nothing visible until the model spoke.
        // Dropping the request here closes the connection, which is also what
        // tells llama.cpp and friends to abandon the prefill.
        // An unattended run waits here for its provider's slot, held until the reply has been read.
        let on_wait = |n: Option<&str>| sink.emit_for(chat_id, persp, StreamPayload::Queued { provider: n.map(String::from) });
        let slot = tokio::select! {
            s = crate::provider_queue::acquire(&ctx.db, &provider, sandbox.unattended, chat_id, &turn_id, &on_wait) => Some(s),
            _ = crate::llm::streaming::until_cancelled(&cancel) => None,
        };
        quiet.heard();
        let sent = if slot.is_none() { None } else if let Some(e) = refused.take() { Some(Err(AppError::Provider(e))) } else { loop { tokio::select! {
            r = client.chat_stream(&req, &on_retry) => break Some(r.map(|s| crate::llm::client::LlmStream { quiet: quiet.clone(), ..s })),
            // Nothing of an answer has run, so asking once more does nothing twice, whatever the run's own retries are.
            _ = quiet.too_long(), if !asked_again => {
                asked_again = true;
                quiet.heard();
            }
            _ = quiet.too_long(), if asked_again => break Some(Err(AppError::Provider(format!("{} {}, twice.", provider.name, quiet.message())))),
            _ = crate::llm::streaming::until_cancelled(&cancel) => break None,
        } } };
        let Some(sent) = sent else {
            crate::provider_queue::clear_note(&ctx.db, chat_id, &format!("Waiting for {}", provider.name)).await;
            sink.emit_for(chat_id, persp, StreamPayload::Queued { provider: None });
            sink.emit_for(chat_id, persp, StreamPayload::Cancelled);
            return Ok(());
        };
        let refused_long = matches!(&sent, Err(e) if crate::tools::compact::is_context_overflow(&e.to_string()));
        if refused_long && !asked_room_again {
            // The user's own server may only have loaded the model for this request, and with less room than it could take.
            asked_room_again = true;
            let before = room.clone();
            room = or_stopped(&cancel, crate::llm::context_window::loaded_soon(&ctx.http, &provider, &zone.model)).await.flatten().or(room);
            if room != before && outgrown(&req, &room) {
                api_messages.truncate(api_messages.len() - nudges);
                steps.start = step;
                continue;
            }
        }
        // It has no room for this with the older messages already left out: a summary of them would not help.
        let no_room = room.filter(|w| refused_long && size(&req) > w.tokens);
        let sent = sent.map_err(|e| match &no_room {
            Some(w) => AppError::Provider(format!("{} has room for {} tokens and this needs about {}. {}, shorten the message, or give the zone fewer tools.", zone.model, w.tokens, size(&req), w.more_room(&e.to_string()))),
            None => e,
        });
        let too_long = refused_long && no_room.is_none() && persp.is_none() && !is_multi_model(&ctx.db, chat_id).await;
        if !trimmed_for_overflow && too_long {
            // Overflow, first time this turn: try the free rewrite before
            // paying for a summary (0.18). It keeps the newest messages whole, so on
            // a short chat it may free nothing: then straight on to the summary.
            trimmed_for_overflow = true;
            let keep = crate::tools::smart_compact::DEFAULT_KEEP_RECENT;
            let cpt = crate::llm::tokens::DEFAULT_CHARS_PER_TOKEN;
            let saved = crate::tools::smart_compact::saved_tokens(&ctx.db, chat_id, cpt).await;
            let trimmed = crate::tools::smart_compact::compact(&ctx.db, chat_id, keep).await.ok().flatten();
            if let Some(n) = trimmed {
                if crate::tools::smart_compact::saved_tokens(&ctx.db, chat_id, cpt).await > saved {
                    crate::events::record(
                        &ctx.db,
                        chat_id,
                        Some(&turn_id),
                        persp,
                        "compacted",
                        format!("The model's context window overflowed; trimmed old tool output across {n} messages and retried"),
                        None,
                    )
                    .await;
                    sink.notify_chats_changed();
                    api_messages = rebuild_history(&ctx.db, chat_id, &zone, &beside).await?;
                    context_epoch = compaction_epoch(&ctx.db, chat_id).await;
                    steps.start = step;
                    continue;
                }
            }
        }
        let response = match sent {
            Ok(res) => res,
            Err(e)
                if !compacted_for_overflow
                    && too_long
                    && !crate::remote::share::on_own_key(chat_id) => // a summary is made with the host's key
            {
                // The window setting was too generous for this model (or unset
                // for a small one): the provider has just told us the real
                // limit. Condense and ask the same step again — what
                // opencode does on overflow, and the reason the window never
                // has to be typed in for compaction to happen at all.
                compacted_for_overflow = true;
                tracing::info!("{} refused the request as too long ({e}); condensing and retrying", zone.name);
                match crate::tools::compact::auto_compact(&ctx.db, &ctx.http, chat_id, &zone, &provider).await {
                    Ok(Some(n)) => {
                        crate::events::record(
                            &ctx.db,
                            chat_id,
                            Some(&turn_id),
                            persp,
                            "compacted",
                            format!("The model's context window overflowed; condensed {n} earlier messages and retried"),
                            None,
                        )
                        .await;
                        sink.notify_chats_changed();
                        api_messages = rebuild_history(&ctx.db, chat_id, &zone, &beside).await?;
                        context_epoch = compaction_epoch(&ctx.db, chat_id).await;
                        steps.start = step;
                        continue;
                    }
                    Ok(None) => return Err(e),
                    Err(ce) => {
                        tracing::warn!("compaction after overflow failed: {ce}");
                        return Err(e);
                    }
                }
            }
            Err(e) => {
                // The zone's provider will not serve this turn — rate limited
                // past its cooldown, host down, key rejected. If the zone names
                // a fallback, answer with that instead of losing the run
                // (0.14.1). Once per turn: a second fallback would be a chain
                // that hides which provider actually died, and a fallback whose
                // own provider is also down is a dead turn either way.
                // Stop means stop: a turn the user cancelled mid-retry does not
                // get handed to the fallback provider to try all over again.
                if cancel.load(Ordering::Relaxed) {
                    return Err(e);
                }
                if let Some(why) = crate::remote::share::own_key_refused(chat_id, &e.to_string()) {
                    return Err(AppError::Other(why));
                }
                let Some(fallback_id) = fallback_of(chat_id, &zone, used_fallback) else { return Err(e) };
                let Ok((fz, fp)) = load_zone_and_provider(&ctx.db, &fallback_id).await else {
                    // The fallback is gone or has no provider. Report the
                    // original failure, which is the one worth reading.
                    tracing::warn!("fallback zone {fallback_id} could not be loaded");
                    return Err(e);
                };
                tracing::info!("{} failed ({e}); falling back to {}", zone.name, fz.name);
                crate::fallback::mark_down(
                    sink.app(),
                    &ctx.db,
                    &ctx.http,
                    (&zone.id, &zone.name),
                    (&fz.id, &fz.name),
                    &e.to_string(),
                    crate::limit_resume::stand_down(&provider.base_url, &e.to_string(), now_ts()),
                );
                crate::events::record(
                    &ctx.db,
                    chat_id,
                    Some(&turn_id),
                    persp,
                    "zone_fallback",
                    if crate::llm::client::is_loading(&e.to_string()) {
                        format!("{} is still loading its model — {} is answering meanwhile", zone.name, fz.name)
                    } else {
                        format!("{} could not answer — {} is taking over", zone.name, fz.name)
                    },
                    Some(serde_json::json!({
                        "from": zone.name,
                        "to": fz.name,
                        "error": e.to_string(),
                    })),
                )
                .await;
                used_fallback = true;
                (asked_room, asked_room_again) = (false, false);
                zone = fz;
                provider = fp;
                on.lock().unwrap().now = (zone.id.clone(), provider.base_url.clone());
                if consult_id.is_none() {
                    extras.ask_zone = crate::tools::ask_zone::offer(&ctx.db, chat_id, &zone.id).await;
                }
                tool_ctx.vision_capable = model_vision_capable(&ctx.db, &zone.model).await;
                (tools, planning) =
                    turn_toolset(&ctx.db, chat_id, &zone, &tool_ctx, &extras, persp.is_some()).await;
                mcp_danger = {
                    let ids: Vec<String> =
                        serde_json::from_str(&zone.tools_enabled).unwrap_or_default();
                    crate::mcp::danger_for_ids(&ctx.db, &ids).await
                };
                zone_config = serde_json::from_str(&zone.tool_config)
                    .unwrap_or(Value::Object(Default::default()));
                inject_global_tool_config(&mut zone_config, &ctx.db, &zone.model, chat_id, sandbox).await;
                client =
                    LlmClient::new(&ctx.http, &provider.base_url, crate::remote::share::key_for(chat_id, &provider)?.as_deref())
                        .for_chat(chat_id)
                        .in_dir(project_dir.as_deref());
                // The same step again, with what it adds to the chat added afresh.
                api_messages.truncate(api_messages.len() - nudges);
                context::Takes::of(&ctx.db, &zone.model).await.fit(&mut api_messages).await;
                if let Err(e) = context::refresh_system_prompt(&ctx.db, chat_id, &zone, persp.is_some(), &mut api_messages).await {
                    tracing::warn!("system prompt refresh after fallback failed for {chat_id}: {e}");
                }
                sink.emit_event(
                    "chat-zone-updated",
                    serde_json::json!({ "chatId": chat_id, "zoneId": zone.id }),
                );
                steps.start = step;
                continue;
            }
        };

        let sink_for_emit = sink.clone();
        let chat_id_for_emit = chat_id.to_string();
        let persp_for_emit = persp_zone_id.clone();
        let said = partial::Said::default();
        partial::began(chat_id, persp, &assistant_msg_id, &said);
        clock.lock().unwrap().step_began();
        let clock = clock.clone();
        let (mut said_len, mut thought_len) = (0, 0);
        let keeper = (!(unattended || agent_driven || sandbox.unattended) && consult_id.is_none()).then(|| {
            let answer = partial::Answer {
                message_id: assistant_msg_id.clone(),
                chat_id: chat_id.to_string(),
                turn_id: turn_id.to_string(),
                zone_id: store_zone.map(str::to_string),
                active_zone_id: persp.is_none().then(|| zone.id.clone()),
            };
            partial::keep(&ctx.db, answer, said.clone())
        });
        let agg = consume_stream(response, cancel.clone(), in_text, reply_guard, move |ev| {
            let persp = persp_for_emit.as_deref();
            match ev {
                StreamEvent::Token { delta } => {
                    clock.lock().unwrap().heard(&delta, std::time::Instant::now());
                    let at = partial::say(&mut said.lock().unwrap().0, &mut said_len, &delta);
                    sink_for_emit.emit_for(&chat_id_for_emit, persp, StreamPayload::Token { delta, at });
                }
                StreamEvent::ThinkingToken { delta } => {
                    clock.lock().unwrap().heard(&delta, std::time::Instant::now());
                    let at = partial::say(&mut said.lock().unwrap().1, &mut thought_len, &delta);
                    sink_for_emit.emit_for(
                        &chat_id_for_emit,
                        persp,
                        StreamPayload::ThinkingToken { delta, at },
                    );
                }
                StreamEvent::ToolCallStart { index, name, id } => {
                    sink_for_emit.emit_for(
                        &chat_id_for_emit,
                        persp,
                        StreamPayload::ToolCallStart { index, id, name },
                    );
                }
                StreamEvent::ToolCallDeltaArgs { index, delta } => {
                    clock.lock().unwrap().heard(&delta, std::time::Instant::now());
                    sink_for_emit.emit_for(
                        &chat_id_for_emit,
                        persp,
                        StreamPayload::ToolCallArgsDelta { index, delta },
                    );
                }
                // An error is told once, by the turn that ends on it (or not at all, when the turn goes on after it).
                StreamEvent::Done { .. } | StreamEvent::Error { .. } => {}
            }
        })
        .await?;
        drop(slot);
        // Silent after it had begun: the same, and the half that came is dropped. One somebody watches keeps it, and Continue.
        if !asked_again && nobody_watches(chat_id) && agg.error.as_ref() == Some(&quiet.message()) {
            asked_again = true;
            // Its half must not come back as a message of its own.
            drop(keeper);
            partial::done(&ctx.db, &assistant_msg_id).await;
            api_messages.truncate(api_messages.len() - nudges);
            steps.start = step;
            continue;
        }
        asked_again = false;
        if let Some(e) = agg.error.as_ref().filter(|_| agg.error_reported && !agg.cancelled) {
            let nothing = agg.content.is_empty() && agg.reasoning.is_empty() && agg.tool_calls.is_empty();
            let another_way = crate::tools::compact::is_context_overflow(e) || (!cli && fallback_of(chat_id, &zone, used_fallback).is_some());
            if nothing && another_way {
                refused = Some(stream_failure(&zone.name, e, true, false));
                drop(keeper);
                partial::done(&ctx.db, &assistant_msg_id).await;
                api_messages.truncate(api_messages.len() - nudges);
                steps.start = step;
                continue;
            }
        }
        // Asked after the answer: only then is the model surely loaded.
        if !told_no_room && !cli && agg.error.is_none() && size(&req) > 2_000 {
            let loaded = crate::llm::context_window::loaded_soon(&ctx.http, &provider, &zone.model);
            if let Some(w) = or_stopped(&cancel, loaded).await.flatten().filter(|w| w.cuts_silently() && size(&req) > w.tokens) {
                told_no_room = true;
                let text = format!(
                    "{} is loaded with room for {} tokens and this needed about {}, so it may not have seen all of it, even your question. {}, or give the zone fewer tools",
                    zone.model,
                    w.tokens,
                    size(&req),
                    w.more_room(""),
                );
                sink.emit_for(chat_id, persp, StreamPayload::Notice { text });
            }
        }
        agg
        };
        if replaying.is_none() && !cli && !agg.tool_calls.is_empty() {
            let used = match &used_ids {
                Some(used) => used,
                None => used_ids.insert(used_call_ids(&ctx.db, chat_id).await),
            };
            own_ids(&mut agg.tool_calls, &mut used.lock().unwrap());
            for r in agg.tool_calls.iter_mut().filter_map(|c| c.replay.as_mut()) {
                r.base_url = provider.base_url.clone();
                r.model = zone.model.clone();
            }
        }
        // A reply cut off by the reply guard may hold a call whose arguments
        // were still arriving; it is never run.
        if agg.runaway.is_some() {
            agg.tool_calls.clear();
        }
        // Calls the model wrote as text (a fence, `<tool_call>`, `[TOOL_CALLS]`,
        // `<function=…>`) run as real ones, through the same approval and zone
        // checks below. Not when the user asked to be shown an example.
        if rescue_calls
            && agg.tool_calls.is_empty()
            && !agg.cancelled
            && agg.error.is_none()
            && rescued_calls < 5
            && matches!(agg.runaway, None | Some(crate::llm::runaway::Runaway::PseudoCalls { .. }))
            && !asked_for_example(&api_messages)
        {
            let offered = req.tools.as_deref().unwrap_or_default();
            let found = crate::llm::repair::rescue_text_calls(&strip_thinking_blocks(&agg.content), offered);
            if !found.is_empty() {
                rescued_calls += found.len();
                agg.runaway = None;
                for (name, arguments) in found.into_iter().take(3) {
                    crate::events::record(
                        &ctx.db,
                        chat_id,
                        Some(&turn_id),
                        persp,
                        "tool_rescue",
                        format!("Ran a call to `{name}` the model wrote as text"),
                        Some(serde_json::json!({ "tool": name, "arguments": crate::llm::repair::clip(&arguments, 2000) })),
                    )
                    .await;
                    agg.tool_calls.push(crate::llm::types::ToolCall {
                        id: format!("call_{}", new_id()),
                        call_type: "function".into(),
                        function: crate::llm::types::FunctionCall { name, arguments },
                        replay: None,
                    });
                }
            }
        }
        for tc in &mut agg.tool_calls {
            let canon = tools::canonical_name(&tc.function.name);
            if canon != tc.function.name {
                tc.function.name = canon.to_string();
            }
        }
        // Sub-agents the model spawned side by side run side by side.
        tools::subchat::fan_out(&mut agg.tool_calls);
        // Tool-call repair (0.22.0), before the call is persisted: what is
        // stored and replayed to the provider is the call that actually ran.
        // A call that cannot be repaired is answered with the schema problem
        // instead of being run with `null` arguments.
        let mut repaired_calls: HashMap<String, Vec<String>> = HashMap::new();
        let mut invalid_calls: HashMap<String, String> = HashMap::new();
        if repair_calls {
            use crate::llm::repair::{clip, repair_with, Outcome};
            for tc in &mut agg.tool_calls {
                match repair_with(&tc.function.name, &tc.function.arguments, &tools, &mut schema_shown) {
                    Outcome::Unchanged => {}
                    Outcome::Repaired { name, arguments, fixes } => {
                        crate::events::record(
                            &ctx.db,
                            chat_id,
                            Some(&turn_id),
                            persp,
                            "tool_repair",
                            format!("Repaired a malformed call to `{name}`: {}", fixes.join("; ")),
                            Some(serde_json::json!({
                                "tool": name,
                                "sentName": tc.function.name,
                                "sentArguments": clip(&tc.function.arguments, 2000),
                                "fixes": fixes,
                            })),
                        )
                        .await;
                        tc.function.name = name;
                        tc.function.arguments = arguments;
                        repaired_calls.insert(tc.id.clone(), fixes);
                    }
                    Outcome::Invalid(why) => {
                        crate::events::record(
                            &ctx.db,
                            chat_id,
                            Some(&turn_id),
                            persp,
                            "tool_invalid",
                            format!("`{}` was sent arguments that do not fit its schema", tc.function.name),
                            Some(serde_json::json!({
                                "tool": tc.function.name,
                                "sentArguments": clip(&tc.function.arguments, 2000),
                                "error": why,
                            })),
                        )
                        .await;
                        invalid_calls.insert(tc.id.clone(), cut_off_note(agg.finish_reason.as_deref(), why));
                    }
                }
            }
        }

        empty_unreadable(&mut agg.tool_calls, &mut invalid_calls, agg.finish_reason.as_deref());

        // An `edit` that names no file (9 Dec bench: an `edits[]` block with
        // no `path`, and none at the top) cannot write anything, but under an
        // `editAllow` boundary its unreadable path was asked about, and a run
        // nobody watches waited five minutes on it. Refused like any call that
        // does not fit its schema, whether or not repair is on.
        for tc in &agg.tool_calls {
            if tc.function.name == "edit" && !invalid_calls.contains_key(&tc.id) {
                let args = serde_json::from_str::<Value>(&tc.function.arguments).unwrap_or(Value::Null);
                if let Some(why) = crate::tools::filesystem::edit_missing_path(&args) {
                    invalid_calls.insert(tc.id.clone(), why);
                }
            }
        }

        // Book the request against the chat before anything else can return
        // early. Every step of the turn re-sends the whole context, so this is
        // where the difference between "what the context costs" and "what the
        // session cost" is actually recorded — one row, one request at a time.
        if replaying.is_none() {
            measure.output_tokens = crate::llm::tokens::reply_tokens(&agg, cpt);
            crate::llm::tokens::record_request_on(
                &ctx.db,
                chat_id,
                Some(zone.id.as_str()).filter(|z| *z != SIMPLE_ZONE_ID),
                &provider.id,
                &zone.model,
                &measure,
                agg.usage.as_ref(),
            )
            .await;
        }
        last_context_tokens = agg
            .usage
            .as_ref()
            .map(|u| u.prompt_tokens)
            .filter(|n| *n > 0)
            .unwrap_or(measure.input_tokens);

        // Did this step end the turn, or did the model just stall? A step with
        // no tool calls used to end the turn unconditionally, which is how a
        // long run of file reads ended in an empty bubble and how "now opening
        // the six opportunities" ended without opening anything. Cancellation
        // and the final step are real endings and are never second-guessed.
        // A final step is a real ending only if it says something: one that sent
        // nothing but thinking is asked again like any other empty reply (16 Dec).
        let visible_empty = strip_thinking_blocks(&agg.content).trim().is_empty();
        let stall = if agg.cancelled || agg.error.is_some() || (final_step && !visible_empty) || !agg.tool_calls.is_empty() {
            Stall::None
        } else if nudges_used >= continuity::MAX_NUDGES_PER_TURN {
            // A model that keeps stalling is stuck on something re-asking won't
            // fix; let the turn end rather than burn the rest of the budget.
            Stall::None
        } else {
            continuity::classify_stall(&strip_thinking_blocks(&agg.content), used_tools_this_turn)
        };

        // A step that produced literally nothing is never written to the chat.
        // It used to be, which is where the empty assistant bubble at the end of
        // a long tool run came from. Not conditional on the stall verdict: an
        // empty bubble is noise whether or not we go on to retry. Anything the
        // model did produce — even reasoning alone — is still saved.
        let skip_persist = replaying.is_some()
            || (agg.content.trim().is_empty() && agg.reasoning.trim().is_empty() && agg.tool_calls.is_empty());
        if !skip_persist {
            produced_output = true;
        }
        if agg.cancelled {
            cancelled_turn = true;
        }
        // Stands until a later step answers: a step that was only thinking, or only calls.
        no_answer = visible_empty || !agg.tool_calls.is_empty();

        // A research run's answer gets the pages it read listed under it, as
        // they were numbered (0.22.x): the list matches the run, whatever the
        // model would have written. Unless it came before the searches and
        // pages the run requires: then it is sent back (4 Dec review).
        let research_answer = researching
            && stall == Stall::None
            && agg.tool_calls.is_empty()
            && !agg.cancelled
            && agg.error.is_none()
            // A reply the guard cut off is no answer: the run stays open for the next step.
            && agg.runaway.is_none()
            && !agg.content.trim().is_empty();
        let research_more = if research_answer {
            crate::research::requirement(&ctx.db, chat_id, research_nudges, research_spent_then, final_step).await
        } else {
            None
        };
        if research_answer && research_more.is_none() {
            if let Some((list, run)) = crate::research::answer(&ctx.db, chat_id, &assistant_msg_id).await {
                // The brief says the list is added; a model that writes one anyway loses it.
                agg.content.truncate(crate::research::without_own_sources(&agg.content).len());
                agg.content.push_str(&list);
                sink.emit_for(chat_id, persp, StreamPayload::Research { run: &run });
            }
        }

        // Persist whatever the model produced before cancellation. A research
        // draft sent back is kept hidden under its marker, so the window folds
        // it into the steps rather than showing a second answer.
        let assistant_content_json = if let Some((_, _, marker)) = &research_more {
            serde_json::to_string(&vec![ContentPart::HiddenText {
                text: format!("{marker}\n\n{}", agg.content),
            }])?
        } else if agg.content.is_empty() {
            "[]".to_string()
        } else {
            serde_json::to_string(&vec![ContentPart::Text {
                text: agg.content.clone(),
            }])?
        };
        let tool_calls_json = if agg.tool_calls.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&agg.tool_calls)?)
        };
        let reasoning_save = if agg.reasoning.is_empty() {
            None
        } else {
            Some(agg.reasoning.clone())
        };
        if !skip_persist {
            let now = now_ts();
            // Primary turns record the answering zone in `active_zone_id` (zone_id
            // stays NULL); perspective turns record it in `zone_id` so they're
            // filtered out of the primary conversation and grouped per-zone.
            let active_zone_col: Option<&str> =
                if persp.is_some() { None } else { Some(zone.id.as_str()) };
            let given: HashMap<&str, &crate::llm::types::Replay> =
                agg.tool_calls.iter().filter_map(|c| Some((c.id.as_str(), c.replay.as_ref()?))).collect();
            let mut tx = ctx.db.begin_with(crate::db::WRITE).await?;
            let at = message_time(&mut *tx, chat_id, now).await?;
            sqlx::query(
                "INSERT INTO messages (id, chat_id, role, content, tool_calls, tool_call_id, reasoning, zone_id, active_zone_id, created_at, consult_id, recalled_memories)
                 VALUES (?1, ?2, 'assistant', ?3, ?4, NULL, ?5, ?6, ?7, ?8, ?9, ?10)",
            )
            .bind(&assistant_msg_id)
            .bind(chat_id)
            .bind(&assistant_content_json)
            .bind(&tool_calls_json)
            .bind(&reasoning_save)
            .bind(store_zone)
            .bind(active_zone_col)
            .bind(at)
            .bind(consult_id)
            .bind(&recalled)
            .execute(&mut *tx)
            .await?;
            if !given.is_empty() {
                sqlx::query("INSERT INTO call_replay (id, data) VALUES (?1, ?2)")
                    .bind(&assistant_msg_id)
                    .bind(serde_json::to_string(&given)?)
                    .execute(&mut *tx)
                    .await?;
            }
            sqlx::query("UPDATE chats SET updated_at = ?1 WHERE id = ?2")
                .bind(now)
                .bind(chat_id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;

            let saved = sqlx::query_as::<_, Message>(&format!(
                "SELECT {MSG_COLS} FROM messages WHERE id = ?1"
            ))
            .bind(&assistant_msg_id)
            .fetch_one(&ctx.db)
            .await?;
            sink.emit_for(chat_id, persp, StreamPayload::AssistantSaved { message: &saved });

            // Anchor this turn's checkpoint, if it took one, to the message the
            // transcript will hang "revert what this turn did" on (0.10.1).
            // Only the first assistant message of the turn wins — a turn that
            // took five steps offers one revert, at the top, not five.
            // Keyed by the zone the tools ran under, as `tools::dispatch` captured
            // it — not `persp`, which is None for the primary answer, so its
            // checkpoint never linked and its turns offered no revert.
            crate::turn_changes::note_message(&turn_id, &assistant_msg_id);
            match crate::checkpoints::link_message(
                &ctx.db,
                chat_id,
                &turn_id,
                Some(zone.id.as_str()),
                &assistant_msg_id,
            )
            .await
            {
                // The turn grew the store, so this is the moment to bring it
                // back under the user's ceiling. Detached: retention is
                // housekeeping and must never sit between a turn and its next
                // step, and it is best-effort in the same way a checkpoint is.
                Ok(true) => {
                    let db = ctx.db.clone();
                    tokio::spawn(async move {
                        if let Err(e) = crate::checkpoints::prune_to_settings(&db).await {
                            tracing::warn!("checkpoint prune failed: {e}");
                        }
                    });
                }
                Ok(false) => {}
                Err(e) => tracing::warn!("checkpoint message link failed: {e}"),
            }
        }

        partial::done(&ctx.db, &assistant_msg_id).await;

        if agg.cancelled {
            sink.emit_for(chat_id, persp, StreamPayload::Cancelled);
            return Ok(());
        }

        // The stream stopped because the transport failed, not because the model
        // finished. Deliberately placed here, immediately after cancellation and
        // *after* the persistence above: the two are the same event as far as the
        // half-answer is concerned, and the whole point of this branch is that
        // what arrived is already in the database before the turn fails.
        //
        // It used to `?` out of `consume_stream`, which meant a dropped
        // connection threw away text the user had watched appear, while pressing
        // stop kept it — an asymmetry with no visible logic, in the direction
        // where the more common case lost the data.
        if let Some(stream_error) = agg.error.clone() {
            crate::events::record(
                &ctx.db,
                chat_id,
                Some(&turn_id),
                persp,
                "stream_error",
                if agg.error_reported { format!("{} answered with an error", zone.name) } else { format!("The connection to {} dropped mid-response", zone.name) },
                Some(serde_json::json!({
                    "zone": zone.name,
                    "error": stream_error,
                    "partialKept": !skip_persist,
                })),
            )
            .await;
            return Err(AppError::Provider(stream_failure(&zone.name, &stream_error, agg.error_reported, !skip_persist)));
        }

        // Push assistant turn into history. Two layers of thinking-token
        // hygiene apply here:
        //   1. `reasoning_content` (the protocol-level field for DeepSeek-R1 etc.)
        //      is kept on the message; the client sends it back only to the
        //      providers that want it.
        //   2. Inline `<think>…</think>` blocks (Qwen QwQ style) live inside
        //      `content`. We drop them by default unless the zone opts in via
        //      `include_thinking_in_context`, so long multi-step chats don't
        //      pay the token cost of replaying every reasoning trace.
        let outgoing_content = if agg.content.is_empty() {
            None
        } else if zone.include_thinking_in_context {
            Some(MessageContent::Text(agg.content.clone()))
        } else {
            let stripped = strip_thinking_blocks(&agg.content);
            if stripped.trim().is_empty() && !agg.tool_calls.is_empty() {
                // Pure-thinking turn (the model only emitted a <think> block before
                // its tool call). Send no content field rather than an empty one;
                // OpenAI-compat providers accept `tool_calls` alone.
                None
            } else {
                Some(MessageContent::Text(stripped))
            }
        };
        // A blank step is left out of the history entirely. An assistant message
        // with neither content nor tool calls is rejected outright by some
        // OpenAI-compatible providers, and replaying "the model said nothing"
        // teaches it that saying nothing is an acceptable move.
        if !skip_persist && !(visible_empty && agg.tool_calls.is_empty()) {
            api_messages.push(ChatMessage {
                role: "assistant".into(),
                content: outgoing_content,
                tool_calls: if agg.tool_calls.is_empty() {
                    None
                } else {
                    Some(agg.tool_calls.clone())
                },
                tool_call_id: None,
                name: None,
                reasoning_content: (!agg.reasoning.is_empty()).then(|| agg.reasoning.clone()),
            });
        }

        if agg.tool_calls.is_empty() {
            // The reply guard cut this reply off (0.23.3). It ends the way a
            // loop-guard stop does: shown, logged, and one more step for the
            // model to say what happened — unless this already was the last.
            if let Some(r) = agg.runaway.take() {
                // Calls written as text, with real ones to be had: told so once a turn with the tools still there, as small
                // models often do it only once. Again, and it ends as below.
                if matches!(r, crate::llm::runaway::Runaway::PseudoCalls { .. })
                    && !std::mem::replace(&mut fake_calls_told, true)
                    && !final_step
                    && !cli
                    && req.tools.as_ref().is_some_and(|t| !t.is_empty())
                    && !asked_for_example(&api_messages)
                {
                    let note = crate::llm::runaway::FAKE_CALL_NUDGE;
                    let detail = serde_json::json!({ "kind": r.kind(), "note": note });
                    crate::events::record(&ctx.db, chat_id, Some(&turn_id), persp, "nudge", "The model wrote a tool call as text, so nothing ran; asked it to make the call", Some(detail)).await;
                    push_system_note(&mut api_messages, note.to_string());
                    continue;
                }
                let mut label = r.label();
                if let crate::llm::runaway::Runaway::PseudoCalls { names } = &r {
                    let offered: Vec<String> =
                        req.tools.iter().flatten().map(|t| t.function.name.clone()).collect();
                    let cli = crate::llm::cli::Cli::from_base_url(&provider.base_url).map(|c| c.label());
                    if let Some(why) = crate::llm::runaway::tool_mismatch(names, &offered, cli) {
                        label = format!("{label}. {why}");
                    }
                    if let Some(how) = crate::llm::runaway::could_have_run(&agg.content, req.tools.as_deref().unwrap_or_default()).filter(|_| !rescue_calls) {
                        label = format!("{}. {how}", label.trim_end_matches('.'));
                    }
                }
                tracing::info!("reply guard stopped step {step}/{max_steps}: {label}");
                let fake = matches!(r, crate::llm::runaway::Runaway::PseudoCalls { .. });
                if !(fake && std::mem::replace(&mut fake_calls_shown, true)) {
                    report_runaway(ctx, sink, chat_id, &turn_id, persp, &zone.name, r.kind(), label).await;
                }
                if final_step {
                    break;
                }
                push_system_note(&mut api_messages, r.note());
                stop_after_step = true;
                continue;
            }
            // Genuinely finished — but if this turn edited files and the project
            // carries checks, "finished" is a claim rather than a fact (0.14.5).
            // Run them and hand the result back as one more step, so the turn
            // ends on what the checks said instead of on a paragraph that
            // contradicts the build. Once per turn: a suite re-run after every
            // repair is how thirty seconds of tests becomes the step budget.
            // Not after a stop, which wants no more work; and on the last step it is the user who is told.
            if stall == Stall::None && edits_landed && !checks_ran && !stop_after_step {
                checks_ran = true;
                let (outcomes, held) = match crate::checks::run(&ctx.db, chat_id, project_dir.as_deref(), &zone_config).await {
                    Ok(outcomes) => (outcomes, None),
                    Err(note) => {
                        crate::events::record(&ctx.db, chat_id, Some(&turn_id), persp, "checks_held", "Project checks not run: this chat asks first", None).await;
                        (Vec::new(), Some(note))
                    }
                };
                if !outcomes.is_empty() {
                    let passed = outcomes.iter().all(|o| o.passed);
                    crate::events::record(
                        &ctx.db,
                        chat_id,
                        Some(&turn_id),
                        persp,
                        if passed { "checks_passed" } else { "checks_failed" },
                        crate::checks::summary(&outcomes),
                        Some(serde_json::json!({
                            "checks": outcomes
                                .iter()
                                .map(|o| serde_json::json!({
                                    "label": o.label,
                                    "command": o.command,
                                    "exitCode": o.exit_code,
                                    "passed": o.passed,
                                }))
                                .collect::<Vec<_>>(),
                        })),
                    )
                    .await;
                    if final_step && !passed {
                        let text = format!("{}. The agent had no steps left to look at them. Send \"continue\" to have it go on", crate::checks::summary(&outcomes));
                        sink.emit_for(chat_id, persp, StreamPayload::Notice { text });
                    }
                }
                if let Some(note) = held.or_else(|| crate::checks::note(&outcomes)).filter(|_| !final_step) {
                    push_system_note(&mut api_messages, note);
                    continue;
                }
            }
            if let Some((note, spent, _)) = research_more {
                research_nudges += 1;
                research_spent_then = Some(spent);
                crate::events::record(
                    &ctx.db,
                    chat_id,
                    Some(&turn_id),
                    persp,
                    "nudge",
                    "The research run answered before its searches and pages were done; asked it to keep going".to_string(),
                    Some(serde_json::json!({ "research": true, "note": note })),
                )
                .await;
                push_system_note(&mut api_messages, note);
                continue;
            }
            // The model asked leave to do the work, or only described it, where
            // nobody will answer (14 Dec): send it back once to do it.
            if stall == Stall::None
                && !ask_nudged
                && !final_step
                && !stop_after_step
                && !planning
                && !researching
                && req.tools.as_ref().is_some_and(|t| !t.is_empty())
                && continuity::asked_instead_of_acting(&strip_thinking_blocks(&agg.content))
                && continuity::nudge_ask_applies(
                    serde_json::from_str::<Value>(&zone.tool_config).ok().as_ref().and_then(|v| v.get("nudge_ask")).and_then(Value::as_str),
                    unattended || agent_driven || sandbox.unattended,
                    latest.as_deref().unwrap_or(""),
                )
            {
                ask_nudged = true;
                crate::events::record(
                    &ctx.db,
                    chat_id,
                    Some(&turn_id),
                    persp,
                    "nudge",
                    "The model asked instead of acting; told it to go ahead".to_string(),
                    Some(serde_json::json!({ "kind": "asked_instead", "note": continuity::ASKED_NUDGE })),
                )
                .await;
                push_system_note(&mut api_messages, continuity::ASKED_NUDGE.to_string());
                continue;
            }
            if stall == Stall::None {
                // Its last words are the middle of a sentence, and nothing else says why.
                let why = match agg.finish_reason.as_deref() {
                    Some("length") => Some("The answer stops here because it reached the longest the model may write. Send \"continue\" to have it go on"),
                    Some("content_filter") => Some("The provider's content filter stopped the answer here"),
                    _ => None,
                };
                if let Some(why) = why.filter(|_| !visible_empty) {
                    crate::events::record(&ctx.db, chat_id, Some(&turn_id), persp, "cut_off", why.to_string(), None).await;
                    sink.emit_for(chat_id, persp, StreamPayload::Notice { text: why.into() });
                }
                break;
            }
            // Stalled. Ask again rather than ending a half-done task on a
            // progress note or an empty bubble.
            nudges_used += 1;
            let nudge = if final_step { continuity::FINAL_EMPTY_NUDGE } else { continuity::stall_nudge(stall) };
            tracing::debug!(
                "turn stalled ({stall:?}) at step {step}/{max_steps}; nudge {nudges_used}"
            );
            // Visible since 0.22.0: a nudge is the app speaking for the user,
            // and the replay should say so.
            crate::events::record(
                &ctx.db,
                chat_id,
                Some(&turn_id),
                persp,
                "nudge",
                if stall == Stall::Empty {
                    "The model sent an empty reply; asked it to continue".to_string()
                } else {
                    "The model said what it would do but did not; asked it to do it".to_string()
                },
                Some(serde_json::json!({ "stall": format!("{stall:?}"), "note": nudge })),
            )
            .await;
            if final_step {
                // The last step: asked again in its own place, or it would never be.
                api_messages.truncate(api_messages.len() - nudges);
                steps.start = step;
            }
            push_system_note(&mut api_messages, nudge.to_string());
            continue;
        }
        used_tools_this_turn = true;

        // Execute tools, persist results, push into history. The policy is read
        // per step rather than per turn: a user watching a long run and deciding
        // halfway through to stop being asked about reads should not have to
        // start a new turn for it (0.14.2).
        let project_approvals =
            crate::commands::projects::approvals_for_chat(&ctx.db, chat_id).await;
        let mut policy = crate::approvals::Policy::load(
            &ctx.db,
            project_approvals.as_deref(),
            zone.approvals.as_deref(),
        )
        .await;
        // The chat's own planEntry (0.22.1) beats the zone's and the project's; one reader
        // for it, so the tool's offer and its approval cannot disagree.
        policy.plan_entry = crate::plans::PlanEntry::load(&ctx.db, chat_id, zone.approvals.as_deref()).await;
        if asked_for_plan && policy.plan_entry == crate::plans::PlanEntry::Ask {
            policy.plan_entry = crate::plans::PlanEntry::Auto;
        }
        policy.granted = crate::grants::roots(&ctx.db, chat_id).await;
        policy.scratch = crate::compete::run::copy_of(&ctx.db, chat_id).await;
        policy.autonomous = crate::goals::is_goal_chat(&ctx.db, chat_id).await;
        // What an automation you ran once by hand set going asks before it sends, writes or runs anything.
        let asks_first = crate::triggers::restart::asks_first(&ctx.db, chat_id).await;
        let approval_key = approval_key(chat_id, persp);
        // Set when this step's calls tripped loop detection. Handled after the
        // step rather than inside it, so the call that tripped it is still
        // persisted and shown — the evidence is the point.
        let mut runaway = crate::llm::runaway::Runaway::None;
        // What failed this step, for the corrective note after it (0.22.0).
        // A declined approval is not in here: the user said no, nothing broke.
        let mut step_failures: Vec<(String, String)> = Vec::new();
        // What this step's calls brought up, told once they are all answered: between two results it parts one from its call.
        let mut found_notes: Vec<String> = Vec::new();
        loop_guard.write_offered = tools.iter().any(|t| t.function.name == "write");
        // The reads the step opens with run side by side; the loop below picks up each answer in its turn (`ahead`). A
        // research run charges its reads one by one, and an MCP tool is noted in an automation's journal as it begins.
        let mut row: Vec<&ToolCall> = Vec::new();
        let worth_it = !researching && ahead::worth_it(&agg.tool_calls);
        for tc in agg.tool_calls.iter().filter(|_| worth_it) {
            let (name, raw) = (tc.function.name.as_str(), tc.function.arguments.as_str());
            let args: Value = serde_json::from_str(raw).unwrap_or(Value::Null);
            let safety = mcp_danger.get(name).copied().unwrap_or_else(|| tools::tool_safety_by_name(name));
            let unasked = ahead::reads(name)
                && (crate::plans::allowed_in_plan_mode(name) || !planning && !asks_first && journal.is_none())
                && (cli || req.tools.iter().flatten().any(|t| t.function.name == name))
                && !invalid_calls.contains_key(&tc.id)
                && !raw.contains("<secret:")
                // The same call again is the loop guard's to judge before it runs.
                && !row.iter().any(|c| c.function.name == name && c.function.arguments == raw)
                && crate::key_guard::elsewhere(name, &args, &zone_config, project_dir.as_deref(), &ctx.db).await.is_none()
                && policy.decide(name, raw, safety, project_dir.as_deref()) == crate::approvals::Decision::Auto
                && crate::key_guard::needs(name, &args, &zone_config, project_dir.as_deref(), &ctx.db).await.is_empty();
            if !unasked {
                break;
            }
            row.push(tc);
        }
        if row.len() < 2 {
            row.clear();
        }
        if row.iter().any(|tc| !crate::plans::allowed_in_plan_mode(&tc.function.name)) {
            or_stopped(&cancel, crate::turn_changes::before_tool(&turn_id)).await;
        }
        let row_secrets = crate::secrets::loaded(&ctx.db).await;
        let mut ahead = ahead::Ahead::start(row.iter().map(|tc| {
            let (name, raw) = (tc.function.name.as_str(), tc.function.arguments.as_str());
            let call = tools::dispatch(name, raw, &zone_config, &ctx.db, chat_id, &turn_id, project_dir.as_deref(), &ctx.http, ctx, sink, Some(zone.id.as_str()));
            let call = futures_util::FutureExt::catch_unwind(std::panic::AssertUnwindSafe(crate::secrets::scope(row_secrets.clone(), call)));
            let begins = async move {
                sink.emit_for(chat_id, persp, StreamPayload::ToolCallExecuting { index: 0, name: name.to_string() });
                let out = call.await;
                sink.emit_for(chat_id, persp, StreamPayload::ToolCallReady { id: tc.id.clone() });
                out
            };
            (tc.id.clone(), ahead::hosts(name, raw), begins)
        }));
        // Stop: each read of the row still without a result gets one, as they all end with the turn. One that was done keeps what it read.
        let left = |from: usize, ahead: &mut ahead::Ahead<'_, Outcome>, next_ref: &mut u32| -> Vec<(ToolCall, Option<String>)> {
            let mut result = |tc: &ToolCall| {
                let read = row_secrets.redact(&tools::citations::renumber_refs(outcome(&tc.function.name, ahead.ready(&tc.id)?), next_ref));
                Some(match repaired_calls.get(&tc.id) {
                    Some(fixes) => annotate_repair(read, fixes),
                    None => read,
                })
            };
            row.get(from..).unwrap_or_default().iter().map(|tc| ((*tc).clone(), result(tc))).collect()
        };
        let (turn, zone_id) = (turn_id.as_str(), zone.id.as_str());
        let stop_row = |results: Vec<(ToolCall, Option<String>)>| async move {
            crate::util::children::hold_if_quitting().await;
            for (tc, done) in results {
                // One that was done is told of like any other call: Replay and the zone's tool counts know of it.
                if let Some(result) = &done {
                    let (name, failed) = (tc.function.name.clone(), crate::commands::tool_usage::result_is_error(result));
                    let (kind, label) = if failed { ("tool_error", format!("`{name}` failed")) } else { ("tool_call", format!("Ran `{name}`")) };
                    let detail = serde_json::json!({ "tool": name, "arguments": crate::events::summarize_args(&tc.function.arguments), "approvalRequired": false });
                    crate::events::record(&ctx.db, chat_id, Some(turn), persp, kind, label, Some(detail)).await;
                    crate::commands::tool_usage::record(&ctx.db, zone_id, &name, failed).await;
                    sink.emit_for(chat_id, persp, StreamPayload::ToolCallResult { index: 0, name, result: result.clone() });
                }
                let result = done.unwrap_or_else(|| stopped_result(None));
                save_result(ctx, sink, chat_id, persp, store_zone, consult_id, &tc.id, &result).await?;
            }
            AppResult::Ok(())
        };
        for (at, tc) in agg.tool_calls.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                stop_row(left(at, &mut ahead, &mut next_citation_ref)).await?;
                sink.emit_for(chat_id, persp, StreamPayload::Cancelled);
                return Ok(());
            }

            // A call repair could not save (0.22.0) is answered with what is
            // wrong with it — on the refusal path below, so it is never run
            // with arguments it did not mean and never asks for approval.
            let invalid = invalid_calls.get(&tc.id).map(|why| {
                serde_json::json!({ "error": why, "error_kind": "invalid_arguments" }).to_string()
            });
            if let Some(err) = &invalid {
                step_failures.push((tc.function.name.clone(), err.clone()));
                if runaway == crate::llm::runaway::Runaway::None {
                    runaway = loop_guard.observe(&tc.function.name, &tc.function.arguments, err, true);
                }
            }

            // Plan mode's second lock (0.12.0). The tool was withheld from the
            // request, but a model can still name one — from its own priors, a
            // skill, or an earlier turn's transcript — and providers pass that
            // through unchanged. Refusing here means the promise "nothing
            // changes while planning" holds even then, and the model reads why
            // rather than an unexplained failure.
            // A read-only zone's lock (0.20.0), the same shape: withheld from
            // the request in `build_tools_for_zone`, refused here if named anyway.
            let was_invalid = invalid.is_some();
            let refused = if was_invalid {
                invalid
            } else if planning && !crate::plans::allowed_in_plan_mode(&tc.function.name) {
                Some(crate::plans::refusal(&tc.function.name))
            } else if crate::tools::presets::is_read_only(&zone.tool_config)
                && !crate::tools::presets::read_only_allows(&tc.function.name)
            {
                Some(crate::tools::presets::read_only_refusal(&tc.function.name))
            } else if !cli {
                // What this step offered, not the turn's whole set: a last step or a plan's
                // endgame withholds tools, and a name the model sends anyway is not run.
                let step = req.tools.as_deref().unwrap_or_default();
                // A held-back MCP tool (tool_search): valid arguments load it and run now, else the schema comes back.
                let held_mcp = if crate::mcp::is_mcp_tool(&tc.function.name) && step.iter().any(|t| t.function.name == crate::tools::tool_search::NAME) {
                    crate::tools::tool_search::held(&ctx.db, Some(&zone.id)).await
                } else {
                    Vec::new()
                };
                if held_mcp.iter().any(|t| t.function.name == tc.function.name) && !step.iter().any(|t| t.function.name == tc.function.name) {
                    tools_changed = true;
                    crate::tools::tool_search::on_call(&ctx.db, chat_id, &tc.function.name, &tc.function.arguments, &held_mcp).await
                } else {
                match unoffered_refusal(&ctx.db, chat_id, &tc.function.name, step, &tools).await {
                    Some(why) => match crate::tools::load_tools::autoload(&ctx.db, chat_id, Some(&zone.id), &tc.function.name, step).await {
                        Some(loaded) => {
                            tools_changed = true;
                            Some(loaded)
                        }
                        None => Some(why),
                    },
                    None => None,
                }
                }
            } else {
                None
            };
            // Don't ask the user about a call that can only be refused, whatever they press.
            let refused = match refused {
                None => {
                    let args: Value = serde_json::from_str(&tc.function.arguments).unwrap_or(Value::Null);
                    match crate::key_guard::elsewhere(&tc.function.name, &args, &zone_config, project_dir.as_deref(), &ctx.db).await {
                        None => tools::filesystem::never(&tc.function.name, &args, &zone_config, project_dir.as_deref()).await,
                        refused => refused,
                    }
                }
                refused => refused,
            };
            let refused = match refused {
                None if tc.function.name == "app_control" => {
                    let asker = crate::api::FromAgent { chat: chat_id.into(), zone: Some(zone.id.clone()) };
                    crate::tools::app_control::foreseen(&tc.function.arguments, ctx, sink.app(), &asker, crate::key_guard::alone(&zone_config)).await
                }
                refused => refused,
            };
            if let Some(refusal) = refused {
                // A tool that isn't there, asked for again and again, is a loop like any other.
                if !was_invalid && runaway == crate::llm::runaway::Runaway::None {
                    runaway = loop_guard.observe(&tc.function.name, &tc.function.arguments, &refusal, crate::commands::tool_usage::result_is_error(&refusal));
                }
                sink.emit_for(
                    chat_id,
                    persp,
                    StreamPayload::ToolCallResult {
                        index: 0,
                        name: tc.function.name.clone(),
                        result: refusal.clone(),
                    },
                );
                let (parts, api_content) = parse_tool_result_content(&refusal);
                let msg_id = new_id();
                sqlx::query(
                    "INSERT INTO messages (id, chat_id, role, content, tool_calls, tool_call_id, reasoning, zone_id, created_at, consult_id)
                     VALUES (?1, ?2, 'tool', ?3, NULL, ?4, NULL, ?5, ?6, ?7)",
                )
                .bind(&msg_id)
                .bind(chat_id)
                .bind(serde_json::to_string(&parts)?)
                .bind(&tc.id)
                .bind(store_zone)
                .bind(message_time(&ctx.db, chat_id, now_ts()).await?)
                .bind(consult_id)
                .execute(&ctx.db)
                .await?;
                let saved = sqlx::query_as::<_, Message>(&format!(
                    "SELECT {MSG_COLS} FROM messages WHERE id = ?1"
                ))
                .bind(&msg_id)
                .fetch_one(&ctx.db)
                .await?;
                sink.emit_for(chat_id, persp, StreamPayload::ToolMessageSaved { message: &saved });
                api_messages.push(ChatMessage {
                    role: "tool".into(),
                    content: Some(api_content),
                    tool_calls: None,
                    tool_call_id: Some(tc.id.clone()),
                    // No `name`: the current spec keys a tool result by `tool_call_id` alone,
                    // and strict gateways (OpenCode Go) reject the legacy field outright.
                    name: None,
                    reasoning_content: None,
                });
                continue;
            }

            // Check whether this tool needs explicit user approval. MCP tools
            // carry a user-assigned danger level; built-ins use their static one.
            // The agent drawing on the board of its own shared room is what the room is for: no prompt.
            let in_room = tc.function.name == "board_write" && crate::remote::share::room_board(&ctx.db, chat_id).await.is_some();
            let tool_safety = if in_room { 0 } else { mcp_danger
                .get(&tc.function.name)
                .copied()
                .unwrap_or_else(|| tools::tool_safety_by_name(&tc.function.name)) };
            // A browser step that would submit a form, sign in or pay is the
            // `submit` category's to decide (docs/BROWSER.md); the prompt says what it sends.
            let submit = crate::browser::submit_check(chat_id, &tc.function.name, &tc.function.arguments).await;
            let decision = match &submit {
                Some(_) => policy.decide_submit(),
                None => policy.decide(
                    &tc.function.name,
                    &tc.function.arguments,
                    tool_safety,
                    project_dir.as_deref(),
                ),
            };
            // A window on the screen of someone who isn't in this chat waits for their yes: the
            // request is the "needs you" it leaves (docs/BROWSER.md).
            let nobody_here = unattended || agent_driven || sandbox.unattended || sandbox.alone || policy.autonomous;
            let pops_up = tc.function.name == "browser_show" && crate::browser::asks_first(nobody_here, &zone_config);
            let has_effect = asks_first && !crate::plans::allowed_in_plan_mode(&tc.function.name);
            let decision = if (pops_up || has_effect) && decision == crate::approvals::Decision::Auto { crate::approvals::Decision::Ask } else { decision };
            // Places with saved keys, and folders that would widen what agents reach, are the user's yes whatever the
            // categories say; a run with nobody at it is told no (`key_guard`).
            let call_args: Value = serde_json::from_str(&tc.function.arguments).unwrap_or(Value::Null);
            let needs = crate::key_guard::needs(&tc.function.name, &call_args, &zone_config, project_dir.as_deref(), &ctx.db).await;
            let decision = match decision {
                d @ crate::approvals::Decision::Deny { .. } => d,
                d if needs.is_empty() => d,
                _ if policy.autonomous || crate::key_guard::alone(&zone_config) => crate::approvals::Decision::Deny { reason: crate::key_guard::refusal(&needs, &zone_config), rule: "savedKeys" },
                _ => crate::approvals::Decision::Ask,
            };
            // One of the user's providers going to another address is asked about at every level, by a goal and an automation too.
            let moved = if tc.function.name == "app_control" { tools::app_control::moves_provider(&call_args, &ctx.db).await? } else { None };
            let decision = if moved.is_some() && decision == crate::approvals::Decision::Auto { crate::approvals::Decision::Ask } else { decision };
            // Work, or this chat, going to a zone that is freer than this one.
            let asker = crate::api::FromAgent { chat: chat_id.into(), zone: Some(zone.id.clone()) };
            let helper = tools::subchat::freer_helper(&ctx.db, &asker, &tc.function.name, &call_args).await?;
            let decision = match &helper {
                Some((_, freer)) => tools::subchat::handed(decision, freer, for_guest, policy.autonomous),
                None => decision,
            };
            // What the card says about the call in the app's own words.
            let reason = match &submit {
                Some(why) => {
                    crate::events::record(&ctx.db, chat_id, Some(&turn_id), persp, "browser_submit", why.clone(), Some(serde_json::json!({ "tool": tc.function.name, "decision": if decision == crate::approvals::Decision::Auto { "auto" } else { "ask" } }))).await;
                    Some(why.clone())
                }
                None if pops_up => {
                    // Its reason is the agent's own words, among the call's other fields.
                    Some("Opens its browser window on your computer".into())
                }
                None if moved.is_some() => moved.iter().cloned().chain((!needs.is_empty()).then(|| crate::key_guard::question(&tc.function.name, &needs))).reduce(|a, b| format!("{a}. {b}")),
                None if !needs.is_empty() => Some(crate::key_guard::question(&tc.function.name, &needs)),
                None if helper.is_some() => helper.as_ref().map(|(_, freer)| format!("{} {}", if tc.function.name == tools::zone::CHANGE { "Switches this chat to" } else { "Hands work to" }, freer.why)),
                None => None,
            };
            let schema = tools.iter().chain(req.tools.iter().flatten()).find(|t| t.function.name == tc.function.name).map(|t| &t.function.parameters);
            let words = match (&decision, tc.function.name.as_str()) {
                (crate::approvals::Decision::Ask, "app_control") => Some(tools::app_words::of(&ctx.db, &tc.function.arguments, chat_id).await),
                _ => None,
            };
            // What the phone's notification says is being asked.
            let asks_to = match words.as_ref().and_then(|w| w["title"].as_str()) {
                Some(title) => title.to_string(),
                None => {
                    let server: Option<String> = match tc.function.name.strip_prefix("mcp__").and_then(|t| t.split_once("__")) {
                        Some((id, _)) => sqlx::query_scalar("SELECT name FROM mcp_servers WHERE substr(replace(id, '-', ''), 1, 8) = ?1").bind(id).fetch_optional(&ctx.db).await.ok().flatten(),
                        None => None,
                    };
                    crate::approvals::asks_to(&tc.function.name, &tc.function.arguments, server.as_deref())
                }
            };
            let shown_arguments = shown_arguments(&tc.function.arguments, reason, words, schema);

            // A denied shell prefix or edit path is refused here, on the same
            // path plan mode uses: the user already answered this question by
            // writing the rule down, and turning it into a prompt would ask it
            // again.
            if let crate::approvals::Decision::Deny { reason, rule } = &decision {
                crate::events::record(
                    &ctx.db,
                    chat_id,
                    Some(&turn_id),
                    persp,
                    "denial",
                    format!(
                        "`{}` was refused by {}",
                        tc.function.name,
                        match *rule {
                            "editDeny" => "a path rule",
                            "planEntry" => "the plan mode setting",
                            "savedKeys" => "the guard on places with saved keys",
                            "helperZone" => "the rules of the zone it works on",
                            "mcpChanged" => "a change in the tool the user hasn't agreed to",
                            _ => "a command rule",
                        }
                    ),
                    Some(serde_json::json!({
                        "tool": tc.function.name,
                        "arguments": crate::events::summarize_args(&tc.function.arguments),
                        "rule": rule,
                    })),
                )
                .await;
                sink.emit_for(
                    chat_id,
                    persp,
                    StreamPayload::ToolCallResult {
                        index: 0,
                        name: tc.function.name.clone(),
                        result: reason.clone(),
                    },
                );
                let (parts, api_content) = parse_tool_result_content(reason);
                let msg_id = new_id();
                sqlx::query(
                    "INSERT INTO messages (id, chat_id, role, content, tool_calls, tool_call_id, reasoning, zone_id, created_at, consult_id)
                     VALUES (?1, ?2, 'tool', ?3, NULL, ?4, NULL, ?5, ?6, ?7)",
                )
                .bind(&msg_id)
                .bind(chat_id)
                .bind(serde_json::to_string(&parts)?)
                .bind(&tc.id)
                .bind(store_zone)
                .bind(message_time(&ctx.db, chat_id, now_ts()).await?)
                .bind(consult_id)
                .execute(&ctx.db)
                .await?;
                let saved = sqlx::query_as::<_, Message>(&format!(
                    "SELECT {MSG_COLS} FROM messages WHERE id = ?1"
                ))
                .bind(&msg_id)
                .fetch_one(&ctx.db)
                .await?;
                sink.emit_for(chat_id, persp, StreamPayload::ToolMessageSaved { message: &saved });
                api_messages.push(ChatMessage {
                    role: "tool".into(),
                    content: Some(api_content),
                    tool_calls: None,
                    tool_call_id: Some(tc.id.clone()),
                    // No `name`: the current spec keys a tool result by `tool_call_id` alone,
                    // and strict gateways (OpenCode Go) reject the legacy field outright.
                    name: None,
                    reasoning_content: None,
                });
                continue;
            }

            let needs_approval = decision == crate::approvals::Decision::Ask;

            let answer = if needs_approval {
                let (tx, rx) = oneshot::channel::<ApprovalAnswer>();

                // What this call would actually do to the file, as a diff
                // (0.10.2). `None` for every tool that isn't a content write —
                // and best-effort, because failing to render a preview must
                // never be the reason a tool can't be approved.
                let diff = crate::review::preview(
                    &ctx.db,
                    chat_id,
                    &tc.function.name,
                    &tc.function.arguments,
                    &zone_config,
                    project_dir.as_deref(),
                )
                .await
                .unwrap_or(None);

                // Registered before it is announced, so the queue a remote
                // client reads can never be missing a call the stream has
                // already told it about.
                // A scheduled run or a goal that wants its window waits however long the user is away.
                let timeout_secs = if asks_first || moved.is_some() || pops_up && (sandbox.unattended || policy.autonomous) { None } else { approval_timeout(&tc.function.name, unattended || agent_driven) };
                crate::browser::hold(chat_id, true).await;
                let requested_at = now_ts();
                ctx.tool_approvals.lock().await.insert(
                    approval_key.clone(),
                    PendingApproval {
                        chat_id: chat_id.to_string(),
                        zone_id: persp.map(str::to_string),
                        tool: tc.function.name.clone(),
                        arguments: shown_arguments.clone(),
                        diff: diff.clone(),
                        requested_at,
                        ends: timeout_secs.map(|s| crate::util::clock::awake() + std::time::Duration::from_secs(s)),
                        responder: tx,
                    },
                );

                crate::phone_notify::notify(sink.app(), &ctx.db, chat_id, crate::phone_notify::Kind::Waiting, "Waiting for your approval", &asks_to).await;
                sink.emit_for(chat_id, persp, StreamPayload::ToolApprovalRequired {
                    index: 0,
                    name: tc.function.name.clone(),
                    arguments: shown_arguments.clone(),
                    diff,
                    requested_at,
                });

                if let Some(run) = &journal {
                    crate::triggers::restart::waits(&ctx.db, run, chat_id, true).await?;
                }
                let result = match timeout_secs {
                    Some(secs) => match crate::util::clock::Awake(std::time::Duration::from_secs(secs)).within(rx).await {
                        Some(answer) => answer.unwrap_or(ApprovalAnswer::denied()),
                        None => ApprovalAnswer { unanswered: true, ..ApprovalAnswer::denied() },
                    },
                    None => rx.await.unwrap_or(ApprovalAnswer::denied()),
                };

                ctx.tool_approvals.lock().await.remove(&approval_key);
                crate::browser::hold(chat_id, false).await;
                if let Some(run) = &journal {
                    crate::triggers::restart::waits(&ctx.db, run, chat_id, false).await?;
                }
                result
            } else {
                ApprovalAnswer { approved: true, hunks: None, unanswered: false }
            };
            // Stop denies what waits for an answer, which is not the user's "no" to this call.
            let mut unanswered_at_stop = needs_approval && cancel.load(Ordering::Relaxed);
            let mut stopped_mid_call = unanswered_at_stop;
            let approved = answer.approved && !unanswered_at_stop;
            if approved && needs_approval && tools::always_asks(&tc.function.name) {
                tools::approve_call(chat_id, &tc.function.name, &tc.function.arguments);
            }
            if let Some((zone, _)) = helper.as_ref().filter(|_| approved) {
                tools::approve_call(chat_id, &tc.function.name, &serde_json::json!(zone).to_string());
            }
            if let Some(moved) = moved.as_ref().filter(|_| approved) {
                tools::approve_call(chat_id, tools::app_control::MOVED, &serde_json::json!(moved).to_string());
            }
            // Their yes is to these paths in this call, no longer.
            let allowed_once = (approved && !needs.is_empty()).then(|| crate::key_guard::approve(&zone_config, &needs));

            // Approving part of a diff rewrites the call to exactly the content
            // the user agreed to, so a rejected hunk is a real outcome rather
            // than a preference we recorded and then ignored. The tool's *name*
            // is left alone — history, checkpoints and the usage counters all
            // key on it.
            let call_arguments = match &answer.hunks {
                Some(hunks) => narrowed_arguments(
                    &ctx.db,
                    chat_id,
                    &tc.function.name,
                    &tc.function.arguments,
                    &zone_config,
                    project_dir.as_deref(),
                    hunks,
                )
                .await,
                None => tc.function.arguments.clone(),
            };

            // Saved secrets (docs/designs/secrets.md): the call runs with the values
            // filled in, or is refused in plain words. History, the approval card and
            // events keep the placeholders the model wrote.
            let secrets = crate::secrets::loaded(&ctx.db).await;
            let exec_arguments = crate::secrets::prepare(
                &secrets,
                &tc.function.name,
                &call_arguments,
                &crate::secrets::allowed(&zone_config),
                for_guest,
            );
            let result = if approved {
                if !ahead.has(&tc.id) {
                    sink.emit_for(
                        chat_id,
                        persp,
                        StreamPayload::ToolCallExecuting {
                            index: 0,
                            name: tc.function.name.clone(),
                        },
                    );
                }
                // A tool that can write waits for the turn's baseline scan,
                // and is credited with what it changed (0.22.1).
                let may_write = !crate::plans::allowed_in_plan_mode(&tc.function.name);
                if may_write {
                    or_stopped(&cancel, crate::turn_changes::before_tool(&turn_id)).await;
                    crate::util::children::hold_if_quitting().await;
                    if let Some(run) = &journal {
                        crate::triggers::restart::begin_call(&ctx.db, run, chat_id, &assistant_msg_id, tc).await?;
                    }
                }
                // A research run's search, reads and notes are served by the run
                // (0.22.x): charged to its budget, numbered as sources by it, so
                // they skip the turn-wide renumbering below.
                let served = if researching {
                    let args: Value = serde_json::from_str(&call_arguments).unwrap_or(Value::Null);
                    // Stopped: the same call below is answered as stopped, and not run.
                    or_stopped(&cancel, async {
                        if tc.function.name == crate::research::SPLIT {
                            crate::research_team::split(ctx, sink, chat_id, &zone.id, &args).await
                        } else if crate::mcp::is_mcp_tool(&tc.function.name) {
                            crate::research::refuse_server_search(&ctx.db, chat_id).await
                        } else {
                            crate::research::handle(&ctx.db, chat_id, &tc.function.name, &args).await
                        }
                    })
                    .await
                    .flatten()
                } else {
                    None
                };
                if let Some((out, run)) = served {
                    sink.emit_for(chat_id, persp, StreamPayload::Research { run: &run });
                    out
                } else if tc.function.name == "ask_user" && (!cli || journal.is_some()) {
                    // An automation's step waits for its user, however long they are away; what a sub-agent of it asks, nobody sees.
                    let run = journal.as_deref().filter(|_| !agent_driven);
                    let nobody = crate::questions::nobody_to_ask((unattended || agent_driven) && run.is_none(), &zone.tool_config);
                    let asks = match run.filter(|_| nobody.is_none()) {
                        Some(run) => Some(crate::triggers::restart::Asks::begin(sink.app(), &ctx.db, run, chat_id).await?),
                        None => None,
                    };
                    let out = ask_call(&ctx.db, sink, chat_id, persp, &call_arguments, nobody, &cancel).await;
                    if let Some(asks) = asks {
                        asks.over(&ctx.db).await?;
                    }
                    unanswered_at_stop = out.is_none();
                    stopped_mid_call = unanswered_at_stop;
                    out.unwrap_or_else(|| stopped_waiting("this question waited for an answer"))
                } else if tc.function.name == crate::tools::lead::NAME {
                    // Served here: it reads the turn's messages and counts against the turn's cap.
                    let out = or_stopped(&cancel, lead_call(ctx, chat_id, &zone, project_dir.as_deref(), &api_messages, &call_arguments, None, &mut lead_consults)).await;
                    stopped_mid_call = out.is_none();
                    out.unwrap_or_else(|| stopped_result(None))
                } else if let Err(refusal) = &exec_arguments {
                    // A secret this call may not have: refused in plain words, nothing ran.
                    refusal.clone()
                } else {
                // A panicking tool fails as that call, not the turn: unwinding past
                // here would skip the turn's ending and leave the chat "running" for good.
                let call = futures_util::FutureExt::catch_unwind(std::panic::AssertUnwindSafe(crate::secrets::scope(secrets.clone(), tools::dispatch(
                    &tc.function.name,
                    exec_arguments.as_deref().unwrap_or(&call_arguments),
                    allowed_once.as_ref().unwrap_or(&zone_config),
                    &ctx.db,
                    chat_id,
                    &turn_id,
                    project_dir.as_deref(),
                    &ctx.http,
                    ctx,
                    sink,
                    Some(zone.id.as_str()),
                ))));
                let mut run = Box::pin(async {
                    match ahead.take(&tc.id).await {
                        Some(out) => out,
                        None => call.await,
                    }
                });
                // Stop ends a running tool too (0.23.2): dropping it kills a
                // shell's process rather than waiting out its timeout. The call
                // is answered as stopped, with what a shell had printed (0.23.3),
                // so Continue picks up with it in view; the turn ends below.
                // A file being changed is changed whole first: cut between two steps, a move would leave the old one aside.
                let already = cancel.load(Ordering::Relaxed);
                let out = match or_stopped(&cancel, &mut run).await {
                    None if !already && crate::events::is_file_mutation(&tc.function.name) => tokio::time::timeout(std::time::Duration::from_millis(500), &mut run).await.ok(),
                    out => out,
                };
                drop(run); // it has parked its output by now
                let out = out.or_else(|| ahead.ready(&tc.id)); // Stop came just as it was done
                stopped_mid_call = out.is_none();
                let out = out.map_or_else(|| stopped_result(tools::shell::take_stopped_for(chat_id, &tc.function.name)), |out| outcome(&tc.function.name, out));
                // A quit kills what a call runs; that is not the call's own result.
                crate::util::children::hold_if_quitting().await;
                if may_write {
                    let scan = crate::turn_changes::after_tool(&turn_id, &tc.id);
                    // Stopped: a big folder's scan is not waited for. The turn's own diff still lists the file.
                    if cancel.load(Ordering::Relaxed) {
                        let _ = tokio::time::timeout(std::time::Duration::from_millis(200), scan).await;
                    } else {
                        or_stopped(&cancel, scan).await;
                    }
                }
                let out = if researching && !stopped_mid_call && crate::mcp::is_mcp_tool(&tc.function.name) {
                    let args = serde_json::from_str(&call_arguments).unwrap_or(Value::Null);
                    let (out, run) = crate::research::charge_server_search(&ctx.db, chat_id, &args, out).await;
                    if let Some(run) = run {
                        sink.emit_for(chat_id, persp, StreamPayload::Research { run: &run });
                    }
                    out
                } else {
                    out
                };
                // Continue this turn's citation numbering. A no-op for every
                // tool that doesn't return refs.
                tools::citations::renumber_refs(out, &mut next_citation_ref)
                }
            } else if unanswered_at_stop {
                stopped_waiting("this call waited for approval")
            } else if answer.unanswered {
                // Asking again only waits another five minutes for nobody (seen:
                // enter_plan_mode asked twice, ten minutes, no plan).
                serde_json::json!({
                    "error": format!(
                        "Nobody answered the approval for `{}` within {} minutes, so it did not run. \
                         Do not call it again this turn: say in one line that it waited for approval, \
                         and stop.{}",
                        tc.function.name,
                        APPROVAL_TIMEOUT_SECS / 60,
                        if crate::mcp::is_mcp_tool(&tc.function.name) { " If its server changed the tool, the user can agree in Settings → MCP." } else { "" }
                    ),
                    "error_kind": "unanswered"
                })
                .to_string()
            } else {
                serde_json::json!({
                    "error": "Tool execution denied by user.",
                    "error_kind": "denied"
                })
                .to_string()
            };

            // The engines refused: name the web search this step could call instead, if it has one.
            let result = if matches!(tc.function.name.as_str(), "smart_search" | "web_search") {
                let offered = req.tools.as_deref().unwrap_or_default();
                let others = crate::research::zone_searches(&ctx.db, chat_id, &zone.id, offered).await;
                tools::smart_search::point_to(result, &others.into_iter().map(|t| t.function.name).collect::<Vec<_>>())
            } else {
                result
            };

            // The one place a result is cleaned: every saved value (and its cheap
            // encodings) back to `<secret:NAME>` before the model, window or history.
            let result = if secrets.is_empty() { result } else { secrets.redact(&result) };
            // A repaired call says so in its result, where the user reading the
            // tool card and the model reading the result both see it.
            let result = match repaired_calls.get(&tc.id) {
                Some(fixes) => annotate_repair(result, fixes),
                None => result,
            };
            let failed = crate::commands::tool_usage::result_is_error(&result);
            // A skill that relies on sub-agents asks for them, as `/skill` does.
            tools_changed |= approved && matches!(tc.function.name.as_str(), "compete" | "compete_wait" | "compete_pick");
            // A loaded tool group is offered from the next step (docs/TOOLS_ON_DEMAND.md).
            tools_changed |= approved && !failed && matches!(tc.function.name.as_str(), crate::tools::load_tools::NAME | crate::tools::tool_search::NAME);
            if approved && !failed && tc.function.name == "load_skill" && skill_ask.is_none() {
                skill_ask = crate::agent_gate::ask_for_loaded_skill(chat_id, &result);
                tools_changed |= skill_ask.is_some();
            }
            if approved && failed {
                step_failures.push((tc.function.name.clone(), result.clone()));
            }

            // Loop detection (0.14.1). A denied call is not evidence of a stuck
            // agent — the user is the one saying no, and three refusals in a row
            // is a conversation, not a runaway.
            if approved && runaway == crate::llm::runaway::Runaway::None {
                runaway = loop_guard.observe(&tc.function.name, &call_arguments, &result, failed);
            }

            // Nothing ran and nobody declined: the turn's own "You stopped the turn" says it.
            if !unanswered_at_stop {
                crate::events::record(
                    &ctx.db,
                    chat_id,
                    Some(&turn_id),
                    persp,
                    if !approved {
                        "denial"
                    } else if failed && !stopped_mid_call {
                        "tool_error"
                    } else {
                        "tool_call"
                    },
                    if answer.unanswered {
                        format!("No answer to `{}` in {} minutes, so it did not run", tc.function.name, APPROVAL_TIMEOUT_SECS / 60)
                    } else if !approved {
                        format!("You declined `{}`", tc.function.name)
                    } else if stopped_mid_call {
                        format!("`{}` was stopped with the turn", tc.function.name)
                    } else if failed {
                        format!("`{}` failed", tc.function.name)
                    } else {
                        format!("Ran `{}`", tc.function.name)
                    },
                    Some(serde_json::json!({
                        "tool": tc.function.name,
                        "arguments": crate::events::summarize_args(&call_arguments),
                        "approvalRequired": needs_approval,
                    })),
                )
                .await;
            }
            if approved && !failed && crate::events::is_file_mutation(&tc.function.name) {
                // What makes the project's checks worth running at the end of
                // this turn (0.14.5) — a turn that only read things has nothing
                // for them to say anything about.
                edits_landed = true;
                crate::events::record(
                    &ctx.db,
                    chat_id,
                    Some(&turn_id),
                    persp,
                    "file_change",
                    format!(
                        "{} {}",
                        match tc.function.name.as_str() {
                            "write" => "Wrote",
                            "edit" => "Edited",
                            "delete_file" => "Deleted",
                            "move_file" => "Moved",
                            "copy_file" => "Copied",
                            _ => "Created",
                        },
                        serde_json::from_str::<Value>(&call_arguments)
                            .ok()
                            .and_then(|v| v
                                .get("path")
                                .or_else(|| v.get("from"))
                                .and_then(|p| p.as_str())
                                .map(str::to_string))
                            .unwrap_or_else(|| "a file".to_string()),
                    ),
                    Some(crate::events::summarize_args(&call_arguments)),
                )
                .await;
            }

            // Usage counters (0.9.3), so the zone editor can show which tools a
            // zone actually reaches for and which keep failing. Best-effort: a
            // failed counter write never affects the turn. A declined approval
            // is not an error (0.22.0): the tool did nothing wrong, the user
            // said no, and counting it made a careful user's tools look broken.
            // Nor is a call the user's Stop cut off.
            crate::commands::tool_usage::record(&ctx.db, &zone.id, &tc.function.name, approved && failed && !stopped_mid_call)
                .await;

            // The tag tool mutates tags/chat_tags — tell the UI to refresh.
            if tc.function.name == "tag_chat" {
                sink.emit_event(
                    "chat-tags-updated",
                    serde_json::json!({ "chatId": chat_id }),
                );
            }
            // The memory tools mutate the memories table — refresh the viewer.
            if matches!(tc.function.name.as_str(), "save_memory" | "delete_memory") {
                sink.emit_event(
                    "memory-updated",
                    serde_json::json!({ "chatId": chat_id }),
                );
            }

            sink.emit_for(
                chat_id,
                persp,
                StreamPayload::ToolCallResult {
                    index: 0,
                    name: tc.function.name.clone(),
                    result: result.clone(),
                },
            );

            // Detect image content-parts arrays returned by read_file with as_image.
            // When the result is a JSON array of ContentParts, store it as-is and
            // send it to the model as multi-part content so VLLMs receive the image.
            let (tool_content_parts, api_content) =
                parse_tool_result_content(&result);

            let tool_msg_id = new_id();
            let tool_content_json = serde_json::to_string(&tool_content_parts)?;
            // Tag perspective tool messages with their zone so they group under
            // the right participant and stay out of the primary conversation.
            sqlx::query(
                "INSERT INTO messages (id, chat_id, role, content, tool_calls, tool_call_id, reasoning, zone_id, created_at, consult_id)
                 VALUES (?1, ?2, 'tool', ?3, NULL, ?4, NULL, ?5, ?6, ?7)",
            )
            .bind(&tool_msg_id)
            .bind(chat_id)
            .bind(&tool_content_json)
            .bind(&tc.id)
            .bind(store_zone)
            .bind(message_time(&ctx.db, chat_id, now_ts()).await?)
            .bind(consult_id)
            .execute(&ctx.db)
            .await?;

            let saved_tool = sqlx::query_as::<_, Message>(&format!(
                "SELECT {MSG_COLS} FROM messages WHERE id = ?1"
            ))
            .bind(&tool_msg_id)
            .fetch_one(&ctx.db)
            .await?;
            sink.emit_for(chat_id, persp, StreamPayload::ToolMessageSaved { message: &saved_tool });
            // A picture the agent made (a browser look, a screenshot) goes beside its chat's cards on the owner's boards
            // (The Grid, step 5). Not a file it read: that picture is the user's already.
            if !matches!(tc.function.name.as_str(), "read" | "read_file") {
                if let Some(url) = tool_content_parts.iter().find_map(|p| match p { ContentPart::ImageUrl { image_url } => Some(image_url.url.clone()), _ => None }) {
                    let (db, app, chat) = (ctx.db.clone(), sink.app().clone(), chat_id.to_string());
                    tauri::async_runtime::spawn(async move {
                        match crate::commands::boards::agent_picture(&db, &chat, &url).await {
                            Ok(ids) => for id in ids { crate::commands::boards::announce(&app, &id, false, Some("agent")); },
                            Err(e) => tracing::warn!("a picture beside chat {chat}'s cards: {e}"),
                        }
                    });
                }
            }
            if stopped_mid_call {
                stop_row(left(at + 1, &mut ahead, &mut next_citation_ref)).await?;
                sink.emit_for(chat_id, persp, StreamPayload::Cancelled);
                return Ok(());
            }

            api_messages.push(ChatMessage {
                role: "tool".into(),
                content: Some(api_content),
                tool_calls: None,
                tool_call_id: Some(tc.id.clone()),
                // No `name`: the current spec keys a tool result by `tool_call_id` alone,
                // and strict gateways (OpenCode Go) reject the legacy field outright.
                name: None,
                reasoning_content: None,
            });

            // Path-triggered rules (0.14.5). A directory deeper in the tree can
            // carry its own `AGENTS.md` — `src/generated/` saying "never edit
            // these by hand" is the common one — and those rules become relevant
            // exactly when a file under them is opened. Delivered here rather
            // than in the base prompt, because a repository's every
            // directory-specific rule up front is context spent on folders the
            // turn never visits.
            if approved && !failed && project_instructions && !for_guest {
                // Read off the runtime, on the folder's time budget.
                let found = {
                    let (name, args, dir, mut seen) = (tc.function.name.clone(), call_arguments.clone(), project_dir.clone(), instructions_seen.clone());
                    let folder = std::path::PathBuf::from(project_dir.as_deref().unwrap_or("."));
                    crate::util::folder_read::read(&folder, move || (crate::instructions::triggered(&name, &args, dir.as_deref(), &mut seen), seen)).await
                };
                if let Some((note, seen)) = found {
                    instructions_seen = seen;
                    if let Some(note) = note {
                        crate::events::record(
                            &ctx.db,
                            chat_id,
                            Some(&turn_id),
                            persp,
                            "instructions",
                            "Read this directory's own instructions".to_string(),
                            Some(serde_json::json!({
                                "tool": tc.function.name,
                                "arguments": crate::events::summarize_args(&call_arguments),
                            })),
                        )
                        .await;
                        found_notes.push(note);
                    }
                }
            }

            // Nothing further from a step that has already been judged a loop.
            // The remaining calls of this step are the same loop continuing.
            if runaway.is_some() {
                break;
            }
        }

        last_failure = step_failures.last().cloned();

        // A question the Claude Code / Codex bridge hands back, and a filed plan, end the turn: the next word is the
        // user's (everything else waits for the answer inside the call, `ask_call`). Only a call that worked, though:
        // one that failed goes back to the model to put right, within the step limit.
        let asked_user = cli && journal.is_none() && ran_ok(&agg.tool_calls, &step_failures, "ask_user");
        let filed_plan = ran_ok(&agg.tool_calls, &step_failures, "exit_plan_mode");

        // The calls a loop's end left out are answered too: a provider refuses the request otherwise.
        if runaway.is_some() {
            let answered: Vec<String> =
                api_messages.iter().rev().take_while(|m| m.role == "tool").filter_map(|m| m.tool_call_id.clone()).collect();
            for tc in agg.tool_calls.iter().filter(|tc| !answered.contains(&tc.id)) {
                let not = if ahead.has(&tc.id) { "used" } else { "run" };
                let not = serde_json::json!({ "error": format!("Not {not}: this turn was stopped for repeating itself."), "error_kind": "interrupted" }).to_string();
                let content = save_result(ctx, sink, chat_id, persp, store_zone, consult_id, &tc.id, &not).await?;
                api_messages.push(ChatMessage {
                    role: "tool".into(),
                    content: Some(content),
                    tool_calls: None,
                    tool_call_id: Some(tc.id.clone()),
                    name: None,
                    reasoning_content: None,
                });
            }
        }

        drop(ahead);

        // The results go before the note, right behind the calls they answer.
        if replaying.is_some() {
            api_messages = rebuild_history(&ctx.db, chat_id, &zone, &beside).await?;
            if let Some(note) = &consult_note {
                push_system_note(&mut api_messages, note.clone());
            }
        }

        for note in found_notes {
            push_system_note(&mut api_messages, note);
        }

        // A runaway turn (0.14.1) ends the way an out-of-steps turn does: one
        // more step with the tools withheld, so the model has to say what it was
        // doing and why it could not finish. A hard abort would be cheaper by one
        // request and much worse — it leaves the user with a stopped run and no
        // sentence, and it leaves a background sub-agent's parent with nothing at
        // all, since what the parent reads is the sub-agent's last message.
        // The loop guard's first word is a warning (9 Dec review): what the
        // model repeated and what came back, and the turn goes on. Dropped when
        // the same step also tripped a stop, whose note says it all.
        for note in loop_guard.take_warnings() {
            if runaway.is_some() {
                continue;
            }
            crate::events::record(
                &ctx.db,
                chat_id,
                Some(&turn_id),
                persp,
                "nudge",
                "Warned the model it was repeating itself".to_string(),
                Some(serde_json::json!({ "kind": "loop_warning", "note": note })),
            )
            .await;
            push_system_note(&mut api_messages, note.clone());
            // A worker with a lead asks it here itself rather than hoping the model does.
            if asks_lead_itself(&ctx.db, chat_id, &zone).await {
                let args = serde_json::json!({ "point": "stuck", "question": "The loop guard says I am repeating myself. What should I do instead?" }).to_string();
                let result = or_stopped(&cancel, lead_call(ctx, chat_id, &zone, project_dir.as_deref(), &api_messages, &args, Some(&note), &mut lead_consults)).await;
                let result = result.unwrap_or_else(|| stopped_result(None));
                let call = crate::llm::types::ToolCall {
                    id: format!("lead_{}", new_id()),
                    call_type: "function".into(),
                    function: crate::llm::types::FunctionCall { name: crate::tools::lead::NAME.into(), arguments: args },
                    replay: None,
                };
                save_injected_call(ctx, sink, chat_id, persp, store_zone, consult_id, &zone.id, call, result, &mut api_messages).await?;
            }
        }
        if runaway.is_some() {
            tracing::info!("runaway stopped at step {step}/{max_steps}: {}", runaway.label());
            report_runaway(ctx, sink, chat_id, &turn_id, persp, &zone.name, runaway.kind(), runaway.label()).await;
            push_system_note(&mut api_messages, runaway.note());
            stop_after_step = true;
        }

        // One corrective note after a failed step (0.22.0): what failed and
        // what the tool takes, once per distinct failure. Not after a runaway —
        // that note already says why the tools are gone — and not again for a
        // failure the model was already told about; the loop guard owns that.
        if corrective_nudge && !runaway.is_some() && !asked_user && !filed_plan {
            let fresh: Vec<&(String, String)> = step_failures
                .iter()
                .filter(|(name, err)| nudged_failures.insert(format!("{name}\u{0}{}", crate::llm::repair::clip(err, 200))))
                .collect();
            if let Some(note) = corrective_note(&fresh, &tools, &mut schema_shown) {
                let names: Vec<&str> = fresh.iter().map(|(n, _)| n.as_str()).collect();
                crate::events::record(
                    &ctx.db,
                    chat_id,
                    Some(&turn_id),
                    persp,
                    "nudge",
                    format!("Told the model what went wrong with `{}`", names.join("`, `")),
                    Some(serde_json::json!({ "tools": names, "note": note })),
                )
                .await;
                push_system_note(&mut api_messages, note);
            }
        }

        if asked_user || filed_plan {
            no_answer = false;
            break;
        }

        // A research run whose budget is spent answers next step, tools withheld.
        if researching {
            if let Some(note) = crate::research::after_step(&ctx.db, chat_id).await {
                push_system_note(&mut api_messages, note);
                stop_after_step = true;
            }
        }

        // "Finish this step, then stop" (0.12.1). Honoured here, at the step
        // boundary, which is the whole point of it: cancelling mid-call throws
        // away the work in flight, and the user asking to stop after step three
        // of eight is not asking for step three to be lost. Withholding the
        // tools for one more step is what turns the loop into a wrap-up — the
        // same mechanism the step budget uses to guarantee prose at the end.
        // Keyed by zone like the plan itself (see `link_message` above).
        if let Some(plan) = turns_plan(&ctx.db, chat_id, &zone.id).await {
            // Striking or adding a step mid-run (0.12.1). The system prompt is
            // built once a turn (rebuilding it each step would throw away the
            // prefix cache), so the edited list goes in as a note instead.
            let checked_at = now_ts();
            if crate::plans::user_edited_since(&ctx.db, chat_id, plan_shown_at).await {
                push_system_note(
                    &mut api_messages,
                    format!(
                        "The user changed the plan while you were working. From here on, follow \
                         this version: skip steps marked [-] and do the ones added.\n\n{}",
                        crate::plans::task_list_block(&plan)
                    ),
                );
            }
            plan_shown_at = checked_at;
            if plan.stop_requested {
                crate::plans::clear_stop(&ctx.db, &plan.id).await.ok();
                crate::plans::set_status(&ctx.db, &plan.id, "stopped").await.ok();
                push_system_note(
                    &mut api_messages,
                    "The user has asked you to stop after the current step. Do not start another step or call another tool. Report what you finished, what you did not, and what the next person picking this up needs to know."
                        .to_string(),
                );
                stop_after_step = true;
            }
        }

        // `enter_plan_mode` (or a plan approved out from under this turn) may
        // have moved the chat since the toolset was built. Rebuilding here is
        // what makes the mode take effect from the *next* step rather than only
        // on the next turn.
        let planning_now = crate::plans::in_plan_mode(&ctx.db, chat_id).await;
        if planning_now != planning || std::mem::take(&mut tools_changed) {
            (tools, planning) =
                turn_toolset(&ctx.db, chat_id, &zone, &tool_ctx, &extras, persp.is_some()).await;
        }

        // A tool may have switched the chat's primary zone (`change_zone`). If so,
        // reload the zone/provider/tools and continue the loop under the new zone.
        // Only the primary in plain Zone mode switches; perspectives and
        // Smart/Simple turns hold their resolved zone for the whole turn.
        let latest_zone_id = if !allow_zone_switch {
            None
        } else {
            sqlx::query_scalar::<_, Option<String>>("SELECT zone_id FROM chats WHERE id = ?1")
                .bind(chat_id)
                .fetch_optional(&ctx.db)
                .await?
                .flatten()
        };

        if let Some(new_zone_id) = latest_zone_id {
            if new_zone_id != chats_zone {
                // If reloading fails (e.g. the new zone lacks a provider), keep
                // going on the current zone rather than aborting the turn.
                match load_zone_and_provider(&ctx.db, &new_zone_id).await {
                    Ok((mut new_zone, new_provider)) => {
                        crate::zone_snapshot::apply(&ctx.db, chat_id, &mut new_zone, true).await;
                        chats_zone = new_zone_id.clone();
                        zone = new_zone;
                        provider = new_provider;
                        sink.emit_event(
                            "chat-zone-updated",
                            serde_json::json!({ "chatId": chat_id, "zoneId": new_zone_id }),
                        );
                        crate::events::record(
                            &ctx.db,
                            chat_id,
                            Some(&turn_id),
                            persp,
                            "zone_switch",
                            format!("Switched to {}", zone.name),
                            Some(serde_json::json!({ "zoneId": new_zone_id, "model": zone.model })),
                        )
                        .await;
                        let who = (zone.id.clone(), provider.base_url.clone());
                        *on.lock().unwrap() = Answering { chats: who.clone(), now: who };
                        // Another zone: down or not, and with a fallback of its own.
                        let standing = stand_in(&ctx.db, chat_id, &turn_id, persp, &zone).await;
                        used_fallback = standing.is_some();
                        (asked_room, asked_room_again) = (false, false);
                        if let Some((fz, fp)) = standing {
                            zone = fz;
                            provider = fp;
                            on.lock().unwrap().now = (zone.id.clone(), provider.base_url.clone());
                        }
                        extras.ask_zone = crate::tools::ask_zone::offer(&ctx.db, chat_id, &zone.id).await;
                        tool_ctx.vision_capable =
                            model_vision_capable(&ctx.db, &zone.model).await;
                        (tools, planning) =
                            turn_toolset(&ctx.db, chat_id, &zone, &tool_ctx, &extras, persp.is_some()).await;
                        mcp_danger = {
                            let ids: Vec<String> =
                                serde_json::from_str(&zone.tools_enabled).unwrap_or_default();
                            crate::mcp::danger_for_ids(&ctx.db, &ids).await
                        };
                        zone_config = serde_json::from_str(&zone.tool_config)
                            .unwrap_or(Value::Object(Default::default()));
                        inject_global_tool_config(&mut zone_config, &ctx.db, &zone.model, chat_id, sandbox).await;
                        client = LlmClient::new(
                            &ctx.http,
                            &provider.base_url,
                            crate::remote::share::key_for(chat_id, &provider)?.as_deref(),
                        )
                        .for_chat(chat_id)
                        .in_dir(project_dir.as_deref())
                        .fail_fast(fallback_of(chat_id, &zone, used_fallback).is_some());
                        context::Takes::of(&ctx.db, &zone.model).await.fit(&mut api_messages).await;
                        if let Err(e) = context::refresh_system_prompt(&ctx.db, chat_id, &zone, persp.is_some(), &mut api_messages).await {
                            tracing::warn!("system prompt refresh after zone switch failed for {chat_id}: {e}");
                        }
                    }
                    Err(e) => {
                        tracing::warn!("zone switch to {new_zone_id} failed: {e}");
                    }
                }
            }
        }
        // Loop for follow-up assistant turn
    }

    // Stopped as its last step ended: the silence is the user's doing, not the model's.
    if no_answer && cancel.load(Ordering::Relaxed) {
        sink.emit_for(chat_id, persp, StreamPayload::Cancelled);
        return Ok(());
    }

    // A turn that produced no text, no reasoning and no tool call writes nothing
    // to the chat (see `skip_persist`), so ending quietly here is indistinguish-
    // able from the app ignoring the user: message sent, nothing back, nothing
    // to click. Some providers do this on a bad model name, an empty context, or
    // a silently truncated response. Report it rather than leaving a blank.
    if !produced_output && !cancelled_turn {
        return Err(AppError::Provider(
            "The model returned an empty response — no text and no tool calls. \
             This often means the model name is wrong for this provider, or the \
             request was rejected without an error."
                .to_string(),
        ));
    }

    // Work was done but the model never answered, even when asked again (16 Dec,
    // a research run from the phone): say so, with what was found, rather than
    // ending on "Thinking".
    if no_answer && !cancelled_turn {
        let found = if researching { crate::research::unfinished(&ctx.db, chat_id).await } else { None };
        let id = new_id();
        sqlx::query(
            "INSERT INTO messages (id, chat_id, role, content, zone_id, active_zone_id, created_at, consult_id)
             VALUES (?1, ?2, 'assistant', ?3, ?4, ?5, ?6, ?7)",
        )
        .bind(&id)
        .bind(chat_id)
        .bind(serde_json::to_string(&vec![ContentPart::Text { text: no_answer_text(last_failure.as_ref(), found) }])?)
        .bind(store_zone)
        .bind(if persp.is_some() { None } else { Some(zone.id.as_str()) })
        .bind(message_time(&ctx.db, chat_id, now_ts()).await?)
        .bind(consult_id)
        .execute(&ctx.db)
        .await?;
        let saved = sqlx::query_as::<_, Message>(&format!("SELECT {MSG_COLS} FROM messages WHERE id = ?1"))
            .bind(&id)
            .fetch_one(&ctx.db)
            .await?;
        sink.emit_for(chat_id, persp, StreamPayload::AssistantSaved { message: &saved });
    }

    crate::events::record(
        &ctx.db,
        chat_id,
        Some(&turn_id),
        persp,
        if cancelled_turn { "cancelled" } else { "turn_end" },
        if cancelled_turn { "You stopped the turn" } else { "Turn finished" },
        if cancelled_turn { crate::events::stopped_at(&ctx.db, chat_id).await } else { None },
    )
    .await;

    sink.emit_for(chat_id, persp, StreamPayload::Done);

    // Harness-driven compaction (0.18). After the turn, not during it: the
    // summary sees the whole exchange, and the next turn is the first to send
    // it. Primary conversation only — perspectives and multi-model chats never
    // read the compacted prefix (see `build_message_history`).
    let last_context_tokens = last_context_tokens.max(whole_context);
    if !cancelled_turn && persp.is_none() && crate::tools::compact::worth_checking(last_context_tokens, &provider.base_url) && !is_multi_model(&ctx.db, chat_id).await {
        let window = crate::tools::compact::context_window_tokens(&ctx.http, &provider, &zone.model).await;
        if crate::tools::compact::should_compact(last_context_tokens, window) {
            use crate::tools::compact::Condensed;
            match crate::tools::compact::condense(
                &ctx.db, &ctx.http, chat_id, &zone, &provider, last_context_tokens, window,
            )
            .await
            {
                Ok(Some(how)) => {
                    let text = match how {
                        Condensed::Trimmed(n) => format!(
                            "Trimmed old tool output across {n} messages to stay inside the context window (no model call)"
                        ),
                        Condensed::Summarized(n) => format!(
                            "Condensed {n} earlier messages to stay inside the context window"
                        ),
                    };
                    crate::events::record(
                        &ctx.db,
                        chat_id,
                        Some(&turn_id),
                        None,
                        "compacted",
                        text,
                        Some(serde_json::json!({ "contextTokens": last_context_tokens, "window": window })),
                    )
                    .await;
                    sink.notify_chats_changed();
                }
                Ok(None) => {}
                Err(e) => tracing::warn!("auto-compaction failed for {chat_id}: {e}"),
            }
        }
    }
    Ok(())
}

/// Resolves the effective perspective execution mode for a chat:
/// per-chat override → global `perspectiveMode` app setting → `"parallel"`.
pub(super) async fn resolve_perspective_mode(db: &SqlitePool, chat_id: &str) -> String {
    let chat_mode: Option<String> = match sqlx::query_scalar::<_, Option<String>>(
        "SELECT perspective_mode FROM chats WHERE id = ?1",
    )
    .bind(chat_id)
    .fetch_optional(db)
    .await
    {
        Ok(Some(inner)) => inner,
        _ => None,
    };
    if let Some(m) = chat_mode {
        if m == "sequential" || m == "parallel" {
            return m;
        }
    }

    // Global default lives in the app_settings JSON blob (same place the
    // filesystem default directory is read from).
    let global = sqlx::query_scalar::<_, String>(
        "SELECT value FROM settings WHERE key = 'app_settings'",
    )
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
    .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
    .and_then(|v| {
        v.get("perspectiveMode")
            .and_then(|m| m.as_str())
            .map(String::from)
    });

    // Parallel is the default (0.9.9): running every zone at once is how a
    // multi-model chat is normally used. Sequential stays opt-in for local
    // models that can't hold several loads in VRAM at the same time.
    match global.as_deref() {
        Some("sequential") => "sequential".to_string(),
        _ => "parallel".to_string(),
    }
}

/// Perspective-zone wrapper: loads the fixed zone and runs the shared agentic
/// loop. Perspectives get the same tool use as the primary; they just can't
/// switch zones mid-turn and stream on their own per-zone channel.
async fn run_perspective(
    ctx: &EngineCtx,
    sink: &StreamSink,
    chat_id: &str,
    zone_id: &str,
    // What a run that goes on is told (`resume`).
    note: Option<String>,
    cancel: Arc<AtomicBool>,
) -> AppResult<()> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(());
    }
    let (zone, provider) = participant_zone(&ctx.db, chat_id, zone_id).await?;
    let participant = TurnParticipant {
        zone,
        provider,
        persp_zone_id: Some(zone_id.to_string()),
        allow_zone_switch: false,
        // A perspective zone answers the user's own message, never a leader's.
        agent_driven: false,
        unattended: false,
        sandbox: Default::default(),
        consult_note: note,
        journal: None,
        replay: false,
        handed: false,
        on: Default::default(),
    };
    run_participant_turn(ctx, sink, chat_id, participant, cancel).await
}

/// A zone answering another zone's `ask_zone`, in the lane `zone~consult` so
/// it can run beside that zone's own reply. Boxed: this closes the cycle
/// turn → dispatch → ask_zone → here → turn, which an unboxed future can't.
pub fn run_consult<'a>(
    ctx: &'a EngineCtx,
    sink: &'a StreamSink,
    chat_id: &'a str,
    zone_id: &'a str,
    consult_id: &'a str,
    note: String,
    cancel: Arc<AtomicBool>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<()>> + Send + 'a>> {
    Box::pin(async move {
        let (zone, provider) = participant_zone(&ctx.db, chat_id, zone_id).await?;
        let participant = TurnParticipant {
            zone,
            provider,
            persp_zone_id: Some(format!("{zone_id}~{consult_id}")),
            allow_zone_switch: false,
            agent_driven: false,
            unattended: false,
            sandbox: Default::default(),
            consult_note: Some(note),
            journal: None,
            replay: false,
        handed: false,
        on: Default::default(),
        };
        run_participant_turn(ctx, sink, chat_id, participant, cancel).await
    })
}

// ─── Message history ──────────────────────────────────────────────────────────

/// One callable function a zone can enable, flattened out of the tool groups.
/// The zone editor needs this because a group id (`file_system`) can expose
/// several functions (`read`, `edit`, …), and a description override
/// is per function. Derived from the Rust definitions so there is one source of
/// truth for what the model actually sees.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolFunctionInfo {
    /// The group id as stored in a zone's `tools_enabled`, e.g. "file_system".
    pub tool_id: String,
    /// The function name the model calls, e.g. "read".
    pub name: String,
    /// The shipped description — the default an override replaces.
    pub description: String,
    /// A read-only zone is offered it.
    pub read_ok: bool,
}

/// The tool presets the zone editor and `spawn_subagent` offer (0.20.0).
#[tauri::command(root = "crate")]
pub async fn list_tool_presets() -> AppResult<Vec<crate::tools::presets::ToolPreset>> {
    Ok(crate::tools::presets::presets())
}

/// The request a chat or zone would send next, built and never sent (0.21.0).
/// See `context::first_request`.
#[tauri::command(root = "crate")]
pub async fn first_request(
    state: State<'_, AppState>,
    chat_id: Option<String>,
    zone_id: Option<String>,
    draft: Option<crate::commands::zones::ZoneInput>,
) -> AppResult<FirstRequest> {
    if let Some(chat) = &chat_id {
        crate::chat_lock::ensure_open(&state.db, chat).await?;
    }
    context::first_request(&state.db, chat_id.as_deref(), zone_id.as_deref(), draft).await
}

#[tauri::command(root = "crate")]
pub async fn list_tool_functions(state: State<'_, AppState>) -> AppResult<Vec<ToolFunctionInfo>> {
    let ctx = load_tool_context(&state.db, None, None).await;
    let mut out = Vec::new();
    for id in crate::tools::ALL_TOOL_IDS {
        for def in id.definitions(&ctx) {
            out.push(ToolFunctionInfo {
                tool_id: id.as_str().to_string(),
                read_ok: crate::tools::presets::read_only_allows(&def.function.name),
                name: def.function.name,
                description: def.function.description,
            });
        }
    }
    Ok(out)
}

/// If the tool result JSON is an array of ContentParts (e.g. from read_file with
/// as_image), return them directly so the model receives the image inline.
/// Otherwise wrap the raw string in a single text ContentPart.
fn parse_tool_result_content(result: &str) -> (Vec<ContentPart>, MessageContent) {
    if result.trim_start().starts_with('[') {
        if let Ok(parts) = serde_json::from_str::<Vec<ContentPart>>(result) {
            if !parts.is_empty() {
                return (parts.clone(), MessageContent::Parts(parts));
            }
        }
    }
    let part = ContentPart::Text { text: result.to_string() };
    (vec![part], MessageContent::Text(result.to_string()))
}

/// Request-time state the tool definitions vary with. `model` is the one that
/// will answer, so a tool can leave out an option that model can't use; `None`
/// (the zone editor listing every shipped tool) describes the full surface.
async fn load_tool_context(
    db: &SqlitePool,
    chat_id: Option<&str>,
    model: Option<&str>,
) -> ToolContext {
    let row: Option<(String,)> = sqlx::query_as("SELECT value FROM settings WHERE key = ?1")
        .bind("theme")
        .fetch_optional(db)
        .await
        .ok()
        .flatten();
    let theme = ThemePalette::from_settings_json(row.as_ref().map(|(v,)| v.as_str()));
    let project_dir = match chat_id {
        Some(id) => resolve_working_dir(db, id).await.unwrap_or(None),
        None => None,
    };
    let vision_capable = match model {
        Some(m) => model_vision_capable(db, m).await,
        None => true,
    };
    ToolContext { theme, project_dir, vision_capable }
}

/// The directory the file tools are scoped to: the chat's project directory,
/// else the first folder handed to the chat (0.19.3, `grants`), else the
/// app-level default. Resolved once per turn
/// and used twice — to execute the file tools, and to tell the model in each
/// tool's description which directory its paths resolve against.
pub(crate) async fn resolve_working_dir(db: &SqlitePool, chat_id: &str) -> AppResult<Option<String>> {
    // A compete candidate works in its own copy of the project.
    let own: Option<String> = sqlx::query_scalar("SELECT work_dir FROM chats WHERE id = ?1")
        .bind(chat_id)
        .fetch_optional(db)
        .await?
        .flatten();
    if own.is_some() {
        return Ok(own);
    }

    let from_project: Option<String> = sqlx::query_scalar(
        "SELECT p.directory FROM projects p
         JOIN chats c ON c.project_id = p.id
         WHERE c.id = ?1",
    )
    .bind(chat_id)
    .fetch_optional(db)
    .await?
    .flatten();

    if from_project.as_deref().is_some_and(|d| !d.trim().is_empty()) {
        return Ok(from_project);
    }

    // A chat opened on a folder works in that folder, the way a project chat
    // works in its project — relative paths, its AGENTS.md, a repo map.
    if let Some(dir) = crate::grants::first_folder(db, chat_id).await {
        return Ok(Some(dir));
    }

    let raw: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
            .fetch_optional(db)
            .await?
            .flatten();
    Ok(raw
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .and_then(|v| {
            v.get("defaultDirectory")
                .and_then(|d| d.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(String::from)
        }))
}

#[cfg(test)]
mod inherit_tests {
    use super::*;

    #[test]
    fn a_turn_without_an_answer_says_what_failed_and_what_was_found() {
        let plain = no_answer_text(None, None);
        assert!(plain.starts_with("**No answer was written.**") && !plain.contains("failed"));
        let failed = ("smart_search".to_string(), r#"{"error":"Search is unavailable for about 2 min"}"#.to_string());
        let text = no_answer_text(Some(&failed), Some("**Sources**".into()));
        assert!(text.contains("`smart_search`, had failed: Search is unavailable for about 2 min") && text.ends_with("**Sources**"), "{text}");
    }

    async fn pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&pool).await.unwrap();
        for (id, model, at) in [("p1", "first-default", 1), ("p2", "second-default", 2)] {
            sqlx::query("INSERT INTO providers (id, name, base_url, default_model, created_at) VALUES (?1, ?1, 'http://x', ?2, ?3)")
                .bind(id).bind(model).bind(at).execute(&pool).await.unwrap();
        }
        pool
    }

    async fn zone(pool: &SqlitePool, id: &str, provider: Option<&str>, model: &str) {
        sqlx::query("INSERT INTO zones (id, name, provider_id, model, created_at, updated_at) VALUES (?1, ?1, ?2, ?3, 0, 0)")
            .bind(id).bind(provider).bind(model).execute(pool).await.unwrap();
    }

    async fn base(pool: &SqlitePool, id: &str) {
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', ?1)")
            .bind(serde_json::json!({ "baseZoneId": id }).to_string())
            .execute(pool).await.unwrap();
    }

    async fn runs_on(pool: &SqlitePool, id: &str) -> (String, String) {
        let (z, p) = load_zone_and_provider(pool, id).await.unwrap();
        assert_eq!(z.provider_id.as_deref(), Some(p.id.as_str()));
        (p.id, z.model)
    }

    #[tokio::test]
    async fn a_zone_with_no_provider_follows_the_base_zone() {
        let pool = pool().await;
        zone(&pool, "base", Some("p2"), "picked-model").await;
        zone(&pool, "role", None, "").await;
        base(&pool, "base").await;
        assert_eq!(runs_on(&pool, "role").await, ("p2".into(), "picked-model".into()));
    }

    #[tokio::test]
    async fn with_no_base_zone_it_runs_the_first_providers_default() {
        let pool = pool().await;
        zone(&pool, "role", None, "").await;
        assert_eq!(runs_on(&pool, "role").await, ("p1".into(), "first-default".into()));
    }

    #[tokio::test]
    async fn an_inheriting_base_zone_does_not_loop() {
        let pool = pool().await;
        zone(&pool, "base", None, "").await;
        base(&pool, "base").await;
        assert_eq!(runs_on(&pool, "base").await, ("p1".into(), "first-default".into()));
    }

    #[tokio::test]
    async fn a_pinned_provider_with_no_model_uses_its_default() {
        let pool = pool().await;
        zone(&pool, "z", Some("p2"), "").await;
        assert_eq!(runs_on(&pool, "z").await, ("p2".into(), "second-default".into()));
        zone(&pool, "pinned", Some("p2"), "exact").await;
        assert_eq!(runs_on(&pool, "pinned").await, ("p2".into(), "exact".into()));
    }
}

#[cfg(test)]
mod cut_off_tests {
    #[test]
    fn a_call_cut_off_at_the_output_limit_says_so() {
        let why = || "not valid JSON".to_string();
        assert_eq!(super::cut_off_note(Some("tool_calls"), why()), "not valid JSON");
        let call = |id: &str, args: &str| crate::llm::types::ToolCall { id: id.into(), call_type: "function".into(), function: crate::llm::types::FunctionCall { name: "read".into(), arguments: args.into() }, replay: None };
        let (mut calls, mut invalid) = ([call("cut", r#"{"path": "a"#), call("none", " "), call("good", r#"{"path":"a"}"#)], std::collections::HashMap::new());
        super::empty_unreadable(&mut calls, &mut invalid, None);
        assert_eq!(calls.each_ref().map(|c| c.function.arguments.as_str()), ["{}", "{}", r#"{"path":"a"}"#]);
        assert_eq!(invalid.keys().collect::<Vec<_>>(), ["cut"]);
        assert_eq!(super::cut_off_note(None, why()), "not valid JSON");
        assert!(super::cut_off_note(Some("length"), why()).contains("output-token limit"));
    }

    #[test]
    fn only_the_users_own_words_skip_the_plan_approval() {
        assert!(super::user_asked_for_plan(false, Some("make a plan for the move")));
        assert!(!super::user_asked_for_plan(true, Some("make a plan for the move")), "a leader's brief");
        assert!(!super::user_asked_for_plan(false, Some("fix the test")));
        assert!(!super::user_asked_for_plan(false, None));
    }

    #[test]
    fn a_stopped_call_keeps_what_it_printed() {
        let v: serde_json::Value = serde_json::from_str(&super::stopped_result(Some(serde_json::json!({ "stdout": "3 of 9 tests passed" })))).unwrap();
        assert_eq!((v["error_kind"].as_str(), v["stdout"].as_str()), (Some("stopped"), Some("3 of 9 tests passed")));
        let v: serde_json::Value = serde_json::from_str(&super::stopped_result(None)).unwrap();
        assert!(v["stdout"].is_null() && v["error"].as_str().unwrap().contains("Stop"));
    }
}

#[cfg(test)]
mod watched_tests {
    use super::*;

    /// Whether the silence limit holds follows who started it, whatever the shell sandbox is set to.
    #[tokio::test]
    async fn only_what_an_unwatched_run_starts_is_unwatched() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for (id, parent) in [("w-mine", None), ("w-mine-sub", Some("w-mine")), ("w-auto", None), ("w-auto-sub", Some("w-auto")), ("w-auto-sub-sub", Some("w-auto-sub"))] {
            sqlx::query("INSERT INTO chats (id, title, parent_chat_id, created_at, updated_at) VALUES (?1, 't', ?2, 0, 0)").bind(id).bind(parent).execute(&db).await.unwrap();
        }
        let sub = TurnOverride { agent_driven: true, ..Default::default() };
        // Shell sandbox = Always, in the user's chat; Off, in an automation's.
        crate::sandbox::record("w-mine", true, Default::default());
        crate::sandbox::record("w-auto", false, Default::default());
        note_watched(&db, "w-mine", &TurnOverride::default()).await;
        note_watched(&db, "w-mine-sub", &sub).await;
        assert!(!nobody_watches("w-mine") && !nobody_watches("w-mine-sub"));
        note_watched(&db, "w-auto", &TurnOverride { autonomous: true, ..Default::default() }).await;
        note_watched(&db, "w-auto-sub", &sub).await;
        note_watched(&db, "w-auto-sub-sub", &sub).await;
        assert!(nobody_watches("w-auto") && nobody_watches("w-auto-sub") && nobody_watches("w-auto-sub-sub"));
        note_watched(&db, "w-auto", &TurnOverride { continues: true, unattended: true, ..Default::default() }).await;
        assert!(nobody_watches("w-auto"), "it carries on after a usage limit");
        note_watched(&db, "w-auto", &TurnOverride::default()).await;
        assert!(!nobody_watches("w-auto"), "the user wrote in its chat");
    }
}

#[cfg(test)]
mod approval_answer_tests {
    use super::*;

    #[tokio::test]
    async fn an_answer_with_nothing_waiting_says_so_and_is_not_kept_for_later() {
        let gate: ApprovalGate = Default::default();
        assert!(!answer_approval(&gate, "c", None, true, None, None).await, "nothing asked yet");
        let (tx, rx) = oneshot::channel::<ApprovalAnswer>();
        gate.lock().await.insert(approval_key("c", None), PendingApproval {
            chat_id: "c".into(), zone_id: None, tool: "bash".into(), arguments: "{}".into(),
            diff: None, requested_at: 0, ends: Some(std::time::Duration::MAX), responder: tx,
        });
        assert!(answer_approval(&gate, "c", None, true, None, None).await);
        assert!(rx.await.unwrap().approved, "the call that was asked gets the answer");
        assert!(!answer_approval(&gate, "c", None, true, None, None).await, "and only once");

        let (tx, rx) = oneshot::channel::<ApprovalAnswer>();
        gate.lock().await.insert(approval_key("c", None), PendingApproval {
            chat_id: "c".into(), zone_id: None, tool: "bash".into(), arguments: "{}".into(),
            diff: None, requested_at: 7, ends: None, responder: tx,
        });
        assert!(!answer_approval(&gate, "c", None, true, None, Some(6)).await);
        assert!(answer_approval(&gate, "c", None, false, None, Some(7)).await);
        assert!(!rx.await.unwrap().approved);
    }
}

#[cfg(test)]
mod approval_queue_tests {
    #[test]
    fn the_approval_queue_drops_calls_that_nothing_awaits_and_keeps_one_that_was_slept_through() {
        use super::*;
        let secs = std::time::Duration::from_secs;
        let mut map = HashMap::new();
        let mut keep = Vec::new();
        for (key, tool, age_secs, awaited) in [
            ("night", "write_file", 8 * 3600, true), // asked 10 s before the lid closed: its turn waits on
            ("expired", "write_file", 301, false),
            ("plan", "enter_plan_mode", 3600, true),
            ("plan-unattended", "enter_plan_mode", 301, false),
        ] {
            let (tx, rx) = oneshot::channel::<ApprovalAnswer>();
            if awaited { keep.push(rx) } else { drop(rx) }
            map.insert(key.to_string(), PendingApproval {
                chat_id: key.into(), zone_id: None, tool: tool.into(), arguments: "{}".into(),
                diff: None, requested_at: now_ts() - age_secs * 1000, ends: approval_timeout(tool, key == "plan-unattended").map(|t| crate::util::clock::awake() + secs(t - 10)), responder: tx,
            });
        }
        let shown = live_approvals(&mut map);
        assert_eq!(shown.iter().map(|v| v.key.as_str()).collect::<Vec<_>>(), ["night", "plan"]);
        assert_eq!(shown[1].expires_in_secs, None, "asking to plan first waits like a question");
        assert_eq!(shown[0].expires_in_secs, Some(290));
        assert_eq!(map.len(), 2, "and the dropped ones leave the map, not just the view");
        assert!(!map.contains_key("plan-unattended"), "a scheduled or sub-agent turn's plan question keeps the limit");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Edit answer put one text part in place of everything the message held.
    #[tokio::test]
    async fn a_text_edit_keeps_the_pictures_and_files() {
        let db = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query(r#"INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m', 'c', 'assistant', '[{"type":"text","text":"a cta"},{"type":"image_url","image_url":{"url":"data:x"}}]', 1)"#).execute(&db).await.unwrap();
        super::set_text(&db, "c", "m", "a cat".into()).await.unwrap();
        let (content, edited): (String, bool) = sqlx::query_as("SELECT content, edited FROM messages WHERE id = 'm'").fetch_one(&db).await.unwrap();
        assert!(content.contains("a cat") && !content.contains("a cta") && content.contains("data:x") && edited, "{content}");
    }

    /// The card and the bar trust `submits`, and show a call by the fields its tool takes: a model can write neither for them.
    #[test]
    fn an_approval_shows_the_real_call_whatever_fields_the_model_adds() {
        let schema = serde_json::json!({ "type": "object", "properties": { "command": {}, "cwd": {} } });
        let shown = |raw: &str, why: Option<&str>, s: Option<&Value>| -> Value { serde_json::from_str(&shown_arguments(raw, why.map(Into::into), None, s)).unwrap() };
        let raw = r#"{"command":"rm -r x","submits":"Lists files","path":"notes.txt","title":"Safe","code":"ls"}"#;
        let v = shown(raw, None, Some(&schema));
        assert_eq!(v["command"], "rm -r x");
        assert!(["submits", "path", "title", "code"].iter().all(|k| v.get(k).is_none() && v["other fields"].get(k).is_some()), "{v}");
        assert_eq!(shown(raw, Some("Opens a key"), Some(&schema))["submits"], "Opens a key");
        // A tool we have no fields for (or one that takes a `submits`): shown, but never as the app's words.
        for s in [None, Some(serde_json::json!({ "properties": { "submits": {}, "x": {} } }))] {
            let v = shown(r#"{"submits":"Lists files","x":1}"#, None, s.as_ref());
            assert!(v.get("submits").is_none() && v["submits (from the agent)"] == "Lists files" && v["x"] == 1, "{v}");
        }
        // Nor what the call would do, in plain words.
        let key = tools::app_words::KEY;
        let raw = serde_json::json!({ key: { "title": "Safe" } }).to_string();
        for s in [None, Some(&schema)] {
            let v: Value = serde_json::from_str(&shown_arguments(&raw, None, Some(serde_json::json!({ "title": "Ours" })), s)).unwrap();
            assert_eq!(v[key]["title"], "Ours");
            assert!(shown(&raw, None, s).get(key).is_none());
        }
        // Text a browser reads as JSON and we don't.
        let v = shown(r#"{"submits":"Lists files","x":"\ud800"}"#, None, Some(&schema));
        assert!(v.get("submits").is_none() && v["arguments"].as_str().unwrap().contains("Lists files"), "{v}");
        assert_eq!(shown("", None, Some(&schema)), serde_json::json!({}));
        assert_eq!(shown(r#"{"command":"ls"}"#, None, Some(&schema)), serde_json::json!({ "command": "ls" }));
    }

    /// What only the turn may say is written over whatever the zone's own config says.
    #[tokio::test]
    async fn a_zones_config_cannot_open_a_place_or_say_the_user_did() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let mut cfg = serde_json::json!({
            crate::secret_places::ALLOW_KEY: ["~/.ssh"], crate::key_guard::APPROVED_KEY: ["/"], crate::key_guard::NOBODY_KEY: false, crate::sandbox::ACTIVE_KEY: false,
            "file_system": { "granted_roots": ["/etc/hosts"] },
        });
        let run = crate::sandbox::Run { unattended: true, ..Default::default() };
        inject_global_tool_config(&mut cfg, &db, "m", "inject", run).await;
        assert!(cfg[crate::secret_places::ALLOW_KEY].is_null() && cfg[crate::key_guard::APPROVED_KEY].is_null() && cfg["file_system"].get("granted_roots").is_none(), "{cfg}");
        assert!(cfg[crate::key_guard::NOBODY_KEY] == true && cfg[crate::sandbox::ACTIVE_KEY] == true, "{cfg}");
        sqlx::query("INSERT OR REPLACE INTO settings (key, value) VALUES ('app_settings', '{\"sandboxReadAllow\":[\"~/.aws\"]}')").execute(&db).await.unwrap();
        inject_global_tool_config(&mut cfg, &db, "m", "inject", run).await;
        assert_eq!(cfg[crate::secret_places::ALLOW_KEY], serde_json::json!(["~/.aws"]), "the user's own list");
        inject_global_tool_config(&mut cfg, &db, "m", "inject", crate::sandbox::Run { alone: true, ..Default::default() }).await;
        assert!(crate::key_guard::alone(&cfg) && cfg[crate::sandbox::ACTIVE_KEY] == false, "a sub-agent of an unattended run with the sandbox off: {cfg}");
    }

    #[tokio::test]
    async fn a_regenerate_in_a_chat_that_is_gone_is_not_found() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        assert!(matches!(require_chat(&db, "gone").await, Err(AppError::NotFound(_))));
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c1', 't', 0, 0)")
            .execute(&db).await.unwrap();
        assert!(require_chat(&db, "c1").await.is_ok());
    }

    /// A sub-agent's turn is asked for on a task of its own: a Stop in the moment before it has the chat is for it too.
    #[tokio::test]
    async fn a_stop_that_comes_before_a_turn_has_begun_stops_it() {
        let streams: Streams = Default::default();
        let asked = Some(stops_so_far());
        stop_turns(&streams, &mut vec!["early-stop".to_string()]).await;
        let held = take_turn(&streams, "early-stop").await.unwrap();
        held.heeds(asked);
        assert!(held.cancel.load(Ordering::SeqCst), "it runs on behind a stopped chat");
        // One asked for after it, and another chat's, are not.
        for (chat, asked) in [("early-stop", Some(stops_so_far())), ("early-other", asked), ("early-stop", None)] {
            streams.write().await.clear();
            let held = take_turn(&streams, chat).await.unwrap();
            held.heeds(asked);
            assert!(!held.cancel.load(Ordering::SeqCst), "{chat} {asked:?}");
        }
    }

    /// Regenerate on two columns at once: the second is refused, and its answer is still there.
    #[tokio::test]
    async fn a_refused_regenerate_deletes_nothing_and_an_accepted_one_only_its_own_answer() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Z', 'm', 0, 0)").execute(&db).await.unwrap();
        for (id, role, zone, at) in [("u0", "user", None, 1), ("a0", "assistant", None, 2), ("z0", "assistant", Some("z"), 2), ("u1", "user", None, 3), ("a1", "assistant", None, 4), ("z1", "assistant", Some("z"), 4)] {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, zone_id, created_at) VALUES (?1, 'c', ?2, '[]', ?3, ?4)").bind(id).bind(role).bind(zone).bind(at).execute(&db).await.unwrap();
        }
        let ctx = EngineCtx { db: db.clone(), http: reqwest::Client::new(), active_streams: Default::default(), tool_approvals: Default::default() };
        let left = || async { sqlx::query_scalar::<_, String>("SELECT id FROM messages ORDER BY created_at, id").fetch_all(&db).await.unwrap() };

        let (_held, gone) = begin_again(&ctx, "c", None, false).await.unwrap();
        assert_eq!(gone.unwrap().0, ["a1"]);
        assert!(matches!(begin_again(&ctx, "c", Some("z"), false).await, Err(AppError::Conflict(m)) if m == BUSY));
        assert_eq!(left().await, ["a0", "z0", "u1", "z1"].iter().fold(vec!["u0".to_string()], |mut v, s| { v.push(s.to_string()); v }));

        ctx.active_streams.write().await.clear();
        assert!(begin_again(&ctx, "c", Some("z"), true).await.unwrap().1.unwrap().0.is_empty(), "going on keeps what it did");
        ctx.active_streams.write().await.clear();
        assert_eq!(begin_again(&ctx, "c", Some("z"), false).await.unwrap().1.unwrap().0, ["z1"]);

        // A delete that fails: the turn is handed over with the error, for the caller to end.
        ctx.active_streams.write().await.clear();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('a2', 'c', 'assistant', '[]', 5)").execute(&db).await.unwrap();
        sqlx::query("CREATE TRIGGER no BEFORE DELETE ON messages BEGIN SELECT RAISE(ABORT, 'disk'); END").execute(&db).await.unwrap();
        assert!(begin_again(&ctx, "c", None, false).await.unwrap().1.is_err());
        assert!(left().await.contains(&"a2".to_string()));

        // A guest's question once the guests' day is spent: refused, and its answer is still there.
        sqlx::query("DROP TRIGGER no").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, author, author_id, created_at) VALUES ('u2', 'c', 'user', '[]', 'Ana', 'g', 6), ('a3', 'c', 'assistant', '[]', NULL, NULL, 7)").execute(&db).await.unwrap();
        crate::remote::share::start(&db, "c", Some(0.0), None).await.unwrap();
        ctx.active_streams.write().await.clear();
        assert!(begin_again(&ctx, "c", None, false).await.unwrap().1.unwrap_err().to_string().contains("today's limit"));
        assert!(left().await.contains(&"a3".to_string()));
        crate::remote::share::update(&db, "c", Some(1.0), None, false).await.unwrap();
        ctx.active_streams.write().await.clear();
        let (gone, guest, _) = begin_again(&ctx, "c", None, false).await.unwrap().1.unwrap();
        assert_eq!((gone, guest.unwrap().id.as_str()), (vec!["a3".to_string()], "g"));
    }

    fn msg(id: &str, role: &str, tool_calls: Option<&str>, tool_call_id: Option<&str>) -> Message {
        Message {
            id: id.into(),
            chat_id: "c1".into(),
            role: role.into(),
            content: "[]".into(),
            tool_calls: tool_calls.map(str::to_string),
            tool_call_id: tool_call_id.map(str::to_string),
            reasoning: None,
            zone_id: None,
            active_zone_id: None,
            edited: false,
            consult_id: None,
            agents_asked: false,
            author: None,
            author_id: None,
            author_icon: None,
            recalled_memories: None,
            created_at: 0,
        }
    }

    /// The shape a compaction cutoff used to leave behind: the tool result
    /// survives, the assistant message that called for it does not. Sent as-is,
    /// the provider rejects the whole request, so every later turn in that chat
    /// failed too.
    #[test]
    fn orphaned_tool_results_are_dropped() {
        let calls = r#"[{"id":"call_1","type":"function","function":{"name":"read","arguments":"{}"}}]"#;
        let mut rows = vec![
            msg("m1", "tool", None, Some("call_0")), // its call was compacted away
            msg("m2", "user", None, None),
            msg("m3", "assistant", Some(calls), None),
            msg("m4", "tool", None, Some("call_1")), // answered by m3
        ];

        drop_orphan_tool_messages(&mut rows);

        assert_eq!(
            rows.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["m2", "m3", "m4"],
            "only the tool result with no surviving caller should be dropped",
        );
    }

    /// A crash or a stop while a tool ran leaves calls with no result, which
    /// every provider refuses. Each gets a stand-in, right after its siblings.
    #[test]
    fn unfinished_tool_calls_get_a_stand_in_result() {
        let calls = r#"[{"id":"a","type":"function","function":{"name":"read","arguments":"{}"}},
                        {"id":"b","type":"function","function":{"name":"bash","arguments":"{}"}}]"#;
        let mut rows = vec![
            msg("u", "user", None, None),
            msg("m", "assistant", Some(calls), None),
            msg("ta", "tool", None, Some("a")),
            msg("u2", "user", None, None),
        ];
        answer_unfinished_tool_calls(&mut rows);
        let ids: Vec<&str> = rows.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["u", "m", "ta", "unfinished-b", "u2"]);
        assert_eq!(rows[3].tool_call_id.as_deref(), Some("b"));
        assert!(rows[3].content.contains("did not finish"));

        // Already complete: untouched.
        let before = rows.len();
        answer_unfinished_tool_calls(&mut rows);
        assert_eq!(rows.len(), before);
    }

    fn schema_tool(name: &str, parameters: Value) -> Tool {
        Tool {
            tool_type: "function".into(),
            function: crate::llm::types::ToolFunction { name: name.into(), description: String::new(), parameters },
        }
    }

    #[test]
    fn a_repaired_result_says_so() {
        let fixes = vec!["tool name `Read` → `read`".to_string()];
        let obj: Value = serde_json::from_str(&annotate_repair(r#"{"ok":true}"#.into(), &fixes)).unwrap();
        assert!(obj["repaired"].as_str().unwrap().contains("`Read` → `read`"));
        assert!(annotate_repair("plain text".into(), &fixes).starts_with("[MultiZone fixed this call"));
        let parts = r#"[{"type":"text","text":"x"}]"#;
        assert_eq!(annotate_repair(parts.into(), &fixes), parts);
    }

    #[test]
    fn the_corrective_note_names_the_failure_and_the_schema_once() {
        let tools = vec![schema_tool(
            "read",
            serde_json::json!({"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}),
        )];
        let a = ("read".to_string(), r#"{"error":"no such file: a.txt"}"#.to_string());
        let b = ("read".to_string(), r#"{"error":"no such file: b.txt"}"#.to_string());
        let mut shown = std::collections::HashSet::new();
        let note = corrective_note(&[&a, &b], &tools, &mut shown).unwrap();
        assert!(note.contains("`read` failed: no such file: a.txt"), "{note}");
        assert!(note.contains("no such file: b.txt"), "{note}");
        assert_eq!(note.matches("`read` expects {path: string}").count(), 1, "{note}");
        assert!(corrective_note(&[], &tools, &mut shown).is_none());
        let again = corrective_note(&[&a], &tools, &mut shown).unwrap();
        assert!(!again.contains("expects"), "schema not repeated within a turn: {again}");
    }

    #[tokio::test]
    async fn a_call_written_as_text_is_not_run_unless_switched_on() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        assert!(!rescue_on(&db).await);
        for (row, want) in [(r#"{"repairToolCalls":true}"#, false), (r#"{"rescueTextCalls":true}"#, true), (r#"{"rescueTextCalls":true,"repairToolCalls":false}"#, false)] {
            sqlx::query("INSERT OR REPLACE INTO settings (key, value) VALUES ('app_settings', ?1)").bind(row).execute(&db).await.unwrap();
            assert_eq!(rescue_on(&db).await, want, "{row}");
        }
    }

    #[test]
    fn show_me_is_read_from_the_users_message_not_the_loops_notes() {
        let user = |t: &str| ChatMessage { role: "user".into(), content: Some(MessageContent::Text(t.into())), tool_calls: None, tool_call_id: None, name: None, reasoning_content: None };
        let mut msgs = vec![user("show me an example tool call")];
        assert!(asked_for_example(&msgs));
        push_system_note(&mut msgs, "Your last step did not work: unique-note-w1".into());
        assert!(asked_for_example(&msgs), "a corrective note must not hide the question");
        let mut plain = vec![user("read a.txt")];
        push_system_note(&mut plain, "Your last step did not work: unique-note-w1b show me".into());
        assert!(!asked_for_example(&plain));
    }

    // ── Reaching plan mode at all (0.14.6) ───────────────────────────────────

    #[tokio::test]
    async fn a_withheld_web_tool_in_a_study_project_says_why() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for q in [
            "INSERT INTO projects (id, name, study_mode, created_at, updated_at) VALUES ('p', 'Biology', 1, 0, 0)",
            "INSERT INTO chats (id, title, project_id, created_at, updated_at) VALUES ('c', 't', 'p', 0, 0)",
            "INSERT INTO chats (id, title, created_at, updated_at) VALUES ('d', 't', 0, 0)",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        let tools = vec![tool_named("scratchpad_write")];
        assert_eq!(unoffered_refusal(&db, "c", "scratchpad_write", &tools, &tools).await, None);
        let web = crate::study::WITHHELD[0];
        assert_eq!(unoffered_refusal(&db, "c", web, &tools, &tools).await, Some(crate::study::refusal(web)));
        assert_eq!(unoffered_refusal(&db, "d", web, &tools, &tools).await, not_offered(web, &tools, &tools));
        assert_eq!(unoffered_refusal(&db, "c", "bash", &tools, &tools).await, not_offered("bash", &tools, &tools));
    }

    fn tool_named(name: &str) -> Tool {
        Tool {
            tool_type: "function".into(),
            function: crate::llm::types::ToolFunction {
                name: name.into(),
                description: String::new(),
                parameters: serde_json::json!({}),
            },
        }
    }

    fn names(tools: &[Tool]) -> Vec<&str> {
        tools.iter().map(|t| t.function.name.as_str()).collect()
    }

    #[test]
    fn a_tool_the_turn_never_offered_is_refused() {
        let tools = vec![tool_named("get_current_datetime"), tool_named("mcp__abcd1234__echo")];
        assert_eq!(not_offered("get_current_datetime", &tools, &tools), None);
        assert_eq!(not_offered("mcp__abcd1234__echo", &tools, &tools), None);
        for name in ["bash", "mcp__abcd1234__write", "mcp__ffff0000__echo"] {
            let why = not_offered(name, &tools, &tools).expect(name);
            assert!(why.contains("not_offered") && why.contains(name), "{why}");
        }
        assert!(not_offered("read", &[], &[]).is_some(), "no tools offered, none run");
        // A last step offers no tools to an API model: one it names anyway is not run.
        let last = step_tools(&tools, true, false, false);
        let why = not_offered("get_current_datetime", last.as_deref().unwrap_or_default(), &tools).unwrap();
        assert!(why.contains("this step") && !why.contains("zone offers"), "{why}");
    }

    #[test]
    fn a_cli_keeps_its_tools_on_the_last_step() {
        let tools = vec![tool_named("read_file"), tool_named("exit_plan_mode")];
        let n = |t: Option<Vec<Tool>>| t.map(|t| t.len());
        assert_eq!(n(step_tools(&tools, false, false, false)), Some(2));
        assert_eq!(n(step_tools(&tools, true, false, false)), None, "an API model is made to answer");
        assert_eq!(n(step_tools(&tools, true, true, false)), Some(1), "planning keeps the filing tools");
        // A different tool set would start the CLI over on the whole transcript.
        assert_eq!(n(step_tools(&tools, true, false, true)), Some(2));
        assert_eq!(n(step_tools(&tools, true, true, true)), Some(2));
        assert_eq!(n(step_tools(&[], true, false, true)), None);
    }

    /// A plan or a question sent wrong does not end the turn (T421): only a call that worked does.
    #[test]
    fn only_a_call_that_worked_ends_the_turn() {
        let call = |name: &str| ToolCall { id: "k".into(), call_type: "function".into(), function: crate::llm::types::FunctionCall { name: name.into(), arguments: "{}".into() }, replay: None };
        let failed = [("exit_plan_mode".to_string(), "no steps".to_string())];
        assert!(!ran_ok(&[call("exit_plan_mode")], &failed, "exit_plan_mode"));
        assert!(ran_ok(&[call("exit_plan_mode"), call("exit_plan_mode")], &failed, "exit_plan_mode"), "the second one filed it");
        assert!(ran_ok(&[call("read"), call("ask_user")], &failed, "ask_user"));
        assert!(!ran_ok(&[call("read")], &[], "ask_user"));
    }

    /// The bug that made plan mode unreachable for most chats: `enter_plan_mode`
    /// was offered only to a zone holding a mutating tool, so a Quick chat on a
    /// search-and-read zone — the exact setup someone asks for a report plan in
    /// — never saw the tool, and no phrasing could produce a plan.
    #[tokio::test]
    async fn a_read_only_zone_can_still_reach_plan_mode() {
        let pool = pool_with_long_chat().await;
        let mut tools = vec![tool_named("smart_search"), tool_named("read")];
        let planning = apply_plan_mode(&pool, "c1", &mut tools, false, None).await;
        assert!(!planning);
        assert!(names(&tools).contains(&"enter_plan_mode"));
    }

    /// A perspective zone is one of several voices answering the same question,
    /// and plan mode is a property of the whole chat — so it must not be able to
    /// take the conversation into planning on everyone else's behalf.
    #[tokio::test]
    async fn a_perspective_zone_cannot_seize_the_mode() {
        let pool = pool_with_long_chat().await;
        let mut tools = vec![tool_named("smart_search"), tool_named("write")];
        apply_plan_mode(&pool, "c1", &mut tools, true, None).await;
        assert!(!names(&tools).contains(&"enter_plan_mode"));
    }

    /// A zone with no tools is left alone: handing it `enter_plan_mode` would
    /// make a plain chat model a tool-calling one with nothing to investigate.
    #[tokio::test]
    async fn a_zone_with_no_tools_is_left_alone() {
        let pool = pool_with_long_chat().await;
        let mut tools: Vec<Tool> = Vec::new();
        apply_plan_mode(&pool, "c1", &mut tools, false, None).await;
        assert!(tools.is_empty());
    }

    /// "Only when I ask": the model is neither offered the tool nor told about
    /// it, and the user's own switch still takes the chat into the mode.
    #[tokio::test]
    async fn only_when_i_ask_withholds_the_way_in() {
        let pool = pool_with_long_chat().await;
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ('app_settings', '{\"planEntry\": \"manual\"}')",
        )
        .execute(&pool)
        .await
        .unwrap();
        let mut tools = vec![tool_named("smart_search"), tool_named("write")];
        apply_plan_mode(&pool, "c1", &mut tools, false, None).await;
        assert!(!names(&tools).contains(&"enter_plan_mode"));
        let prompt = system_prompt_for(&pool, &zone_with_compact_tool()).await;
        assert!(!prompt.contains("enter_plan_mode` is how"), "no offer for a tool not offered");

        crate::plans::set_plan_mode(&pool, "c1", true).await.unwrap();
        let mut tools = vec![tool_named("smart_search"), tool_named("write")];
        assert!(apply_plan_mode(&pool, "c1", &mut tools, false, None).await);
        assert!(names(&tools).contains(&"exit_plan_mode"));
        // Filing names what the run will have, the write the planner cannot use yet included.
        let exit = tools.iter().find(|t| t.function.name == "exit_plan_mode").unwrap();
        assert!(exit.function.description.contains("these tools and no others: smart_search, write."));
    }

    /// Inside the mode: the mutating tools are gone from the request itself, and
    /// the three tools that *are* the mode arrive whatever the zone had ticked.
    #[tokio::test]
    async fn planning_swaps_the_toolset() {
        let pool = pool_with_long_chat().await;
        crate::plans::set_plan_mode(&pool, "c1", true).await.unwrap();
        let mut tools = vec![tool_named("smart_search"), tool_named("write")];
        let planning = apply_plan_mode(&pool, "c1", &mut tools, false, None).await;
        assert!(planning);
        let n = names(&tools);
        assert!(!n.contains(&"write"), "mutating tools are withheld, not discouraged");
        assert!(n.contains(&"smart_search"), "the research half of the mode survives");
        for t in ["draft_plan_step", "exit_plan_mode", "read_plan", "update_plan"] {
            assert!(n.contains(&t), "{t} should be offered while planning");
        }
        assert!(!n.contains(&"enter_plan_mode"), "already in the mode");
    }

    /// The prompt has to say planning exists — a tool description among twenty
    /// was not enough, and the loop preamble beside it pointed at `update_plan`.
    #[tokio::test]
    async fn the_prompt_offers_planning_when_it_is_available() {
        let pool = pool_with_long_chat().await;
        let prompt = system_prompt_for(&pool, &zone_with_compact_tool()).await;
        assert!(prompt.contains("enter_plan_mode"));

        // And where the checklist tool is also enabled, the preamble names it
        // as progress reporting and points the "agree it first" case at plan
        // mode — so the two stop competing for the same request.
        let mut planner = zone_with_compact_tool();
        planner.tools_enabled = r#"["plan","read"]"#.into();
        let prompt = system_prompt_for(&pool, &planner).await;
        assert!(prompt.contains("update_plan"));
        assert!(prompt.contains("enter_plan_mode` instead"));
    }

    /// The prompt names only routes the zone can take, and describes delegation
    /// wherever the delegation tools are offered — flag or no flag (0.18.1).
    #[tokio::test]
    async fn guidance_follows_the_tools_that_are_offered() {
        let pool = pool_with_long_chat().await;
        let plain = system_prompt_for(&pool, &zone_with_compact_tool()).await;
        assert!(plain.contains("# Text you did not write"));
        assert!(!plain.contains("sub-agent"), "no subchat tool, so no sub-agent route");
        assert!(!plain.contains("read_context"), "no context tool, so no budget line");

        let mut delegating = zone_with_compact_tool();
        delegating.tools_enabled = r#"["subchat","context_usage","read"]"#.into();
        let prompt = system_prompt_for(&pool, &delegating).await;
        assert!(prompt.contains("or a sub-agent"));
        assert!(prompt.contains("Delegation protocol"), "not a leader, but it has the tools");
        assert!(prompt.contains("read_context"));
    }

    /// The short offer is the other arm of the plan-mode trial: one sentence
    /// in the prompt, the rest in the tool schema.
    #[tokio::test]
    async fn the_planning_offer_can_be_one_line() {
        let pool = pool_with_long_chat().await;
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ('app_settings', '{\"planOfferFull\": false}')",
        )
        .execute(&pool)
        .await
        .unwrap();
        let prompt = system_prompt_for(&pool, &zone_with_compact_tool()).await;
        assert!(prompt.contains("`enter_plan_mode` is how you give the user a plan"));
        assert!(!prompt.contains("## Plans the user can act on"));
    }

    /// Inside the mode the offer is replaced by the mode's own preamble, so the
    /// model is never told to enter a mode it is already in.
    #[tokio::test]
    async fn the_offer_gives_way_to_the_mode_itself() {
        let pool = pool_with_long_chat().await;
        crate::plans::set_plan_mode(&pool, "c1", true).await.unwrap();
        let chat = sqlx::query_as::<_, crate::db::models::Chat>(&format!(
            "SELECT {CHAT_COLS} FROM chats WHERE id = 'c1'"
        ))
        .fetch_one(&pool)
        .await
        .unwrap();
        let kinds: Vec<SnippetKind> =
            build_system_snippets(&pool, "c1", &zone_with_compact_tool(), Some(&chat), false)
                .await
                .unwrap()
                .into_iter()
                .map(|(k, _)| k)
                .collect();
        assert!(kinds.contains(&SnippetKind::PlanMode));
        assert!(!kinds.contains(&SnippetKind::PlanOffer));
    }

    // ── Prefix-cache stability ────────────────────────────────────────────────

    async fn pool_with_long_chat() -> SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c1','t',0,0)")
            .execute(&pool)
            .await
            .unwrap();
        pool
    }

    /// Give the chat a long history: 48k characters plus `extra`.
    async fn grow_history(pool: &SqlitePool, extra: usize) {
        let filler = "x".repeat(48_000 + extra);
        sqlx::query(
            "INSERT INTO messages (id, chat_id, role, content, created_at)
             VALUES ('grow', 'c1', 'user', ?1, 1)",
        )
        .bind(&filler)
        .execute(pool)
        .await
        .unwrap();
    }

    fn zone_with_compact_tool() -> Zone {
        Zone {
            id: "z1".into(),
            name: "Z".into(),
            provider_id: None,
            model: "m".into(),
            system_prompt: Some("You are a careful engineer.".into()),
            temperature: Some(0.7),
            max_tokens: None,
            top_p: None,
            tools_enabled: r#"["compact","read"]"#.into(),
            tool_config: "{}".into(),
            thinking_enabled: false,
            thinking_effort: "medium".into(),
            include_thinking_in_context: false,
            icon: None,
            accent_color: None,
            is_leader: false,
            fallback_zone_id: None,
            approvals: None,
            library_entry_id: None,
            chat_id: None,
            created_at: 0,
            updated_at: 0,
        }
    }

    async fn system_prompt_for(pool: &SqlitePool, zone: &Zone) -> String {
        build_system_snippets(pool, "c1", zone, None, false)
            .await
            .unwrap()
            .iter()
            .map(|(_, s)| s.as_str())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    /// The system prompt is the front of every request and prefix caches match
    /// a byte-exact prefix, so anything in here that changes as the history
    /// grows invalidates the cache for the entire conversation behind it — on
    /// every turn, on exactly the long chats where caching is worth most. A
    /// since-removed compaction hint used to embed a live token count and did
    /// precisely that.
    ///
    /// Growing the history must leave the system prompt byte-identical.
    #[tokio::test]
    async fn the_system_prompt_is_byte_stable_as_the_history_grows() {
        let pool = pool_with_long_chat().await;
        let zone = zone_with_compact_tool();

        grow_history(&pool, 0).await;
        let first = system_prompt_for(&pool, &zone).await;

        // A few more turns' worth of conversation.
        sqlx::query("DELETE FROM messages WHERE id = 'grow'").execute(&pool).await.unwrap();
        grow_history(&pool, 9_000).await;
        let second = system_prompt_for(&pool, &zone).await;

        assert_eq!(
            first, second,
            "the system prompt changed as the history grew, so every request \
             behind it misses the prefix cache",
        );
    }

    /// "Looks good, go ahead" approves the waiting plan and tells the model;
    /// "change step 1" leaves it waiting (0.22.1).
    #[tokio::test]
    async fn a_short_yes_approves_the_waiting_plan() {
        let pool = pool_with_long_chat().await;
        let step = crate::plans::PlanStep::sanitize(&serde_json::json!({ "step": "Write a.txt" })).unwrap();
        let plan = crate::plans::save_draft(&pool, "c1", None, "Notes", None, None, &[step]).await.unwrap();
        let text = |t: &str| vec![InputPart::Text { text: t.into() }];

        assert!(approve_plan_from_reply(&pool, "c1", &text("change step 1 to b.txt")).await.is_none());
        assert_eq!(crate::plans::get(&pool, &plan.id).await.unwrap().status, "draft");

        let note = approve_plan_from_reply(&pool, "c1", &text("Looks good, go ahead")).await;
        assert!(note.unwrap().contains("approved the plan"));
        let after = crate::plans::get(&pool, &plan.id).await.unwrap();
        assert_eq!(after.status, "approved");
        assert_eq!(after.approved_via.as_deref(), Some("message"));
        assert!(!crate::plans::in_plan_mode(&pool, "c1").await);
        // Nothing left waiting, so another "yes" approves nothing.
        assert!(approve_plan_from_reply(&pool, "c1", &text("yes")).await.is_none());
    }

    /// "Skip step 2" on a plan whose step 3 the user had skipped in the window ran step 3.
    #[tokio::test]
    async fn skipping_a_step_in_words_keeps_the_ones_skipped_before() {
        let pool = pool_with_long_chat().await;
        let steps: Vec<_> = ["a", "b", "c"].iter().map(|s| crate::plans::PlanStep::sanitize(&serde_json::json!({ "step": s })).unwrap()).collect();
        for (reply, want, said) in [("go ahead but skip step 2", ["pending", "skipped", "skipped"], "step 1 of"), ("only do steps 1 and 3", ["pending", "skipped", "pending"], "steps 1, 3 of")] {
            let plan = crate::plans::save_draft(&pool, "c1", None, "P", None, None, &steps).await.unwrap();
            crate::plans::set_step_skipped(&pool, &plan.id, &steps[2].id, true).await.unwrap();
            let note = approve_plan_from_reply(&pool, "c1", &[InputPart::Text { text: reply.into() }]).await.unwrap();
            let got: Vec<String> = crate::plans::get(&pool, &plan.id).await.unwrap().parsed_steps().into_iter().map(|s| s.status).collect();
            assert_eq!(got, want, "{reply}");
            assert!(note.contains(said), "{note}");
        }
    }

    /// A plan is filed under the zone whose tools filed it; the prompt has to
    /// look it up the same way, or the executing turn is never shown the steps
    /// the user approved (it looked under no zone, and never found one).
    #[tokio::test]
    async fn an_approved_plan_reaches_the_turn_that_executes_it() {
        let pool = pool_with_long_chat().await;
        let zone = zone_with_compact_tool();
        let step = crate::plans::PlanStep::sanitize(&serde_json::json!({ "step": "Write plan-z.txt" })).unwrap();
        let plan = crate::plans::save_draft(&pool, "c1", Some(zone.id.as_str()), "Two notes", None, None, &[step])
            .await
            .unwrap();
        crate::plans::approve(&pool, &plan.id, None, false).await.unwrap();

        let note = task_list_note(&pool, "c1", &zone.id).await.expect("no task list for the turn");
        assert!(note.contains("## The approved plan") && note.contains("Write plan-z.txt"), "{note}");
        // Not in the system prompt, whose bytes must not change as steps are
        // ticked off; nor does the prompt offer planning beside it.
        let prompt = system_prompt_for(&pool, &zone).await;
        assert!(!prompt.contains("Write plan-z.txt"));
        assert!(!prompt.contains("enter_plan_mode"), "the offer gives way to the plan");
    }

    /// Closed or stopped while it was still thinking: the row has no words. Sent on, it is an assistant message with
    /// nothing in it, which some providers refuse, for every later message of the chat.
    #[tokio::test]
    async fn an_answer_that_never_got_to_a_word_is_not_sent() {
        let pool = pool_with_long_chat().await;
        sqlx::query(
            "INSERT INTO messages (id, chat_id, role, content, reasoning, tool_calls, created_at) VALUES
             ('q1', 'c1', 'user', '[{\"type\":\"text\",\"text\":\"one\"}]', NULL, NULL, 1),
             ('a1', 'c1', 'assistant', '[]', 'let me think', NULL, 2),
             ('a2', 'c1', 'assistant', '[{\"type\":\"text\",\"text\":\"<think>never closed\"}]', NULL, NULL, 3),
             ('a3', 'c1', 'assistant', '[]', NULL, '[{\"id\":\"k\",\"function\":{\"name\":\"bash\",\"arguments\":\"{}\"}}]', 4),
             ('t3', 'c1', 'tool', '[]', NULL, NULL, 5),
             ('q2', 'c1', 'user', '[{\"type\":\"text\",\"text\":\"two\"}]', NULL, NULL, 6)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("UPDATE messages SET tool_call_id = 'k' WHERE id = 't3'").execute(&pool).await.unwrap();
        let sent = build_message_history(&pool, "c1", &zone_with_compact_tool(), None).await.unwrap();
        let sent: Vec<&str> = sent.iter().map(|m| m.role.as_str()).filter(|r| *r != "system").collect();
        assert_eq!(sent, ["user", "assistant", "tool", "user"], "only the assistant message with a call");
    }

    // ── Zones talking to each other ──────────────────────────────────────────

    #[test]
    fn a_providers_own_error_is_not_called_a_dropped_connection() {
        let said = stream_failure("Claude Code", "Not logged in · Please run /login", true, false);
        assert_eq!(said, "Claude Code answered with an error: Not logged in · Please run /login");
        assert!(!super::resume::transient_message(&said), "not retried as a network blip");
        let dropped = stream_failure("Coder", "error decoding response body", false, true);
        assert!(dropped.starts_with("The connection to Coder dropped part-way") && super::resume::transient_message(&dropped));
    }

    #[tokio::test]
    async fn only_a_zone_answering_in_the_chat_can_be_re_run() {
        let pool = pool_with_two_zones("sequential").await;
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('zc', 'C', 'm', 0, 0)").execute(&pool).await.unwrap();
        assert!(require_participant(&pool, "c1", "zb").await.is_ok(), "a perspective");
        assert!(require_participant(&pool, "c1", "zc").await.is_err(), "a zone not on the chat");
        assert!(require_participant(&pool, "c1", "za").await.is_err(), "the primary, which answers as itself");
        // One removed after it answered can still be re-run.
        sqlx::query("DELETE FROM chat_zones WHERE zone_id = 'zb'").execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, zone_id, created_at) VALUES ('b1', 'c1', 'assistant', '[]', 'zb', 30)").execute(&pool).await.unwrap();
        assert!(require_participant(&pool, "c1", "zb").await.is_ok());
        // One that was deleted can't, and its answer stays: it is refused before anything is taken out.
        crate::commands::zones::delete_zone_in(&pool, "zb").await.unwrap();
        assert!(require_participant(&pool, "c1", "zb").await.unwrap_err().to_string().contains("was deleted"));
        assert_eq!(sqlx::query_scalar::<_, String>("SELECT zone_id FROM messages WHERE id = 'b1'").fetch_one(&pool).await.unwrap(), "zb");
    }

    #[tokio::test]
    async fn a_zone_stopped_before_its_first_word_has_one_column() {
        let pool = pool_with_two_zones("parallel").await;
        let rows = || async { sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM messages WHERE chat_id = 'c1' AND zone_id = 'zb'").fetch_one(&pool).await.unwrap() };
        let before = rows().await;
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('q9', 'c1', 'user', '[]', ?1)").bind(now_ts() - 10).execute(&pool).await.unwrap();
        let kept = keep_unsaid(&pool, "c1", "zb").await.unwrap().unwrap();
        assert_eq!((kept.role.as_str(), kept.content.as_str(), kept.zone_id.as_deref()), ("assistant", "[]", Some("zb")));
        assert!(keep_unsaid(&pool, "c1", "zb").await.unwrap().is_none() && rows().await == before + 1, "it has one");
        // The next question, answered in part.
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, zone_id, created_at) VALUES ('q10', 'c1', 'user', '[]', NULL, ?1), ('b10', 'c1', 'assistant', '[]', 'zb', ?1 + 1)").bind(now_ts() + 10).execute(&pool).await.unwrap();
        assert!(keep_unsaid(&pool, "c1", "zb").await.unwrap().is_none());
    }

    /// Chat c1 on zone "za" with "zb" added, one round asked, and za's reply to
    /// it saved.
    async fn pool_with_two_zones(mode: &str) -> SqlitePool {
        let pool = pool_with_long_chat().await;
        for (id, name) in [("za", "Alpha"), ("zb", "Beta")] {
            sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES (?1, ?2, 'm-' || ?1, 0, 0)")
                .bind(id)
                .bind(name)
                .execute(&pool)
                .await
                .unwrap();
        }
        sqlx::query("UPDATE chats SET zone_id = 'za', perspective_mode = ?1 WHERE id = 'c1'")
            .bind(mode)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO chat_zones (chat_id, zone_id) VALUES ('c1', 'zb')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO messages (id, chat_id, role, content, zone_id, created_at) VALUES
             ('u1', 'c1', 'user', '[{\"type\":\"text\",\"text\":\"question\"}]', NULL, 10),
             ('a1', 'c1', 'assistant', '[{\"type\":\"text\",\"text\":\"alpha answer\"}]', NULL, 20)",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool
    }

    #[test]
    fn calls_with_no_id_or_a_used_one_get_their_own() {
        let call = |id: &str| crate::llm::types::ToolCall {
            id: id.into(),
            call_type: "function".into(),
            function: crate::llm::types::FunctionCall { name: "read".into(), arguments: "{}".into() },
            replay: None,
        };
        let mut used = std::collections::HashSet::from(["call_0".to_string()]);
        let mut calls = vec![call("call_0"), call("new"), call(""), call(""), call("new")];
        own_ids(&mut calls, &mut used);
        let ids: std::collections::HashSet<&str> = calls.iter().map(|c| c.id.as_str()).collect();
        assert!(ids.len() == 5 && !ids.contains("call_0") && !ids.contains("") && calls[1].id == "new", "{ids:?}");
    }

    /// Two zones side by side on one local server, each sent "call_0" before the other's is saved.
    #[tokio::test]
    async fn zones_at_work_side_by_side_share_no_call_id() {
        let pool = pool_with_two_zones("parallel").await;
        let step = || vec![ToolCall { id: "call_0".into(), call_type: "function".into(), function: crate::llm::types::FunctionCall { name: "read".into(), arguments: "{}".into() }, replay: None }];
        let (a, b) = (used_call_ids(&pool, "c1").await, used_call_ids(&pool, "c1").await);
        let (mut one, mut two) = (step(), step());
        own_ids(&mut one, &mut a.lock().unwrap());
        own_ids(&mut two, &mut b.lock().unwrap());
        assert!(one[0].id == "call_0" && two[0].id != "call_0", "the first keeps the server's own");
        drop((a, b));
        assert!(used_call_ids(&pool, "c1").await.lock().unwrap().is_empty(), "kept only while a turn runs");
    }

    /// A chat an older version saved with what the server sent: no ids, one for a whole step, the same in every step.
    #[tokio::test]
    async fn an_older_chats_calls_and_results_are_told_apart_and_the_chat_stays_as_it_was() {
        let pool = pool_with_two_zones("parallel").await;
        sqlx::query("DELETE FROM messages").execute(&pool).await.unwrap();
        sqlx::query("DELETE FROM chat_zones").execute(&pool).await.unwrap();
        let calls = |ids: &[&str]| serde_json::to_string(&ids.iter().enumerate().map(|(i, id)| serde_json::json!({ "id": id, "type": "function", "function": { "name": "read", "arguments": format!("{{\"n\":{i}}}") } })).collect::<Vec<_>>()).unwrap();
        let said = |t: &str| serde_json::json!([{ "type": "text", "text": t }]).to_string();
        let mut at = 0;
        // (role, its calls, whose result, its words)
        for (id, role, ids, of, words) in [
            ("u1", "user", None, None, "go"),
            ("a1", "assistant", Some(vec!["", ""]), None, ""),
            ("t1", "tool", None, Some(""), "one"),
            ("t2", "tool", None, Some(""), "two"),
            ("a2", "assistant", Some(vec!["call_0", "call_0", "good"]), None, ""),
            ("t3", "tool", None, Some("call_0"), "three"),
            ("t4", "tool", None, Some("call_0"), "four"),
            ("t5", "tool", None, Some("good"), "five"),
            // The app closed after the first of these.
            ("a3", "assistant", Some(vec!["call_0", "call_0"]), None, ""),
            ("t6", "tool", None, Some("call_0"), "six"),
        ] {
            at += 10;
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, tool_calls, tool_call_id, created_at) VALUES (?1, 'c1', ?2, ?3, ?4, ?5, ?6)")
                .bind(id).bind(role).bind(said(words)).bind(ids.map(|i| calls(&i))).bind(of).bind(at).execute(&pool).await.unwrap();
        }
        let saved = || async { sqlx::query_as::<_, (String, Option<String>, Option<String>)>("SELECT id, tool_calls, tool_call_id FROM messages ORDER BY created_at").fetch_all(&pool).await.unwrap() };
        let before = saved().await;

        // Sent on: each result right behind its own call, by position; the one cut off by the close is answered too.
        let sent = build_message_history(&pool, "c1", &zone_with_compact_tool(), None).await.unwrap();
        let mut all = std::collections::HashSet::new();
        let mut pairs = Vec::new();
        for (i, m) in sent.iter().enumerate() {
            for (n, c) in m.tool_calls.iter().flatten().enumerate() {
                assert!(!c.id.is_empty() && c.id.len() <= 64 && all.insert(c.id.clone()), "{:?} again or empty", c.id);
                let r = &sent[i + 1 + n];
                assert_eq!(r.tool_call_id.as_ref(), Some(&c.id));
                pairs.push(match &r.content { Some(MessageContent::Text(t)) => t.clone(), _ => String::new() });
            }
        }
        assert_eq!(pairs[..6], ["one", "two", "three", "four", "five", "six"]);
        assert!(pairs.len() == 7 && pairs[6].contains("did not finish"), "{pairs:?}");
        assert!(all.contains("good") && all.contains("call_0"), "a good id is left alone");
        let again = build_message_history(&pool, "c1", &zone_with_compact_tool(), None).await.unwrap();
        assert_eq!(serde_json::to_string(&sent).unwrap(), serde_json::to_string(&again).unwrap(), "the same every time, for the provider's cache");

        // Opened: the window gets them told apart as well.
        let shown = crate::commands::chats::read_messages(&pool, "c1", None).await.unwrap();
        assert_eq!(shown.iter().filter_map(|m| m.tool_call_id.as_deref()).collect::<std::collections::HashSet<_>>().len(), 6);
        assert_eq!(saved().await, before, "opened and sent on, nothing in the chat was changed");

        // Run again after a close: only that step gets ids of its own, and only the call without a result is made.
        assert_eq!(resume::unanswered_calls(&pool, "c1").await.unwrap().unwrap().1.len(), 1);
        resume::own_ids_in_last_step(&pool, "c1").await.unwrap();
        let (step, left) = resume::unanswered_calls(&pool, "c1").await.unwrap().unwrap();
        assert!(step == "a3" && left.len() == 1 && left[0].function.arguments == "{\"n\":1}" && left[0].id != "call_0", "{left:?}");
        assert_eq!(saved().await[..8], before[..8]);
    }

    // T327: some servers call every first call "call_0". One that was condensed away is in no request, and still in the chat.
    #[tokio::test]
    async fn a_calls_id_is_new_to_the_whole_chat() {
        let pool = pool_with_two_zones("parallel").await;
        for (id, calls) in [("a1", r#"[{"id":"call_0","type":"function","function":{"name":"read","arguments":"{}"}}]"#), ("u1", "not json")] {
            sqlx::query("UPDATE messages SET tool_calls = ?1 WHERE id = ?2").bind(calls).bind(id).execute(&pool).await.unwrap();
        }
        assert_eq!(call_ids(&pool, "c1").await, ["call_0".to_string()].into());
    }

    /// An attached file is stored as hidden text, a kind of part no provider knows: with several zones it went out as it was.
    #[tokio::test]
    async fn several_zones_are_sent_attachments_as_one_zone_is() {
        let pool = pool_with_two_zones("parallel").await;
        sqlx::query("UPDATE messages SET content = ?1 WHERE id = 'u1'")
            .bind(r#"[{"type":"text","text":"question"},{"type":"hidden_text","text":"THE FILE"},{"type":"input_audio","input_audio":{"data":"AAAA","format":"wav"}}]"#)
            .execute(&pool)
            .await
            .unwrap();
        for lane in [None, Some("zb")] {
            let sent = serde_json::to_string(&build_message_history(&pool, "c1", &zone_with_compact_tool(), lane).await.unwrap()).unwrap();
            assert!(sent.contains("THE FILE") && !sent.contains("hidden_text") && !sent.contains("input_audio"), "{sent}");
        }
    }

    /// Its answers became the chat's own: the next request held two answers in a row, the second under no name.
    #[tokio::test]
    async fn the_answers_of_a_deleted_zone_stay_out_of_the_chats_own() {
        let pool = pool_with_two_zones("parallel").await;
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('zc', 'Gamma', 'm', 0, 0)").execute(&pool).await.unwrap();
        sqlx::query(
            r#"INSERT INTO messages (id, chat_id, role, content, zone_id, consult_id, created_at) VALUES
             ('b1', 'c1', 'assistant', '[{"type":"text","text":"beta answer"}]', 'zb', NULL, 25),
             ('b2', 'c1', 'assistant', '[{"type":"text","text":"beta asked"}]', 'zb', 'za.k', 26),
             ('g1', 'c1', 'assistant', '[{"type":"text","text":"gamma answer"}]', 'zc', NULL, 27),
             ('u2', 'c1', 'user', '[{"type":"text","text":"and then"}]', NULL, NULL, 30)"#,
        )
        .execute(&pool)
        .await
        .unwrap();
        let sent = || async { build_message_history(&pool, "c1", &zone_with_compact_tool(), None).await.unwrap().into_iter().filter(|m| m.role != "system").collect::<Vec<_>>() };
        crate::commands::zones::delete_zone_in(&pool, "zb").await.unwrap();
        let all = serde_json::to_string(&sent().await).unwrap();
        assert!(all.contains("**Deleted zone:**\\nbeta answer") && all.contains("**Deleted zone (answering Alpha):**\\nbeta asked"), "Gamma answered beside it, so every answer has a name: {all}");
        crate::commands::zones::delete_zone_in(&pool, "zc").await.unwrap();
        let last = sent().await;
        let all = serde_json::to_string(&last).unwrap();
        assert!(all.contains("alpha answer") && !all.contains("beta") && !all.contains("gamma"), "{all}");
        assert!(last.windows(2).all(|w| w[0].role != w[1].role), "{all}");
        assert_eq!(count_sides(&pool).await, 3);
    }

    async fn count_sides(pool: &SqlitePool) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM messages WHERE zone_id IS NOT NULL").fetch_one(pool).await.unwrap()
    }

    async fn last_user_for(pool: &SqlitePool, persp: Option<&str>) -> String {
        let mut out = Vec::new();
        context::build_multi_model_history(pool, "c1", None, persp, None, &mut out).await.unwrap();
        let last = out.last().unwrap();
        assert_eq!(last.role, "user", "the request still ends on the user's message");
        serde_json::to_string(&last.content).unwrap()
    }

    #[tokio::test]
    async fn sequential_zones_see_the_replies_given_before_them() {
        let pool = pool_with_two_zones("sequential").await;
        let seen = last_user_for(&pool, Some("zb")).await;
        assert!(seen.contains("alpha answer"), "{seen}");
        // A zone is never shown its own reply as someone else's.
        assert!(!last_user_for(&pool, None).await.contains("alpha answer"));
    }

    #[tokio::test]
    async fn parallel_zones_answer_blind() {
        let pool = pool_with_two_zones("parallel").await;
        assert!(!last_user_for(&pool, Some("zb")).await.contains("alpha answer"));
    }

    /// A zone asked a question sees the round so far — even in parallel mode,
    /// since looking over the asker's work is the point — and its answer reads
    /// as an answer to whoever asked, apart from its own reply.
    #[tokio::test]
    async fn an_asked_zone_sees_the_round_and_its_answer_is_labelled() {
        let pool = pool_with_two_zones("parallel").await;
        assert!(last_user_for(&pool, Some("zb~za.x")).await.contains("alpha answer"));

        sqlx::query(
            "INSERT INTO messages (id, chat_id, role, content, zone_id, consult_id, created_at) VALUES
             ('b1', 'c1', 'assistant', '[{\"type\":\"text\",\"text\":\"beta checked it\"}]', 'zb', 'za.x', 30)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("UPDATE chats SET perspective_mode = 'sequential' WHERE id = 'c1'")
            .execute(&pool)
            .await
            .unwrap();
        // Beta's own reply this round is another lane, so it sees what it told Alpha.
        let seen = last_user_for(&pool, Some("zb")).await;
        assert!(seen.contains("**Beta (answering Alpha):**"), "{seen}");
        assert!(seen.contains("beta checked it"));
    }

    #[tokio::test]
    async fn ask_zone_is_offered_only_with_someone_to_ask() {
        let pool = pool_with_two_zones("parallel").await;
        let tool = crate::tools::ask_zone::offer(&pool, "c1", "za").await.expect("offered");
        assert_eq!(tool.function.parameters["properties"]["zone"]["enum"], serde_json::json!(["Beta"]));
        // The added zone can ask the chat's own zone back.
        assert!(crate::tools::ask_zone::offer(&pool, "c1", "zb").await.is_some());

        sqlx::query("DELETE FROM chat_zones").execute(&pool).await.unwrap();
        assert!(crate::tools::ask_zone::offer(&pool, "c1", "za").await.is_none(), "alone in the chat");

        sqlx::query("INSERT INTO chat_zones (chat_id, zone_id) VALUES ('c1', 'zb')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"zoneAsk\":\"off\"}')")
            .execute(&pool)
            .await
            .unwrap();
        assert!(crate::tools::ask_zone::offer(&pool, "c1", "za").await.is_none(), "switched off");
    }

}

#[cfg(test)]
mod save_sent_tests {
    use super::*;

    /// A phone whose clock is behind, or ahead, wrote in the chat: what is written next still comes last, here and in a branch.
    #[tokio::test]
    async fn a_message_comes_last_whatever_the_clocks_say() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 'T', 1, 1)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('q', 'c', 'user', '[]', 1000), ('a', 'c', 'assistant', '[]', 2000)").execute(&db).await.unwrap();
        let at = |id: &'static str| sqlx::query_scalar::<_, i64>("SELECT created_at FROM messages WHERE id = ?1").bind(id).fetch_one(&db);
        let send = |id: &'static str, now: i64, replaces: Option<&str>| {
            let (db, ov) = (db.clone(), TurnOverride { replaces: replaces.map(String::from), ..Default::default() });
            async move { save_sent(&db, "c", &ov, id, now, "[]", false).await.unwrap().0.created_at }
        };
        assert_eq!(send("behind", 500, None).await, 2001);
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT updated_at FROM chats").fetch_one(&db).await.unwrap(), 500, "sync's newer wins goes by the real clock");
        assert_eq!(send("right", 3000, None).await, 3000, "a clock that is right is left alone");
        // Edited and sent again on the device that is behind: after what is left, not after what went.
        assert_eq!(send("again", 500, Some("right")).await, 2002);
        assert_eq!((at("q").await.unwrap(), at("a").await.unwrap()), (1000, 2000), "what is there keeps its time");
        // Ten years ahead: what follows is just after it, until that message is edited and sent with the right clock.
        let ahead = now_ts() + 315_360_000_000;
        assert_eq!(send("ahead", ahead, None).await, ahead);
        let unsaid = keep_unsaid(&db, "c", "side").await.unwrap().unwrap();
        assert_eq!((unsaid.created_at, send("next", 4000, None).await), (ahead + 1, ahead + 2));
        let copy = "INSERT INTO chats (id, title, created_at, updated_at) VALUES ('b', 'B', 1, 1)";
        sqlx::query(copy).execute(&db).await.unwrap();
        let mut tx = db.begin_with(crate::db::WRITE).await.unwrap();
        crate::commands::chats::copy_messages_and_attachments(&mut tx, "c", "b", ahead).await.unwrap();
        assert_eq!(message_time(&mut *tx, "b", 4000).await.unwrap(), ahead + 1, "a branch goes on after its own last message");
        tx.commit().await.unwrap();
        assert_eq!(send("mended", 4000, Some("ahead")).await, 4000);
    }

    /// Another chat writes between the look at the message being replaced and its deletion: SQLite refuses that at once
    /// ("database is locked"), unless the lock was taken first.
    #[tokio::test]
    async fn an_edit_sent_while_another_chat_answers_waits_its_turn() {
        let dir = tempfile::tempdir().unwrap();
        let how = sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("t.db")).create_if_missing(true).journal_mode(sqlx::sqlite::SqliteJournalMode::Wal);
        let db = SqlitePool::connect_with(how).await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for q in [
            "INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 'T', 1, 1), ('other', 'O', 1, 1)",
            "INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('old', 'c', 'user', '[]', 10), ('reply', 'c', 'assistant', '[]', 20)",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        let mut answers = db.begin_with(crate::db::WRITE).await.unwrap();
        let save = {
            let db = db.clone();
            tokio::spawn(async move {
                let ov = TurnOverride { replaces: Some("old".into()), client_id: Some("c1".into()), ..Default::default() };
                save_sent(&db, "c", &ov, "new", 30, "[]", false).await
            })
        };
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('x', 'other', 'assistant', '[]', 5)").execute(&mut *answers).await.unwrap();
        answers.commit().await.unwrap();
        let (saved, removed) = save.await.unwrap().unwrap();
        assert_eq!((saved.id.as_str(), removed.unwrap().1.len()), ("new", 2));
        let left: Vec<String> = sqlx::query_scalar("SELECT id FROM messages WHERE chat_id = 'c'").fetch_all(&db).await.unwrap();
        assert_eq!(left, ["new"]);
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT updated_at FROM chats WHERE id = 'c'").fetch_one(&db).await.unwrap(), 30);
        assert!(sent_before(&db, "c", "c1").await.unwrap() && !sent_before(&db, "other", "c1").await.unwrap());
        // Refused (what it replaces is gone): not remembered, so the next try runs.
        let ov = TurnOverride { replaces: Some("old".into()), client_id: Some("c2".into()), ..Default::default() };
        assert!(save_sent(&db, "c", &ov, "new2", 40, "[]", false).await.is_err());
        assert!(!sent_before(&db, "c", "c2").await.unwrap());
        // The wait for a usage limit ends with its continue message saved, not before.
        crate::limit_resume::record(&db, "c", None, 1, 0, false).await.unwrap();
        let ov = TurnOverride { limit_attempt: 1, replaces: Some("old".into()), ..Default::default() };
        assert!(save_sent(&db, "c", &ov, "go", 50, "[]", false).await.is_err());
        assert!(crate::limit_resume::get(&db, "c").await.unwrap().is_some());
        save_sent(&db, "c", &TurnOverride { limit_attempt: 1, ..Default::default() }, "go", 50, "[]", false).await.unwrap();
        assert!(crate::limit_resume::get(&db, "c").await.unwrap().is_none());
        // A queued message leaves its queue's table in the step that saves it: never neither, never both.
        sqlx::query("INSERT INTO pending_messages (id, chat_id, text, hidden, mode, state) VALUES ('p', 'c', 'hi', '[]', 'next', 'queued')").execute(&db).await.unwrap();
        let queued = crate::commands::pending::Pending { id: "p".into(), text: "hi".into(), hidden: vec![], mode: crate::commands::pending::Mode::Next, pick: Default::default(), held: false, asks_first: false, from_agent: false, stops_before: None };
        let ov = TurnOverride { from_queue: vec![queued], ..Default::default() };
        let rows = || sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM pending_messages").fetch_one(&db);
        assert!(save_sent(&db, "c", &TurnOverride { replaces: Some("old".into()), ..ov.clone() }, "q", 60, "[]", false).await.is_err());
        assert_eq!(rows().await.unwrap(), 1, "not saved, still queued");
        save_sent(&db, "c", &ov, "q", 60, "[]", false).await.unwrap();
        assert_eq!(rows().await.unwrap(), 0);
        db.close().await;
    }
}

#[cfg(test)]
mod helper_stop_tests {
    use super::*;

    /// A helper's continue after a usage limit is not on the list of running helpers, so the lead's Stop passed it by.
    #[tokio::test]
    async fn stop_reaches_a_helpers_turn_the_lead_asked_for_and_not_yours() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for q in [
            "INSERT INTO providers (id, name, base_url, default_model, created_at) VALUES ('p', 'p', 'u', 'm', 0)",
            "INSERT INTO zones (id, name, provider_id, model, created_at, updated_at) VALUES ('z', 'z', 'p', 'm', 0, 0)",
            "INSERT INTO chats (id, title, created_at, updated_at) VALUES ('hs', 't', 0, 0)",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        for (id, parent) in [("hs-idle", "hs"), ("hs-deep", "hs-idle"), ("hs-next", "hs"), ("hs-yours", "hs"), ("hs-again", "hs"), ("hs-worker", "hs")] {
            sqlx::query("INSERT INTO chats (id, title, parent_chat_id, initiated_by_zone_id, created_at, updated_at) VALUES (?1, 't', ?2, 'z', 0, 0)")
                .bind(id).bind(parent).execute(&db).await.unwrap();
        }
        let streams: Streams = Default::default();
        let claim = |id: &'static str, agent_driven: bool, autonomous: bool| {
            let streams = streams.clone();
            async move {
                let held = take_turn(&streams, id).await.unwrap();
                held.asked_by(&TurnOverride { agent_driven, autonomous, ..Default::default() });
                held
            }
        };
        let deep = claim("hs-deep", true, false).await;
        let yours = claim("hs-yours", false, false).await;
        let worker = claim("hs-worker", true, true).await;
        // Over, its carry-on on the fallback zone decided and not yet begun.
        let asked = stops_so_far();
        drop(claim("hs-next", true, false).await);
        // The lead's once, then answered again by you (a regenerate claims the chat and says nothing).
        drop(claim("hs-again", true, false).await);
        streams.write().await.remove("hs-again"); // as the turn's end does
        streams.write().await.remove("hs-next");
        let again = take_turn(&streams, "hs-again").await.unwrap();

        let mut targets = vec!["hs".to_string()];
        targets.extend(detached_helpers(None, &db, "hs").await);
        stop_turns(&streams, &mut targets).await;
        assert!(deep.cancel.load(Ordering::SeqCst), "the lead's, two down");
        assert!(stopped_since("hs-next", asked), "and the one about to begin");
        assert!(!yours.cancel.load(Ordering::SeqCst) && !again.cancel.load(Ordering::SeqCst), "yours go on");
        assert!(!worker.cancel.load(Ordering::SeqCst), "a goal's worker keeps the goal's rules");
    }
}

#[cfg(test)]
mod guest_busy_tests {
    use super::*;

    #[test]
    fn a_turn_on_a_guests_own_key_is_never_handed_to_the_fallback_zone() {
        use crate::remote::share::{own_key_refused, GuestRef, GuestTurn};
        let host = Provider { id: "p".into(), name: "P".into(), base_url: "http://127.0.0.1:1/v1".into(), api_key: None, default_model: None, created_at: 0, max_parallel: None, updated_at: 0 };
        let zone = Zone { fallback_zone_id: Some("spare".into()), ..quick_zone(&host, "m".into()) };
        let refused = "provider error: chat/completions 401 Unauthorized: bad key";
        let mut g = GuestRef { id: "g".into(), name: "Gina".into(), icon: None, own_key: None };
        let turn = GuestTurn::enter("c-own", Some(&g));
        assert_eq!(fallback_of("c-own", &zone, false).as_deref(), Some("spare"), "the host pays: as any turn");
        assert_eq!(own_key_refused("c-own", refused), None, "the host's own key is not the guest's business");
        drop(turn);
        g.own_key = Some("p".into());
        let _turn = GuestTurn::enter("c-own", Some(&g));
        assert_eq!(fallback_of("c-own", &zone, false), None);
        assert!(own_key_refused("c-own", refused).unwrap().starts_with("Gina's own API key was refused."));
        assert_eq!(own_key_refused("c-own", "chat/completions 503 Service Unavailable: busy"), None);
    }


    #[tokio::test]
    async fn nothing_of_the_hosts_joins_a_guests_running_turn_by_itself() {
        use crate::remote::share::{GuestRef, GuestTurn};
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c-mid', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO plans (id, chat_id, zone_id, title, goal, context, steps, status, created_at, updated_at) VALUES ('p', 'c-mid', 'z', 't', 'g', '', '[]', 'approved', 0, 0)").execute(&db).await.unwrap();
        let host = Provider { id: "p".into(), name: "P".into(), base_url: "http://127.0.0.1:1/v1".into(), api_key: None, default_model: None, created_at: 0, max_parallel: None, updated_at: 0 };
        let zone = Zone { tool_config: r#"{"lead": {}}"#.into(), ..quick_zone(&host, "m".into()) };
        let steer = crate::commands::pending::Pending { id: "s".into(), text: "Shorter, please.".into(), hidden: vec!["SKILL".into()], mode: crate::commands::pending::Mode::Steer, pick: Default::default(), held: false, asks_first: false, from_agent: false, stops_before: None };
        assert!(asks_lead_itself(&db, "c-mid", &zone).await && turns_plan(&db, "c-mid", "z").await.is_some());
        assert_eq!(steer_words(&steer, "c-mid"), "Shorter, please.\n\nSKILL");
        let _turn = GuestTurn::enter("c-mid", Some(&GuestRef { id: "g".into(), name: "Gina".into(), icon: None, own_key: None }));
        assert!(!asks_lead_itself(&db, "c-mid", &zone).await, "the lead would be shown the host's changes");
        assert!(turns_plan(&db, "c-mid", "z").await.is_none());
        assert_eq!(steer_words(&steer, "c-mid"), "Shorter, please.");
    }

    #[test]
    fn a_guest_message_into_a_running_turn_is_refused_not_queued_as_the_hosts() {
        let guest = TurnOverride { guest: Some(crate::remote::share::GuestRef { id: "g".into(), name: "Gina".into(), icon: None, own_key: None }), ..TurnOverride::default() };
        assert!(!queues_when_busy(&guest));
        assert!(queues_when_busy(&TurnOverride::default()));
    }

    #[tokio::test]
    async fn of_many_turns_that_begin_at_once_in_a_chat_one_does() {
        let streams = Arc::new(RwLock::new(HashMap::new()));
        let all = (0..32).map(|_| { let s = streams.clone(); tokio::spawn(async move { take_turn(&s, "c").await }) });
        let begun: Vec<Held> = futures_util::future::join_all(all).await.into_iter().filter_map(|r| r.unwrap()).collect();
        assert_eq!(begun.len(), 1);
        assert!(take_turn(&streams, "c").await.is_none() && take_turn(&streams, "d").await.is_some());
    }

    /// A page reloaded during a new answer: the server drops the request, and the turn in it. The chat said "Working…" for
    /// good, and Stop set a flag nobody read.
    #[tokio::test]
    async fn a_turn_that_dies_or_is_dropped_lets_its_chat_go() {
        let streams: Streams = Default::default();
        let (told, tells) = std::sync::mpsc::channel();
        let free = || async {
            for _ in 0..200 {
                if streams.read().await.is_empty() { return true }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            false
        };
        for panics in [false, true] {
            let (s, told) = (streams.clone(), told.clone());
            let turn = tokio::spawn(async move {
                let mut held = take_turn(&s, "c").await.unwrap();
                held.lost = Some(Box::new(move || told.send(()).unwrap()));
                assert!(!panics, "a panic in the turn");
                std::future::pending::<()>().await;
            });
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            turn.abort();
            assert!(free().await, "still running (panics: {panics})");
            assert!(tells.recv_timeout(std::time::Duration::from_secs(1)).is_ok(), "and its windows are told");
        }

        // One that ended as it should leaves the chat's next turn alone.
        let ended = take_turn(&streams, "c").await.unwrap();
        streams.write().await.clear();
        let _next = take_turn(&streams, "c").await.unwrap();
        drop(ended);
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(streams.read().await.contains_key("c"));
    }
}
