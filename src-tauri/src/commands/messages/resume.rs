//! Resuming a run the app did not finish (0.22.0).
//!
//! Every completed step of a turn is already in the database the moment it
//! completes — the assistant message with its tool calls, then each result — so
//! "resume from the last completed step" needs no checkpoint of its own: the
//! transcript *is* the checkpoint. What was missing is knowing that a turn did
//! not finish, and a way to start it again without the user retyping anything.
//!
//! The session event log carries both halves. Every turn opens with
//! `turn_start` and, since 0.22.0, always closes with one of [`ENDINGS`]
//! (`run_participant_turn` writes the ending on every early return). So:
//!
//! - **Crash**: the latest turn has no ending at all — the app quit, crashed or
//!   was killed while it ran. Only offered while the transcript itself says the
//!   work was mid-flight (it ends on the user, a tool result, or a tool call);
//!   a turn whose answer was saved and only the ending line was lost is done.
//! - **Outage**: the turn ended in `turn_error` that [`is_transient`] judged a
//!   provider being down or busy, not a bad key or an unknown model.
//! - **Stopped** (0.23.3): the user pressed Stop. Offered in its own chat only
//!   (Continue), never in the launch list: a stop is on purpose.
//!
//! Side by side, each column has its own turns: a crash or a Stop goes on with every column it cut off, also when the
//! chat's own answer was already whole.
//!
//! Resume runs the primary again with a note saying what happened. A tool call
//! that never got its result is answered by the history builder with a
//! stand-in, so the provider accepts the request and the model knows to check.

use super::{
    first_line, flush_pending_after, run_agentic_loop, EngineCtx, StreamPayload, StreamSink,
    TurnOverride,
};
use crate::commands::now_ts;
use crate::error::{AppError, AppResult};
use crate::events::{last_message, next_message};
use serde::Serialize;
use sqlx::SqlitePool;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// The events that end a turn. `resumed` is written on the interrupted turn
/// when it is picked up again, so it is not offered twice.
const ENDINGS: &[&str] = &["turn_end", "cancelled", "spend_limit", "turn_error", "resumed"];

/// Noted on a turn whose half-written answer was kept when the app closed (`partial`).
pub const CUT_OFF: &str = "answer_cut_off";

/// How far back the startup scan looks. A run interrupted last month is not
/// one anybody is waiting on; it can still be resumed from its own chat.
const SCAN_WINDOW_MS: i64 = 7 * 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Interrupted {
    pub chat_id: String,
    pub chat_title: String,
    pub turn_id: String,
    /// `"crash"`, `"outage"`, `"stopped"`, `"gave_up"` (waiting for a usage limit) or (only in `TurnState::failed`) `"failed"`.
    pub reason: &'static str,
    /// The provider's error, for an outage.
    pub error: Option<String>,
    pub at: i64,
    /// The chat's own answer is whole: only columns beside it were cut off.
    #[serde(skip)]
    pub side_only: bool,
}

/// A loop-guard stop in the chat's latest turn, kept across a reload.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunawayNotice {
    pub id: String,
    pub label: String,
    pub zone_id: Option<String>,
    pub at: i64,
}

/// The chat's token limit stopped its latest turn and is still in force.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SpendStop {
    pub spent: i64,
    pub cap: i64,
    pub mid_turn: bool,
    pub at: i64,
}

/// A line saying why the latest turn stopped (an automation's daily limit).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StopNote {
    pub text: String,
    pub at: i64,
}

/// What a chat's last run left for the user to see when it is opened.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnState {
    pub running: bool,
    /// The chat's own answer is still being written: false while only the zones beside it are at work.
    pub answering: bool,
    pub interrupted: Option<Interrupted>,
    /// The latest turn failed outright (a refused request, a bad key) and nothing has run or been said since: the red card and its Retry, kept across a reload and a restart. Reason `"failed"`.
    pub failed: Option<Interrupted>,
    pub runaway: Vec<RunawayNotice>,
    /// The token-limit card, kept across a reload and shown in every window. Never sent to a guest.
    pub spend_stop: Option<SpendStop>,
    pub stop_note: Option<StopNote>,
    /// Told in the latest turn: that the model has no more room for the chat's oldest messages.
    pub left_out: Vec<StopNote>,
    /// Waiting for the plan's usage limit to reset (0.23.0).
    pub limit_resume: Option<crate::limit_resume::LimitResume>,
    /// The provider an unattended run is queued behind, for a window opened after the wait began (the `queued` stream event is gone by then).
    pub queued_for: Option<String>,
    /// It asks before anything with an effect, whatever its zone allows (Run once): "always", or "now", until the user's next message.
    pub asks_first: Option<&'static str>,
    /// What is being written now, as far as it goes: empty for a locked chat.
    pub writing: Vec<super::partial::Writing>,
    /// How long each running lane's turn has been writing: empty like `writing`.
    pub timings: Vec<super::partial::Timing>,
    /// The zones beside the chat's own whose turns run now: empty like `writing`.
    pub lanes: Vec<String>,
}

/// Has this turn written its ending?
pub async fn turn_ended(db: &SqlitePool, chat_id: &str, turn_id: &str) -> bool {
    let kinds = ENDINGS.iter().map(|k| format!("'{k}'")).collect::<Vec<_>>().join(",");
    sqlx::query_scalar::<_, i64>(&format!(
        "SELECT COUNT(*) FROM session_events WHERE chat_id = ?2 AND turn_id = ?1 AND kind IN ({kinds})"
    ))
    .bind(turn_id)
    .bind(chat_id)
    .fetch_one(db)
    .await
    .map(|n| n > 0)
    // A log that cannot be read must not add a second ending.
    .unwrap_or(true)
}

/// A provider that is down or busy, as opposed to one refusing the request.
pub fn is_transient(e: &AppError) -> bool {
    match e {
        AppError::Http(_) => true,
        AppError::Provider(m) | AppError::Other(m) => transient_message(m),
        _ => false,
    }
}

/// The calls of the chat's last step that never got a result, with the message they are in: what a close came
/// between. None when that step was answered whole, or the chat went on after it.
pub async fn unanswered_calls(db: &SqlitePool, chat_id: &str) -> AppResult<Option<(String, Vec<crate::llm::types::ToolCall>)>> {
    let rows: Vec<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT id, role, tool_calls, tool_call_id FROM messages WHERE chat_id = ?1 AND zone_id IS NULL ORDER BY created_at DESC, rowid DESC LIMIT 100",
    )
    .bind(chat_id)
    .fetch_all(db)
    .await?;
    let mut answered = Vec::new();
    for (id, role, calls, answers) in rows {
        match role.as_str() {
            "tool" => answered.extend(answers),
            "assistant" => {
                let mut calls: Vec<crate::llm::types::ToolCall> = calls.and_then(|c| serde_json::from_str(&c).ok()).unwrap_or_default();
                // An older version saved calls with one id for several: a result answers one of them, the first.
                calls.retain(|c| answered.iter().position(|a| *a == c.id).map(|i| answered.swap_remove(i)).is_none());
                return Ok((!calls.is_empty()).then_some((id, calls)));
            }
            _ => return Ok(None),
        }
    }
    Ok(None)
}

/// Before a close's unanswered calls are run again: a step an older version saved with empty ids, or one for several calls,
/// is saved with one each, or their results would be told apart by nothing. No other step is changed.
pub(super) async fn own_ids_in_last_step(db: &SqlitePool, chat_id: &str) -> AppResult<()> {
    let mut rows = sqlx::query_as::<_, crate::db::models::Message>(&format!(
        "SELECT {} FROM messages WHERE chat_id = ?1 AND zone_id IS NULL ORDER BY created_at DESC, rowid DESC LIMIT 100",
        super::MSG_COLS
    ))
    .bind(chat_id)
    .fetch_all(db)
    .await?;
    rows.reverse();
    let Some(step) = rows.iter().rposition(|m| m.role == "assistant") else { return Ok(()) };
    let mut rows = rows.split_off(step);
    let was: Vec<_> = rows.iter().map(|m| (m.tool_calls.clone(), m.tool_call_id.clone())).collect();
    super::own_row_ids(&mut rows);
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    for (m, _) in rows.iter().zip(was).filter(|(m, was)| (&m.tool_calls, &m.tool_call_id) != (&was.0, &was.1)) {
        sqlx::query("UPDATE messages SET tool_calls = ?1, tool_call_id = ?2 WHERE id = ?3")
            .bind(&m.tool_calls)
            .bind(&m.tool_call_id)
            .bind(&m.id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// The number the turn's next source gets: 1, or after those its answer has from before a close or a Stop.
pub(super) async fn next_source(db: &SqlitePool, chat_id: &str, zone: Option<&str>, consult: Option<&str>) -> AppResult<u32> {
    let results: Vec<String> = sqlx::query_scalar(
        "SELECT content FROM messages WHERE chat_id = ?1 AND role = 'tool' AND zone_id IS ?2 AND consult_id IS ?3
            AND (created_at, rowid) > (SELECT created_at, rowid FROM messages WHERE chat_id = ?1 AND role = 'user' ORDER BY created_at DESC, rowid DESC LIMIT 1)
          ORDER BY created_at, rowid",
    )
    .bind(chat_id)
    .bind(zone)
    .bind(consult)
    .fetch_all(db)
    .await?;
    let mut next = 1;
    for part in results.iter().flat_map(|r| serde_json::from_str::<Vec<crate::llm::types::ContentPart>>(r).unwrap_or_default()) {
        if let crate::llm::types::ContentPart::Text { text } = part {
            crate::tools::citations::renumber_refs(text, &mut next);
        }
    }
    Ok(next)
}

/// The text form of [`is_transient`]: an HTTP status if the message carries
/// one (408, 429 and 5xx are transient), else the wording of a dead socket.
pub fn transient_message(m: &str) -> bool {
    for word in m.split(|c: char| !c.is_ascii_digit()) {
        if word.len() == 3 {
            if let Ok(code) = word.parse::<u16>() {
                if (400..600).contains(&code) {
                    return code == 408 || code == 429 || code >= 500;
                }
            }
        }
    }
    let m = m.to_lowercase();
    ["dropped", "timed out", "timeout", "connection", "couldn't connect", "error sending request", "unreachable", "overloaded", "rate limit", crate::error::WEB_PAGE]
        .iter()
        .any(|w| m.contains(w))
}

/// The decision, on plain data so it can be tested: the latest turn's events
/// in order (`kind`, `detail`), and the chat's last primary message
/// (`role`, has tool calls).
fn classify(events: &[(String, Option<String>)], last: Option<(&str, bool)>) -> Option<(&'static str, Option<String>)> {
    let ending = events.iter().rev().find(|(k, _)| ENDINGS.contains(&k.as_str()));
    match ending {
        None => {
            let mid_flight = events.iter().any(|(k, _)| k == CUT_OFF) || match last {
                Some(("assistant", has_calls)) => has_calls,
                Some(_) => true,
                None => false,
            };
            mid_flight.then_some(("crash", None))
        }
        Some((k, detail)) if k == "turn_error" => {
            let d: serde_json::Value = detail.as_deref().and_then(|d| serde_json::from_str(d).ok())?;
            if d.get("transient").and_then(|t| t.as_bool()) != Some(true) {
                return None;
            }
            Some(("outage", d.get("error").and_then(|e| e.as_str()).map(str::to_string)))
        }
        Some((k, _)) if k == "cancelled" => Some(("stopped", None)),
        Some(_) => None,
    }
}

/// The error a turn ended on when it was not an outage (a bad request, a refused call): the card's Retry runs it again.
fn failed_error(events: &[(String, Option<String>)], last: Option<(&str, bool)>) -> Option<String> {
    let (k, detail) = events.iter().rev().find(|(k, _)| ENDINGS.contains(&k.as_str()))?;
    // An answer was saved, or the message it answered is gone: nothing is left to run again.
    if matches!(last, None | Some(("assistant", false))) {
        return None;
    }
    let d: serde_json::Value = detail.as_deref().and_then(|d| serde_json::from_str(d).ok())?;
    let error = d.get("error").and_then(|e| e.as_str());
    match k.as_str() {
        "turn_error" => Some(error.unwrap_or_default().to_string()),
        // The guests' daily limit says why it stopped: the host may raise it and go on. The session's own limit has its own card.
        "spend_limit" => error.map(str::to_string),
        _ => None,
    }
}

/// A lane whose latest turn a limit stopped: the chat's own answer (`lane` None) or one of its other zones.
struct LaneStop {
    lane: Option<String>,
    /// None: it was still waiting to start.
    turn_id: Option<String>,
    detail: serde_json::Value,
    /// Cut off by a close, not by Stop or a limit.
    closed: bool,
    /// It had begun its work, in this turn or an earlier one of the round: one the limit stopped before its first step leaves that as it was.
    mid_turn: bool,
    at: i64,
}

impl LaneStop {
    /// Stopped by the chat's token limit, not a guests' or an automation's.
    fn at_token_limit(&self) -> bool {
        self.detail.get("spent").is_some()
    }
}

/// The lanes still stopped at a limit (or, with `by_user`, by Stop or a close) in the latest round: the chat's own
/// first, then its zones in their order. Every lane has its own turns, so each is read by its own last one.
async fn stopped_lanes(db: &SqlitePool, chat_id: &str, by_user: bool) -> Vec<LaneStop> {
    let since: Option<(i64, i64)> = sqlx::query_as(&format!(
        "SELECT created_at, {} FROM session_events e WHERE chat_id = ?1 AND kind = 'turn_start' AND zone_id IS NULL
         ORDER BY created_at DESC, rowid DESC LIMIT 1",
        last_message("e")
    ))
    .bind(chat_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten();
    let Some((since, asked)) = since else { return Vec::new() };
    if events_since(db, chat_id, since, "'messages_removed'").await {
        return Vec::new();
    }
    // From the message they all answer: another zone may have begun before the chat's own did.
    let kinds = ENDINGS.iter().map(|k| format!("'{k}'")).collect::<Vec<_>>().join(",");
    let rows: Vec<(Option<String>, Option<String>, String, Option<String>, i64, i64)> = sqlx::query_as(&format!(
        "SELECT zone_id, turn_id, kind, detail, created_at, {} FROM session_events e
         WHERE chat_id = ?1 AND kind IN ('turn_start', '{CUT_OFF}', {kinds}) AND {} >= COALESCE(
             (SELECT MAX(created_at) FROM messages WHERE chat_id = ?1 AND role = 'user' AND created_at <= ?2), ?2)
         ORDER BY created_at, rowid",
        next_message("e"),
        last_message("e")
    ))
    .bind(chat_id)
    .bind(asked)
    .fetch_all(db)
    .await
    .unwrap_or_default();
    let mut last = std::collections::HashMap::new();
    let mut begun = std::collections::HashSet::new();
    let mut half = std::collections::HashSet::new();
    // The zones that were to answer beside the chat's own, as its latest turn found them.
    let mut beside: Vec<String> = Vec::new();
    for row in rows {
        let detail: serde_json::Value = row.3.as_deref().and_then(|d| serde_json::from_str(d).ok()).unwrap_or_default();
        match row.2.as_str() {
            CUT_OFF => {
                half.extend(row.1.clone());
                continue;
            }
            "turn_start" if row.0.is_none() => beside = serde_json::from_value(detail["beside"].clone()).unwrap_or_default(),
            "cancelled" | "turn_error" => _ = begun.insert(row.0.clone()),
            "spend_limit" if detail["midTurn"].as_bool().unwrap_or(true) => _ = begun.insert(row.0.clone()),
            "turn_end" => _ = begun.remove(&row.0),
            _ => {}
        }
        last.insert(row.0.clone(), row);
    }
    // A close leaves a turn without an ending, or one taken up again after it (or after Stop) that never began anew.
    let open = |kind: &str, detail: Option<&str>| kind == "turn_start" || (kind == "resumed" && detail.is_some_and(|d| serde_json::from_str::<serde_json::Value>(d).map_or(true, |d| d.get("again").is_some())));
    // Columns still waiting to start when a close came (a Stop leaves them be).
    let closed_round = by_user && last.values().any(|r| open(&r.2, r.3.as_deref())) && !last.values().any(|r| r.2 == "cancelled");
    let zones: Vec<String> = sqlx::query_scalar("SELECT zone_id FROM chat_zones WHERE chat_id = ?1 ORDER BY rowid")
        .bind(chat_id)
        .fetch_all(db)
        .await
        .unwrap_or_default();
    let mut out = Vec::new();
    for lane in std::iter::once(None).chain(zones.into_iter().map(Some)) {
        let Some((_, turn_id, kind, detail, at, next)) = last.remove(&lane) else {
            if closed_round && lane.as_ref().is_some_and(|z| beside.contains(z)) {
                out.push(LaneStop { lane, turn_id: None, detail: serde_json::Value::Null, closed: true, mid_turn: false, at: since });
            }
            continue;
        };
        let Some(turn_id) = turn_id else { continue };
        let closed = by_user && open(&kind, detail.as_deref());
        let detail = match kind.as_str() {
            "spend_limit" => match detail.and_then(|d| serde_json::from_str(&d).ok()) {
                Some(d) => d,
                None => continue,
            },
            "cancelled" if by_user => serde_json::Value::Null,
            "resumed" if closed => serde_json::Value::Null,
            // Its answer was saved and only the ending line was lost: done.
            "turn_start" if closed && (half.contains(&turn_id) || !answered_whole(db, chat_id, lane.as_deref(), next).await) => serde_json::Value::Null,
            _ => continue,
        };
        out.push(LaneStop { mid_turn: closed || begun.contains(&lane), lane, turn_id: Some(turn_id), detail, closed, at });
    }
    out
}

/// Did this lane, since its turn began, end on an answer that asks for nothing more?
async fn answered_whole(db: &SqlitePool, chat_id: &str, lane: Option<&str>, since: i64) -> bool {
    let last: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT role, tool_calls FROM messages WHERE chat_id = ?1 AND zone_id IS ?2 AND consult_id IS NULL AND role != 'user' AND created_at >= ?3
         ORDER BY created_at DESC, rowid DESC LIMIT 1",
    )
    .bind(chat_id)
    .bind(lane)
    .bind(since)
    .fetch_optional(db)
    .await
    .ok()
    .flatten();
    last.is_some_and(|(role, calls)| role == "assistant" && calls.is_none_or(|c| matches!(c.trim(), "" | "[]")))
}

/// The chat's own answer is whole, but Stop or a close cut off a column beside it.
async fn side_cut(db: &SqlitePool, chat_id: &str) -> Option<Interrupted> {
    let (turn_id, at, chat_title): (String, i64, String) = sqlx::query_as(&format!(
        "SELECT e.turn_id, e.created_at, c.title FROM session_events e JOIN chats c ON c.id = e.chat_id
         WHERE e.chat_id = ?1 AND e.kind = 'turn_start' AND e.zone_id IS NULL AND e.turn_id IS NOT NULL
           AND EXISTS (SELECT 1 FROM chat_zones WHERE chat_id = ?1)
           -- Unless it was added while the first column worked: that column's next step has answered it.
           AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.chat_id = ?1 AND m.role = 'user' AND m.created_at > {} AND NOT EXISTS (
               SELECT 1 FROM messages a WHERE a.chat_id = ?1 AND a.role = 'assistant' AND a.zone_id IS NULL AND a.consult_id IS NULL AND (a.created_at, a.rowid) > (m.created_at, m.rowid)))
           AND NOT EXISTS (SELECT 1 FROM session_events f WHERE f.chat_id = ?1 AND f.turn_id = e.turn_id AND f.kind IN ('turn_error', 'spend_limit'))
         ORDER BY e.created_at DESC, e.rowid DESC LIMIT 1",
        last_message("e")
    ))
    .bind(chat_id)
    .fetch_optional(db)
    .await
    .ok()??;
    let cut: Vec<LaneStop> = stopped_lanes(db, chat_id, true).await.into_iter().filter(|l| l.lane.is_some() && l.detail.is_null()).collect();
    if cut.is_empty() || edited_since(db, chat_id, at).await {
        return None;
    }
    let reason = if cut.iter().any(|l| !l.closed) { "stopped" } else { "crash" };
    Some(Interrupted { chat_id: chat_id.to_string(), chat_title, turn_id, reason, error: None, at, side_only: true })
}

/// What a chat offers to go on with: its own unfinished turn, else a column's.
async fn offered_turn(db: &SqlitePool, chat_id: &str) -> Option<Interrupted> {
    match interrupted_turn(db, chat_id).await {
        Some(i) => Some(i),
        None => side_cut(db, chat_id).await,
    }
}

/// What a limit left to say about the latest round: nothing once a lane ran again, a message was edited or removed,
/// or (the token limit) the limit in force now is above what was spent.
pub(crate) async fn limit_stop(db: &SqlitePool, chat_id: &str) -> (Option<SpendStop>, Option<StopNote>) {
    let stops = stopped_lanes(db, chat_id, false).await;
    let Some(first) = stops.iter().map(|l| l.at).min() else { return (None, None) };
    if edited_since(db, chat_id, first).await {
        return (None, None);
    }
    let note = stops.iter().rev().find_map(|l| Some(StopNote { text: l.detail["note"].as_str()?.to_string(), at: l.at }));
    let cap = super::max_session_tokens(db, chat_id).await;
    let held: Vec<&LaneStop> = stops.iter().filter(|l| l.at_token_limit()).collect();
    let card = held.iter().filter_map(|l| l.detail["spent"].as_i64()).max().filter(|spent| cap > 0 && *spent >= cap).map(|spent| SpendStop {
        spent,
        cap,
        mid_turn: held.iter().any(|l| l.mid_turn),
        at: held.iter().map(|l| l.at).max().unwrap_or_default(),
    });
    (card, note)
}

/// The chat's latest primary turn, if the app did not finish it.
pub async fn interrupted_turn(db: &SqlitePool, chat_id: &str) -> Option<Interrupted> {
    turn_to_resume(db, chat_id, false).await
}

/// Did something since the turn began take its failure off the table: messages removed, or a usage-limit wait that carries on by itself? (An edit takes the *card* away, see [`edited_since`], but Retry still runs the edited message.)
async fn failure_cleared(db: &SqlitePool, chat_id: &str, since: i64) -> bool {
    events_since(db, chat_id, since, "'messages_removed', 'limit_wait'").await
}

/// Was a user message edited since the turn began?
async fn edited_since(db: &SqlitePool, chat_id: &str, since: i64) -> bool {
    events_since(db, chat_id, since, "'message_edited'").await
}

async fn events_since(db: &SqlitePool, chat_id: &str, since: i64, kinds: &str) -> bool {
    sqlx::query_scalar::<_, i64>(&format!(
        "SELECT COUNT(*) FROM session_events WHERE chat_id = ?1 AND created_at >= ?2 AND kind IN ({kinds})",
    ))
    .bind(chat_id)
    .bind(since)
    .fetch_one(db)
    .await
    .map(|n| n > 0)
    .unwrap_or(true)
}

/// [`interrupted_turn`], or with `retry` also a turn that failed outright (reason `failed`): only the failed-answer card's Retry asks for that, never the launch list or the chat's resume card.
pub async fn turn_to_resume(db: &SqlitePool, chat_id: &str, retry: bool) -> Option<Interrupted> {
    let (turn_id, at, next): (String, i64, i64) = sqlx::query_as(&format!(
        "SELECT turn_id, created_at, {} FROM session_events e
         WHERE chat_id = ?1 AND kind = 'turn_start' AND zone_id IS NULL AND turn_id IS NOT NULL
         ORDER BY created_at DESC, rowid DESC LIMIT 1",
        next_message("e")
    ))
    .bind(chat_id)
    .fetch_optional(db)
    .await
    .ok()??;
    let mut events: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT kind, detail FROM session_events WHERE chat_id = ?2 AND turn_id = ?1 ORDER BY created_at, rowid", // the index starts with the chat
    )
    .bind(&turn_id)
    .bind(chat_id)
    .fetch_all(db)
    .await
    .ok()?;
    // The half answer was deleted since: what is left of the chat says whether anything is unfinished.
    let removed = events_since(db, chat_id, at, "'messages_removed'").await;
    if removed {
        events.retain(|(k, _)| k != CUT_OFF);
    }
    // An answer from before this turn began is not its answer: a close cut it off again before it wrote anything.
    let last: Option<(String, Option<String>, bool)> = sqlx::query_as(
        "SELECT role, tool_calls, created_at < ?2 FROM messages WHERE chat_id = ?1 AND zone_id IS NULL
         ORDER BY created_at DESC, rowid DESC LIMIT 1",
    )
    .bind(chat_id)
    .bind(next)
    .fetch_optional(db)
    .await
    .ok()?;
    let last = last.as_ref().map(|(role, calls, before)| {
        (role.as_str(), (*before && !removed) || calls.as_deref().is_some_and(|c| c.trim() != "[]" && !c.trim().is_empty()))
    });
    // The wait for a usage limit was given up since this turn began: said until something else is sent.
    let gave_up: Option<String> = sqlx::query_scalar("SELECT label FROM session_events WHERE chat_id = ?1 AND created_at >= ?2 AND kind = 'limit_gave_up' ORDER BY created_at DESC, rowid DESC LIMIT 1")
        .bind(chat_id)
        .bind(at)
        .fetch_optional(db)
        .await
        .ok()?;
    let (reason, error) = match gave_up.filter(|_| !removed).map(|why| ("gave_up", Some(why))).or_else(|| classify(&events, last)) {
        Some(c) => c,
        None if retry && !failure_cleared(db, chat_id, at).await => match failed_error(&events, last) {
            Some(e) => ("failed", Some(e)),
            None if stopped_lanes(db, chat_id, false).await.iter().any(LaneStop::at_token_limit) => ("limit", None),
            None => return None,
        },
        None if retry => return None,
        None => return None,
    };
    let chat_title: String = sqlx::query_scalar("SELECT title FROM chats WHERE id = ?1")
        .bind(chat_id)
        .fetch_optional(db)
        .await
        .ok()??;
    Some(Interrupted { chat_id: chat_id.to_string(), chat_title, turn_id, reason, error, at, side_only: false })
}

/// Every recently interrupted run that is not running now — what the window
/// shows on launch, and `GET /api/interrupted`.
pub async fn list_interrupted(ctx: &EngineCtx) -> Vec<Interrupted> {
    let chats: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT e.chat_id FROM session_events e JOIN chats c ON c.id = e.chat_id
         WHERE e.kind = 'turn_start' AND e.zone_id IS NULL AND e.created_at > ?1",
    )
    .bind(now_ts() - SCAN_WINDOW_MS)
    .fetch_all(&ctx.db)
    .await
    .unwrap_or_default();
    let chats = crate::chat_lock::of_open_chats(&ctx.db, chats, |id| id).await.unwrap_or_default();
    let running = ctx.active_streams.read().await;
    let mut out = Vec::new();
    for id in chats.into_iter().filter(|id| !running.contains_key(id)) {
        // Few chats have one, and `owns` reads through every run: asked last.
        let Some(i) = offered_turn(&ctx.db, &id).await.filter(|i| i.reason != "stopped") else { continue };
        if crate::limit_resume::get(&ctx.db, &id).await.ok().flatten().is_none() && !crate::goals::is_goal_chat(&ctx.db, &id).await && !crate::triggers::restart::owns(&ctx.db, &id).await {
            out.push(i);
        }
    }
    out.sort_by(|a, b| b.at.cmp(&a.at));
    out
}

/// One chat's state for the window: running, interrupted, and the loop-guard
/// stops of its latest turn (including a sub-agent's, raised to this chat).
pub async fn turn_state(ctx: &EngineCtx, chat_id: &str) -> TurnState {
    let running = ctx.active_streams.read().await.contains_key(chat_id);
    let limit_resume = crate::limit_resume::get(&ctx.db, chat_id).await.ok().flatten();
    // A turn waiting out a usage limit is not offered as interrupted too.
    let interrupted = if running || limit_resume.is_some() { None } else { offered_turn(&ctx.db, chat_id).await };
    let runaway = sqlx::query_as::<_, (String, String, Option<String>, i64)>(
        "SELECT id, label, zone_id, created_at FROM session_events
         WHERE chat_id = ?1 AND kind = 'runaway' AND created_at >= COALESCE(
             (SELECT MAX(created_at) FROM session_events
              WHERE chat_id = ?1 AND kind = 'turn_start' AND zone_id IS NULL), 0)
         ORDER BY created_at",
    )
    .bind(chat_id)
    .fetch_all(&ctx.db)
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|(id, label, zone_id, at)| RunawayNotice { id, label, zone_id, at })
    .collect();
    let left_out = sqlx::query_as::<_, (String, i64)>(
        "SELECT json_extract(detail, '$.note'), created_at FROM session_events
         WHERE chat_id = ?1 AND kind = 'compacted' AND json_extract(detail, '$.note') IS NOT NULL AND created_at >= COALESCE(
             (SELECT MAX(created_at) FROM session_events
              WHERE chat_id = ?1 AND kind = 'turn_start' AND zone_id IS NULL), 0)
         ORDER BY created_at",
    )
    .bind(chat_id)
    .fetch_all(&ctx.db)
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|(text, at)| StopNote { text, at })
    .collect();
    let queued_for = if running { queued_provider(&ctx.db, chat_id).await } else { None };
    let failed = if running || limit_resume.is_some() || interrupted.is_some() {
        None
    } else {
        match turn_to_resume(&ctx.db, chat_id, true).await.filter(|i| i.reason == "failed") {
            Some(i) if !edited_since(&ctx.db, chat_id, i.at).await => Some(i),
            _ => None,
        }
    };
    let asks_first = crate::triggers::restart::asks_how(&ctx.db, chat_id).await;
    let (spend_stop, stop_note) = if running { (None, None) } else { limit_stop(&ctx.db, chat_id).await };
    // A goal goes on with its own chats: a button here would do the work a second time.
    let (interrupted, failed, stop_note) = match interrupted.as_ref().or(failed.as_ref()).map(|i| i.at) {
        Some(at) if crate::goals::is_goal_chat(&ctx.db, chat_id).await => {
            (None, None, stop_note.or(Some(StopNote { text: "Stopped: this turn was cut short. Its goal sees to that; look at the goal's page".into(), at })))
        }
        _ => (interrupted, failed, stop_note),
    };
    let answering = running && !answered(&ctx.db, chat_id).await;
    let open = running && crate::chat_lock::ensure_open(&ctx.db, chat_id).await.is_ok();
    let (writing, timings, lanes) = if open { (super::partial::writing(chat_id), super::partial::timings(chat_id), super::partial::lanes(chat_id)) } else { Default::default() };
    TurnState { running, answering, interrupted, failed, runaway, spend_stop, stop_note, left_out, limit_resume, queued_for, asks_first, writing, timings, lanes }
}

/// The chat's own latest answer ended and nothing was sent since.
async fn answered(db: &SqlitePool, chat_id: &str) -> bool {
    let kinds = ENDINGS.iter().map(|k| format!("'{k}'")).collect::<Vec<_>>().join(",");
    sqlx::query_scalar::<_, i64>(&format!(
        "SELECT COUNT(*) FROM session_events e WHERE e.chat_id = ?1 AND e.kind IN ({kinds})
           AND e.turn_id = (SELECT turn_id FROM session_events WHERE chat_id = ?1 AND kind = 'turn_start' AND zone_id IS NULL
                             ORDER BY created_at DESC, rowid DESC LIMIT 1)
           AND NOT EXISTS (SELECT 1 FROM messages m WHERE m.chat_id = ?1 AND m.role = 'user' AND m.created_at >= {})",
        next_message("e")
    ))
    .bind(chat_id)
    .fetch_one(db)
    .await
    .is_ok_and(|n| n > 0)
}

/// The provider named by the chat's latest queue event, when it is still waiting (`queued` with no `queue_done` after it).
pub async fn queued_provider(db: &SqlitePool, chat_id: &str) -> Option<String> {
    let (kind, label): (String, String) = sqlx::query_as("SELECT kind, label FROM session_events WHERE chat_id = ?1 AND kind IN ('queued', 'queue_done') ORDER BY created_at DESC, rowid DESC LIMIT 1")
        .bind(chat_id)
        .fetch_optional(db)
        .await
        .ok()??;
    (kind == "queued").then(|| label.strip_prefix("Waiting for ").unwrap_or(&label).to_string())
}

/// Why the chat's latest turn stopped short, if it did — for a leader reading
/// its sub-agent's reply (0.22.0). A loop-guard stop, a failure, the spend
/// limit or a cancel each ends a sub-agent's turn with a plausible-looking
/// last message, and the leader used to read that as a finished answer.
pub async fn stop_reason(db: &SqlitePool, chat_id: &str) -> Option<String> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT kind, label FROM session_events
         WHERE chat_id = ?1 AND turn_id = (SELECT turn_id FROM session_events
                          WHERE chat_id = ?1 AND kind = 'turn_start' AND zone_id IS NULL
                          ORDER BY created_at DESC, rowid DESC LIMIT 1)
           AND kind IN ('runaway', 'turn_error', 'spend_limit', 'cancelled')
         ORDER BY created_at, rowid",
    )
    .bind(chat_id)
    .fetch_all(db)
    .await
    .ok()?;
    stop_reason_of(&rows)
}

fn stop_reason_of(rows: &[(String, String)]) -> Option<String> {
    let (kind, label) = rows.first()?;
    Some(match kind.as_str() {
        "runaway" => format!("Loop detection stopped it ({label}); its reply is its own account of a run that went nowhere"),
        "cancelled" => "It was stopped before it finished; the reply may be partial".to_string(),
        _ => label.clone(),
    })
}

/// What the resumed run is told. Not stored: it lives in this turn's request.
fn resume_note(i: &Interrupted) -> String {
    if i.reason == "stopped" {
        return "The user stopped this run before it finished and has now asked you to continue it. \
                The messages above are every step that completed, and a tool call that was running \
                when they stopped says so in its result, with any output it had printed. Carry on with \
                the task from where it stopped and do not redo steps that already succeeded."
            .to_string();
    }
    let why = match (i.reason, &i.error) {
        ("outage", Some(e)) => format!("the provider could not be reached ({})", crate::llm::repair::clip(first_line(e), 200)),
        ("outage", None) => "the provider could not be reached".to_string(),
        ("limit", _) => "it reached the chat's token limit, which the user has now raised".to_string(),
        ("gave_up", _) => "it was stopped by the plan's usage limit".to_string(),
        ("failed", e) => format!("the last attempt failed ({})", crate::llm::repair::clip(first_line(e.as_deref().unwrap_or("no reason given")), 200)),
        _ => "MultiZone closed while it was running (if the last thing you wrote is an answer, it stops part-way: go on from its last word)".to_string(),
    };
    format!(
        "This run was interrupted before it finished: {why}. You are now resuming it. The \
         messages above are every step that completed. Carry on with the task from where it \
         stopped and do not redo steps that already succeeded. A tool call whose result says it \
         did not finish may or may not have taken effect: check before repeating it."
    )
}

/// What the log says of a turn that is picked up again.
fn resumed_label(reason: &str) -> &'static str {
    match reason {
        "outage" => "Resumed the run the provider outage stopped",
        "stopped" => "Continued the run you stopped",
        "failed" => "Retried the answer that failed",
        "limit" => "Carried on past the token limit",
        "gave_up" => "Tried again after the usage limit",
        _ => "Resumed the run that was interrupted when MultiZone closed",
    }
}

/// `resumed` takes the old turn off offer before the new one has begun. A resume that failed before its `turn_start`
/// (the zone or provider deleted) gives it back, or the next Retry finds nothing.
async fn give_back_if_not_started(db: &SqlitePool, chat_id: &str, turn_id: &str) {
    let r = sqlx::query(
        "DELETE FROM session_events WHERE turn_id = ?2 AND kind = 'resumed' AND ?2 =
             (SELECT turn_id FROM session_events WHERE chat_id = ?1 AND kind = 'turn_start' AND zone_id IS NULL AND turn_id IS NOT NULL
              ORDER BY created_at DESC, rowid DESC LIMIT 1)",
    )
    .bind(chat_id)
    .bind(turn_id)
    .execute(db)
    .await;
    if let Err(e) = r {
        tracing::warn!("couldn't put {chat_id}'s run back on offer: {e}");
    }
}

/// [`resume_note`], with what the zone had done for this message where its request leaves that out: in a chat with
/// several zones each is sent the round without its own part (`build_multi_model_history`).
async fn note_for(db: &SqlitePool, chat_id: &str, i: &Interrupted, lane: Option<&str>) -> String {
    let note = resume_note(i);
    if !super::context::is_multi_model(db, chat_id).await {
        return note;
    }
    let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(&format!(
        "SELECT role, content, tool_calls FROM messages WHERE chat_id = ?1 AND zone_id IS ?2 AND consult_id IS NULL AND role != 'user'
            AND created_at >= (SELECT COALESCE(MAX(created_at), 0) FROM messages WHERE chat_id = ?1 AND role = 'user'
                AND created_at <= COALESCE((SELECT {} FROM session_events e WHERE chat_id = ?1 AND kind = 'turn_start' AND zone_id IS NULL
                    ORDER BY e.created_at DESC, e.rowid DESC LIMIT 1), created_at)) -- not one added since
         ORDER BY created_at, rowid",
        last_message("e")
    ))
    .bind(chat_id)
    .bind(lane)
    .fetch_all(db)
    .await
    .unwrap_or_default();
    let mut own = String::new();
    for (role, content, calls) in rows {
        let text = super::context::assistant_text(&content);
        if role == "tool" {
            own.push_str(&format!("\n\n[Result]\n{}", crate::llm::repair::clip(&text, 2000)));
            continue;
        }
        let text = crate::llm::thinking::strip_thinking_blocks(&text);
        if !text.trim().is_empty() {
            own.push_str(&format!("\n\n[You wrote]\n{text}"));
        }
        for c in calls.and_then(|c| serde_json::from_str::<Vec<crate::llm::types::ToolCall>>(&c).ok()).unwrap_or_default() {
            own.push_str(&format!("\n\n[You called {}]\n{}", c.function.name, crate::llm::repair::clip(&c.function.arguments, 500)));
        }
    }
    if own.is_empty() {
        return note;
    }
    format!("{note}\n\nYour own part so far is not among the messages above; it is this, and the user sees it:{own}")
}

/// What a side zone is told when its failed answer goes on from where it stopped.
pub(super) async fn lane_note(db: &SqlitePool, chat_id: &str, zone_id: &str) -> String {
    let i = Interrupted { chat_id: chat_id.to_string(), chat_title: String::new(), turn_id: String::new(), reason: "failed", error: None, at: 0, side_only: false };
    note_for(db, chat_id, &i, Some(zone_id)).await
}

/// The chat's own answer (`primary`) and the zones named, together or one after another as the chat is set.
async fn run_lanes(
    ctx: &EngineCtx,
    sink: &StreamSink,
    chat_id: &str,
    primary: Option<&TurnOverride>,
    lanes: Vec<(String, Option<String>)>,
    cancel: Arc<AtomicBool>,
) -> AppResult<()> {
    let together = !lanes.is_empty() && super::resolve_perspective_mode(&ctx.db, chat_id).await == "parallel";
    let own = async {
        match primary {
            Some(ov) => run_agentic_loop(ctx, sink, chat_id, ov, cancel.clone()).await,
            None => Ok(()),
        }
    };
    let others = lanes.into_iter().map(|(zone, note)| {
        let (ctx, sink, chat_id, cancel) = (ctx.clone(), sink.clone(), chat_id.to_string(), cancel.clone());
        // Spawned or not, `carry`: the turn's tools check locks as whoever started it.
        crate::chat_lock::carry(async move {
            if let Err(e) = super::run_perspective(&ctx, &sink, &chat_id, &zone, note, cancel).await {
                tracing::warn!("perspective zone {zone} error: {e}");
                sink.emit_persp(&chat_id, &zone, StreamPayload::Error { message: e.to_string() });
            }
        })
    });
    if together {
        let handles: Vec<_> = others.map(tokio::spawn).collect();
        let result = own.await;
        for h in handles {
            let _ = h.await;
        }
        result
    } else {
        let result = own.await;
        for lane in others {
            lane.await;
        }
        result
    }
}

/// Resume the chat's interrupted run (window and `POST /api/chats/:id/resume`).
pub async fn run_resume_entry(ctx: &EngineCtx, sink: &StreamSink, chat_id: &str) -> AppResult<()> {
    resume_as(ctx, sink, chat_id, TurnOverride::default()).await
}

/// [`run_resume_entry`] with the caller's own override, owned and boxed as `subchat::run_turn_owned_as` is (a goal's worker after a restart).
pub(crate) fn run_resume_owned_as(
    ctx: EngineCtx,
    sink: StreamSink,
    chat_id: String,
    ov: TurnOverride,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<()>> + Send + 'static>> {
    Box::pin(async move { resume_as(&ctx, &sink, &chat_id, ov).await })
}

/// The turn Continue or Retry goes on with, and whether the token limit still holds the chat; or why there is none.
pub async fn resumable(db: &SqlitePool, chat_id: &str) -> AppResult<(Interrupted, bool)> {
    let found = match turn_to_resume(db, chat_id, true).await {
        Some(i) => Some(i),
        None => side_cut(db, chat_id).await,
    };
    let Some(i) = found else {
        return Err(AppError::Invalid("Nothing to resume: this chat's last run finished.".into()));
    };
    let cap = super::max_session_tokens(db, chat_id).await;
    let held = cap > 0 && crate::commands::usage::session_spent_tokens(db, chat_id).await.is_ok_and(|spent| spent >= cap);
    if held && (i.reason == "limit" || i.side_only) {
        return Err(AppError::Invalid("Nothing to resume yet: this chat is still at its token limit.".into()));
    }
    Ok((i, held))
}

/// The turn to go on with, now this caller's alone for as long as it keeps the [`super::Held`].
async fn claim(ctx: &EngineCtx, chat_id: &str, ov: &mut TurnOverride) -> AppResult<(Interrupted, Vec<LaneStop>, super::Held)> {
    // Checked and claimed under one lock: two resumes must not both run.
    let mut streams = ctx.active_streams.write().await;
    if streams.contains_key(chat_id) {
        return Err(AppError::Invalid("This chat is already running.".into()));
    }
    let (i, at_limit) = resumable(&ctx.db, chat_id).await?;
    // After Stop or a close, every column it cut off goes on, not the first alone.
    let by_user = matches!(i.reason, "stopped" | "crash");
    let mut stops = stopped_lanes(&ctx.db, chat_id, by_user).await;
    // What the limit stopped waits until it is raised: run now, it would only stop again.
    stops.retain(|l| !at_limit && (l.at_token_limit() || (by_user && l.detail.is_null())));
    let held = super::hold(&ctx.active_streams, &mut streams, chat_id);
    // Whoever presses Continue, a turn an agent asked for still works for it: its Stop reaches it (as `limit_resumes.for_lead`).
    ov.for_lead |= sqlx::query_scalar::<_, i64>("SELECT 1 FROM session_events WHERE chat_id = ?1 AND turn_id = ?2 AND kind = 'turn_start' AND zone_id IS NULL AND json_extract(detail, '$.forLead')")
        .bind(chat_id).bind(&i.turn_id).fetch_optional(&ctx.db).await?.is_some();
    held.asked_by(ov);
    super::note_watched(&ctx.db, chat_id, ov).await;
    Ok((i, stops, held))
}

async fn resume_as(ctx: &EngineCtx, sink: &StreamSink, chat_id: &str, mut ov: TurnOverride) -> AppResult<()> {
    crate::chat_lock::ensure_open(&ctx.db, chat_id).await?;
    let (i, mut sides, mut held) = claim(ctx, chat_id, &mut ov).await?;
    held.tells(ctx, sink);
    crate::limit_resume::cancel(&ctx.db, sink.app(), chat_id).await;
    crate::keep_alive::sync(sink.app(), &ctx.active_streams).await;
    // A guest's question goes on as the guest's turn (and never takes up the host's plan again).
    let mut asked = match ov.guest {
        Some(_) => Ok(ov.guest.clone()),
        None => crate::remote::share::asked_again(&ctx.db, chat_id).await,
    };
    // Continuing a run the user stopped, or one a close cut off, takes the plan it was working on up again.
    if !i.side_only && matches!(i.reason, "stopped" | "crash") && matches!(asked, Ok(None)) {
        if let Err(e) = crate::plans::resume_latest_halted(&ctx.db, chat_id, (i.reason == "crash").then_some(i.at)).await {
            asked = Err(e);
        }
    }
    // The chat's own answer is left alone when only other zones stopped at the limit.
    let own = sides.iter().position(|l| l.lane.is_none()).map(|n| sides.remove(n));
    let primary = !i.side_only && (i.reason != "limit" || own.is_some());
    if primary {
        crate::events::record(&ctx.db, chat_id, Some(&i.turn_id), None, "resumed", resumed_label(i.reason), None).await;
        // The interrupted turn's changed files died with its tracker; its checkpoint still has them.
        crate::turn_changes::record_from_checkpoint(&ctx.db, chat_id, &i.turn_id).await;
    }
    // Stopped before it did anything: nothing to tell it.
    let note = if !primary || (i.reason == "limit" && own.as_ref().is_some_and(|l| !l.mid_turn)) {
        None
    } else {
        Some(note_for(&ctx.db, chat_id, &i, None).await)
    };
    let mut lanes = Vec::new();
    for l in sides {
        let Some(zone) = l.lane.clone() else { continue };
        let why = Interrupted { reason: if !l.detail.is_null() { "limit" } else if l.closed { "crash" } else { "stopped" }, ..i.clone() };
        if let Some(turn) = &l.turn_id {
            crate::events::record(&ctx.db, chat_id, Some(turn), Some(&zone), "resumed", resumed_label(why.reason), (why.reason != "limit").then(|| serde_json::json!({ "again": true }))).await;
        }
        let note = if l.mid_turn { Some(note_for(&ctx.db, chat_id, &why, Some(&zone)).await) } else { None };
        lanes.push((zone, note));
    }
    let result = match asked {
        Err(e) => Err(e),
        Ok(guest) => {
            let ov = TurnOverride { note, guest, ..ov };
            let _guest_turn = crate::remote::share::GuestTurn::enter(chat_id, ov.guest.as_ref());
            match crate::remote::joined::RoomTurn::enter(&ctx.db, chat_id).await {
                Err(e) => Err(e),
                Ok(_room) => run_lanes(ctx, sink, chat_id, primary.then_some(&ov), lanes, held.cancel.clone()).await,
            }
        }
    };
    // Before `end` lets go of the chat, so a second Retry can't come between.
    give_back_if_not_started(&ctx.db, chat_id, &i.turn_id).await;
    held.end(ctx, sink).await;
    if let Err(e) = &result {
        sink.emit(chat_id, StreamPayload::Error { message: e.to_string() });
    }
    crate::commands::mirror::mirror_chat_best_effort(&ctx.db, chat_id).await;
    flush_pending_after(ctx, sink, chat_id, super::turn_failed(chat_id, &result).is_some()).await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_window_opened_mid_wait_learns_which_provider_the_run_waits_for() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        assert_eq!(queued_provider(&db, "c").await, None);
        crate::events::record(&db, "c", None, None, "queued", "Waiting for Local box", None).await;
        assert_eq!(queued_provider(&db, "c").await.as_deref(), Some("Local box"));
        crate::events::record(&db, "c", None, None, "queue_done", "Got a slot", None).await;
        assert_eq!(queued_provider(&db, "c").await, None, "it has its slot");
    }

    /// A window that opened the chat while only a zone beside it was at work waited for an answer that had already come.
    #[tokio::test]
    async fn only_the_zones_beside_it_are_still_at_work() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        let ctx = EngineCtx { db, http: Default::default(), active_streams: Default::default(), tool_approvals: Default::default() };
        ctx.active_streams.write().await.insert("c".into(), Default::default());
        let answering = || async { turn_state(&ctx, "c").await.answering };
        assert!(answering().await, "it has only begun");
        crate::events::record(&ctx.db, "c", Some("t1"), None, "turn_start", "", None).await;
        crate::events::record(&ctx.db, "c", Some("s1"), Some("z"), "turn_start", "", None).await;
        crate::events::record(&ctx.db, "c", Some("s1"), Some("z"), "turn_end", "", None).await;
        assert!(answering().await, "the other zone was done first");
        let clock = super::super::partial::turn_began("c", Some("z"));
        assert!(turn_state(&ctx, "c").await.lanes.contains(&"z".to_string()), "at work before its first word");
        drop(clock);
        assert!(!turn_state(&ctx, "c").await.lanes.contains(&"z".to_string()));
        crate::events::record(&ctx.db, "c", Some("t1"), None, "turn_end", "", None).await;
        let st = turn_state(&ctx, "c").await;
        assert!(st.running && !st.answering);
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m', 'c', 'user', '[]', ?1)").bind(now_ts() + 1).execute(&ctx.db).await.unwrap();
        assert!(answering().await, "the next message's turn");
    }

    /// An automation's run carried on after a restart has the silence limit again; one the user resumes has not.
    #[tokio::test]
    async fn who_resumes_it_says_whether_anybody_watches() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('w-resumed', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m', 'w-resumed', 'user', '[]', 1)").execute(&db).await.unwrap();
        crate::events::record(&db, "w-resumed", Some("turn"), None, "turn_start", "", None).await;
        let ctx = EngineCtx { db, http: Default::default(), active_streams: Default::default(), tool_approvals: Default::default() };
        for (mut ov, nobody) in [(TurnOverride { unattended: true, autonomous: true, ..Default::default() }, true), (TurnOverride::default(), false)] {
            let _held = claim(&ctx, "w-resumed", &mut ov).await.unwrap();
            assert_eq!(super::super::nobody_watches("w-resumed"), nobody);
            assert!(claim(&ctx, "w-resumed", &mut ov).await.is_err(), "it runs already");
            ctx.active_streams.write().await.clear();
        }
    }

    /// After a restart only the log knows that the lead asked for a helper's turn.
    #[tokio::test]
    async fn a_helpers_turn_continued_after_a_restart_is_still_the_leads_to_stop() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for q in [
            "INSERT INTO providers (id, name, base_url, default_model, created_at) VALUES ('p', 'p', 'u', 'm', 0)",
            "INSERT INTO zones (id, name, provider_id, model, created_at, updated_at) VALUES ('z', 'z', 'p', 'm', 0, 0)",
            "INSERT INTO chats (id, title, created_at, updated_at) VALUES ('rl', 't', 0, 0)",
            "INSERT INTO chats (id, title, parent_chat_id, initiated_by_zone_id, created_at, updated_at) VALUES ('rl-led', 't', 'rl', 'z', 0, 0), ('rl-yours', 't', 'rl', 'z', 0, 0)",
            "INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m1', 'rl-led', 'user', '[]', 1), ('m2', 'rl-yours', 'user', '[]', 1)",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        crate::events::record(&db, "rl-led", Some("t1"), None, "turn_start", "", Some(serde_json::json!({ "forLead": true }))).await;
        crate::events::record(&db, "rl-yours", Some("t2"), None, "turn_start", "", Some(serde_json::json!({ "zoneId": "z" }))).await;
        let ctx = EngineCtx { db, http: Default::default(), active_streams: Default::default(), tool_approvals: Default::default() };
        let mut ov = TurnOverride::default();
        let (_, _, led) = claim(&ctx, "rl-led", &mut ov).await.unwrap();
        assert!(ov.for_lead, "so a usage limit's wait, and the next restart, know it too");
        let (_, _, yours) = claim(&ctx, "rl-yours", &mut TurnOverride::default()).await.unwrap();
        let mut targets = super::super::detached_helpers(None, &ctx.db, "rl").await;
        super::super::stop_turns(&ctx.active_streams, &mut targets).await;
        assert!(led.cancel.load(std::sync::atomic::Ordering::SeqCst) && !yours.cancel.load(std::sync::atomic::Ordering::SeqCst));
    }

    /// Cut off in its setup, a Continue lets go of the chat, and the next one may start.
    #[tokio::test]
    async fn a_continue_that_dies_frees_its_chat() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('w-dies', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m', 'w-dies', 'user', '[]', 1)").execute(&db).await.unwrap();
        crate::events::record(&db, "w-dies", Some("turn"), None, "turn_start", "", None).await;
        let ctx = EngineCtx { db, http: Default::default(), active_streams: Default::default(), tool_approvals: Default::default() };
        let c = ctx.clone();
        let died = tokio::spawn(async move {
            let _claimed = claim(&c, "w-dies", &mut TurnOverride::default()).await.unwrap();
            assert!(claim(&c, "w-dies", &mut TurnOverride::default()).await.is_err(), "it runs already");
            panic!("in its setup");
        });
        assert!(died.await.unwrap_err().is_panic());
        for _ in 0..200 {
            if ctx.active_streams.read().await.is_empty() { break; }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(claim(&ctx, "w-dies", &mut TurnOverride::default()).await.is_ok());
    }

    /// Stop on a side-by-side answer, then Continue: both columns go on. One that finished is left alone (T421).
    #[tokio::test]
    async fn continue_after_stop_takes_every_column_stop_cut_off() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('w-cols', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m', 'w-cols', 'user', '[]', 1)").execute(&db).await.unwrap();
        for z in ["cut", "finished"] {
            sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES (?1, ?1, 'm', 0, 0)").bind(z).execute(&db).await.unwrap();
            sqlx::query("INSERT INTO chat_zones (chat_id, zone_id) VALUES ('w-cols', ?1)").bind(z).execute(&db).await.unwrap();
        }
        for (lane, end) in [(None, "cancelled"), (Some("cut"), "cancelled"), (Some("finished"), "turn_end")] {
            let turn = lane.unwrap_or("own");
            crate::events::record(&db, "w-cols", Some(turn), lane, "turn_start", "", None).await;
            crate::events::record(&db, "w-cols", Some(turn), lane, end, "", None).await;
        }
        let ctx = EngineCtx { db, http: Default::default(), active_streams: Default::default(), tool_approvals: Default::default() };
        let (i, sides, _held) = claim(&ctx, "w-cols", &mut TurnOverride::default()).await.unwrap();
        assert_eq!(i.reason, "stopped");
        assert_eq!(sides.iter().map(|l| l.lane.as_deref()).collect::<Vec<_>>(), [None, Some("cut")]);
    }

    /// Killed again while it was being resumed, before a new word: the half answer from before is not this turn's.
    #[tokio::test]
    async fn a_resume_cut_off_at_once_is_offered_again() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('q', 'c', 'user', '[]', 1), ('half', 'c', 'assistant', '[]', 2)").execute(&db).await.unwrap();
        crate::events::record(&db, "c", Some("again"), None, "turn_start", "", None).await;
        assert_eq!(interrupted_turn(&db, "c").await.map(|i| i.reason), Some("crash"));
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('rest', 'c', 'assistant', '[]', ?1)").bind(now_ts()).execute(&db).await.unwrap();
        assert!(interrupted_turn(&db, "c").await.is_none(), "it answered: only the ending line was lost");
        sqlx::query("DELETE FROM messages WHERE id = 'rest'").execute(&db).await.unwrap();
        crate::events::record(&db, "c", None, None, "messages_removed", "", None).await;
        assert!(interrupted_turn(&db, "c").await.is_none(), "deleted on purpose");
    }

    /// A kill during a side-by-side answer: Continue takes up every column it cut off or left waiting, no other (T423).
    #[tokio::test]
    async fn continue_after_a_crash_takes_every_column_it_cut_off() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('w-crash', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m', 'w-crash', 'user', '[]', 1)").execute(&db).await.unwrap();
        let zones = ["half", "finished", "saved", "waiting", "added-since"];
        for z in zones {
            sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES (?1, ?1, 'm', 0, 0)").bind(z).execute(&db).await.unwrap();
            sqlx::query("INSERT INTO chat_zones (chat_id, zone_id) VALUES ('w-crash', ?1)").bind(z).execute(&db).await.unwrap();
        }
        let beside = serde_json::json!({ "beside": &zones[..4] });
        crate::events::record(&db, "w-crash", Some("own"), None, "turn_start", "", Some(beside)).await;
        for z in &zones[..3] {
            crate::events::record(&db, "w-crash", Some(z), Some(z), "turn_start", "", None).await;
        }
        crate::events::record(&db, "w-crash", Some("finished"), Some("finished"), "turn_end", "", None).await;
        // "half" has what `partial` put back; "saved" has its whole answer and lost only the ending line.
        crate::events::record(&db, "w-crash", Some("half"), Some("half"), CUT_OFF, "", None).await;
        for z in ["half", "saved"] {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, zone_id, created_at) VALUES (?1, 'w-crash', 'assistant', '[]', ?1, ?2)").bind(z).bind(now_ts()).execute(&db).await.unwrap();
        }
        let ctx = EngineCtx { db, http: Default::default(), active_streams: Default::default(), tool_approvals: Default::default() };
        let lanes = |l: &[LaneStop]| l.iter().map(|l| l.lane.clone()).collect::<Vec<_>>();
        let named = |n: &[&str]| n.iter().map(|z| Some(z.to_string())).collect::<Vec<_>>();
        {
            let (i, sides, _held) = claim(&ctx, "w-crash", &mut TurnOverride::default()).await.unwrap();
            assert_eq!((i.reason, i.side_only), ("crash", false));
            assert_eq!(lanes(&sides), [vec![None], named(&["half", "waiting"])].concat());
        }
        ctx.active_streams.write().await.clear();

        // The chat's own answer finished: the columns are still offered, and it is not asked again.
        crate::events::record(&ctx.db, "w-crash", Some("own"), None, "turn_end", "", None).await;
        assert_eq!(turn_state(&ctx, "w-crash").await.interrupted.map(|i| i.reason), Some("crash"));
        let (i, sides, _held) = claim(&ctx, "w-crash", &mut TurnOverride::default()).await.unwrap();
        assert!(i.side_only);
        // Nothing is open but "half", "saved" and the one waiting: the last still counts.
        assert_eq!(lanes(&sides), named(&["half", "waiting"]));
        drop(_held);
        ctx.active_streams.write().await.clear();
        // Closed again after it was taken up, before "half" began anew: still on offer. One the limit picked up is not.
        let again = serde_json::json!({ "again": true });
        crate::events::record(&ctx.db, "w-crash", Some("half"), Some("half"), "resumed", "", Some(again)).await;
        assert!(stopped_lanes(&ctx.db, "w-crash", true).await.iter().any(|l| l.lane.as_deref() == Some("half")));
        crate::events::record(&ctx.db, "w-crash", Some("half"), Some("half"), "resumed", "", None).await;
        assert!(!stopped_lanes(&ctx.db, "w-crash", true).await.iter().any(|l| l.lane.as_deref() == Some("half")));
    }

    #[tokio::test]
    async fn a_guests_answer_the_limit_stopped_goes_on_as_the_guests_once_sharing_has_stopped() {
        use crate::remote::share;
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('w-limit', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, author, created_at) VALUES ('m', 'w-limit', 'user', '[]', 'Ana', 1)").execute(&db).await.unwrap();
        crate::events::record(&db, "w-limit", Some("turn"), None, "turn_start", "", None).await;
        let why = serde_json::json!({ "error": share::cap_message(0, false) });
        crate::events::record(&db, "w-limit", Some("turn"), None, "spend_limit", "", Some(why)).await;
        share::start(&db, "w-limit", Some(0.0), None).await.unwrap();
        assert!(share::asked_again(&db, "w-limit").await.is_err(), "shared, the limit holds");
        share::end(&db, "w-limit").await.unwrap();
        let ctx = EngineCtx { db, http: Default::default(), active_streams: Default::default(), tool_approvals: Default::default() };
        let _held = claim(&ctx, "w-limit", &mut TurnOverride::default()).await.unwrap();
        assert_eq!(share::asked_again(&ctx.db, "w-limit").await.unwrap().expect("Ana's turn").name, "Ana");
    }

    fn ev(kinds: &[(&str, Option<&str>)]) -> Vec<(String, Option<String>)> {
        kinds.iter().map(|(k, d)| (k.to_string(), d.map(str::to_string))).collect()
    }

    #[test]
    fn a_turn_with_no_ending_mid_flight_is_a_crash() {
        let e = ev(&[("turn_start", None), ("tool_call", None)]);
        assert_eq!(classify(&e, Some(("tool", false))), Some(("crash", None)));
        assert_eq!(classify(&e, Some(("assistant", true))), Some(("crash", None)));
        assert_eq!(classify(&e, Some(("user", false))), Some(("crash", None)));
        // The answer was saved; only the ending line was lost.
        assert_eq!(classify(&e, Some(("assistant", false))), None);
    }

    /// Stop, or a close, after the first column's answer to a message that was added while it worked.
    #[tokio::test]
    async fn a_message_added_meanwhile_leaves_the_cut_off_column_on_offer() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::raw_sql(
            r#"INSERT INTO chats (id, title, created_at, updated_at) VALUES ('w-added', 't', 0, 0);
               INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'z', 'm', 0, 0);
               INSERT INTO chat_zones (chat_id, zone_id) VALUES ('w-added', 'z');
               INSERT INTO session_events (id, chat_id, turn_id, zone_id, kind, label, created_at) VALUES
                 ('1', 'w-added', 'own', NULL, 'turn_start', '', 11), ('2', 'w-added', 'side', 'z', 'turn_start', '', 11),
                 ('3', 'w-added', 'own', NULL, 'turn_end', '', 21), ('4', 'w-added', 'side', 'z', 'cancelled', '', 30);
               INSERT INTO messages (id, chat_id, role, content, zone_id, active_zone_id, created_at) VALUES
                 ('q', 'w-added', 'user', '[]', NULL, NULL, 10), ('early', 'w-added', 'assistant', '[{"type":"text","text":"two shelves"}]', 'z', NULL, 14),
                 ('added', 'w-added', 'user', '[]', NULL, NULL, 15), ('own', 'w-added', 'assistant', '[]', NULL, 'm', 20), ('half', 'w-added', 'assistant', '[]', 'z', NULL, 29);"#,
        )
        .execute(&db)
        .await
        .unwrap();
        let i = offered_turn(&db, "w-added").await.expect("on offer");
        assert_eq!((i.reason, i.side_only), ("stopped", true));
        assert!(note_for(&db, "w-added", &i, Some("z")).await.contains("two shelves"), "what it did before the added message is its own too");
        // A new question, which no answer has come to.
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('q2', 'w-added', 'user', '[]', 40)").execute(&db).await.unwrap();
        assert!(offered_turn(&db, "w-added").await.is_none());
    }

    #[test]
    fn an_ended_turn_is_not_offered() {
        for k in ["turn_end", "spend_limit", "resumed"] {
            let e = ev(&[("turn_start", None), (k, None)]);
            assert_eq!(classify(&e, Some(("tool", false))), None, "{k}");
        }
    }

    #[test]
    fn a_stopped_turn_can_be_continued() {
        let e = ev(&[("turn_start", None), ("tool_call", None), ("cancelled", None)]);
        assert_eq!(classify(&e, Some(("tool", false))), Some(("stopped", None)));
        // Stopped mid-answer, too: the partial answer is the last message.
        assert_eq!(classify(&e, Some(("assistant", false))), Some(("stopped", None)));
        // Continued once, it is not offered again.
        let e = ev(&[("turn_start", None), ("cancelled", None), ("resumed", None)]);
        assert_eq!(classify(&e, Some(("assistant", false))), None);
    }

    #[test]
    fn only_a_transient_error_is_an_outage() {
        let busy = r#"{"error":"chat/completions 503 Service Unavailable","transient":true}"#;
        let e = ev(&[("turn_start", None), ("turn_error", Some(busy))]);
        assert_eq!(
            classify(&e, Some(("user", false))),
            Some(("outage", Some("chat/completions 503 Service Unavailable".into())))
        );
        let key = r#"{"error":"401 Unauthorized","transient":false}"#;
        let e = ev(&[("turn_start", None), ("turn_error", Some(key))]);
        assert_eq!(classify(&e, Some(("user", false))), None);
    }

    #[test]
    fn a_failed_turn_can_be_retried_but_is_not_an_interruption() {
        let key = r#"{"error":"400 bad request","transient":false}"#;
        let e = ev(&[("turn_start", None), ("turn_error", Some(key))]);
        assert_eq!(classify(&e, Some(("user", false))), None);
        assert_eq!(failed_error(&e, Some(("user", false))).as_deref(), Some("400 bad request"));
        assert_eq!(failed_error(&e, Some(("assistant", false))), None);
        assert_eq!(failed_error(&e, None), None, "the message it answered is gone");
        let done = ev(&[("turn_start", None), ("turn_end", None)]);
        assert_eq!(failed_error(&done, Some(("user", false))), None);
        let guests = ev(&[("turn_start", None), ("spend_limit", Some(r#"{"error":"today's limit"}"#))]);
        assert_eq!(failed_error(&guests, Some(("tool", false))).as_deref(), Some("today's limit"), "the host raised the guests' limit");
        let session = ev(&[("turn_start", None), ("spend_limit", Some(r#"{"spent":5,"cap":5}"#))]);
        assert_eq!(failed_error(&session, Some(("tool", false))), None, "that limit has its own way on");
    }

    #[tokio::test]
    async fn the_token_limit_card_stays_only_while_the_limit_stops_the_chat() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let run = |q: &'static str| sqlx::query(q).execute(&db);
        run("INSERT INTO chats (id, title, spend_limit, created_at, updated_at) VALUES ('w-cap', 't', 100, 0, 0)").await.unwrap();
        run("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m', 'w-cap', 'user', '[]', 1)").await.unwrap();
        crate::events::record(&db, "w-cap", Some("t1"), None, "turn_start", "x", None).await;
        let why = serde_json::json!({ "spent": 120, "cap": 100, "midTurn": false });
        crate::events::record(&db, "w-cap", Some("t1"), None, "spend_limit", "x", Some(why)).await;

        let stop = limit_stop(&db, "w-cap").await.0.expect("the limit is in force");
        assert_eq!((stop.spent, stop.cap, stop.mid_turn), (120, 100, false));
        assert_eq!(turn_to_resume(&db, "w-cap", true).await.map(|i| i.reason), Some("limit"), "raising it goes on");
        assert!(interrupted_turn(&db, "w-cap").await.is_none(), "not offered as an interruption");

        for (limit, shown) in [(500, false), (0, false), (110, true)] {
            sqlx::query("UPDATE chats SET spend_limit = ?1").bind(limit).execute(&db).await.unwrap();
            assert_eq!(limit_stop(&db, "w-cap").await.0.is_some(), shown, "limit {limit}");
        }
        for kind in ["message_edited", "messages_removed", "resumed"] {
            crate::events::record(&db, "w-cap", Some("t1"), None, kind, "x", None).await;
            assert!(limit_stop(&db, "w-cap").await.0.is_none(), "{kind}");
            sqlx::query("DELETE FROM session_events WHERE kind = ?1").bind(kind).execute(&db).await.unwrap();
        }
        assert!(turn_to_resume(&db, "w-cap", true).await.is_some());

        // A later turn: what stopped the one before is over, and an automation's stop is a line, not a card.
        tokio::time::sleep(std::time::Duration::from_millis(3)).await;
        crate::events::record(&db, "w-cap", Some("t2"), None, "turn_start", "x", None).await;
        assert!(limit_stop(&db, "w-cap").await.0.is_none());
        crate::events::record(&db, "w-cap", Some("t2"), None, "spend_limit", "x", Some(serde_json::json!({ "note": "Stopped: why" }))).await;
        let (card, note) = limit_stop(&db, "w-cap").await;
        assert!(card.is_none());
        assert_eq!(note.unwrap().text, "Stopped: why");
        assert!(turn_to_resume(&db, "w-cap", true).await.is_none(), "an automation's limit is not raised from the chat");
    }

    /// Two zones: whichever the limit stopped goes on, and one that finished is left alone.
    #[tokio::test]
    async fn raising_the_limit_goes_on_with_every_zone_it_stopped_and_no_other() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for q in [
            "INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('zb', 'B', 'm', 0, 0)",
            "INSERT INTO chats (id, title, spend_limit, created_at, updated_at) VALUES ('w-two', 't', 100, 0, 0)",
            "INSERT INTO chat_zones (chat_id, zone_id) VALUES ('w-two', 'zb')",
            "INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m', 'w-two', 'user', '[]', 1)",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        let ctx = EngineCtx { db, http: Default::default(), active_streams: Default::default(), tool_approvals: Default::default() };
        let stop = serde_json::json!({ "spent": 120, "cap": 100, "midTurn": false });
        // (the chat's own ending, the other zone's) -> which lanes go on
        for (own, other, goes) in [
            ("turn_end", "spend_limit", vec![Some("zb")]),
            ("spend_limit", "turn_end", vec![None]),
            ("spend_limit", "spend_limit", vec![None, Some("zb")]),
        ] {
            sqlx::query("DELETE FROM session_events").execute(&ctx.db).await.unwrap();
            // The other zone may start first.
            for (lane, turn, end) in [(Some("zb"), "tb", other), (None, "ta", own)] {
                crate::events::record(&ctx.db, "w-two", Some(turn), lane, "turn_start", "", None).await;
                crate::events::record(&ctx.db, "w-two", Some(turn), lane, end, "", (end == "spend_limit").then(|| stop.clone())).await;
            }
            assert!(limit_stop(&ctx.db, "w-two").await.0.is_some(), "{own} {other}");
            let (i, stops, _held) = claim(&ctx, "w-two", &mut TurnOverride::default()).await.unwrap();
            assert_eq!(i.reason, "limit", "{own} {other}");
            assert_eq!(stops.iter().map(|l| l.lane.as_deref()).collect::<Vec<_>>(), goes, "{own} {other}");
            assert!(claim(&ctx, "w-two", &mut TurnOverride::default()).await.is_err(), "a second press, while it runs");
            ctx.active_streams.write().await.clear();
            // And after: each is marked as picked up, so nothing is offered again.
            for l in stops {
                crate::events::record(&ctx.db, "w-two", l.turn_id.as_deref(), l.lane.as_deref(), "resumed", "", None).await;
            }
            assert!(limit_stop(&ctx.db, "w-two").await.0.is_none(), "{own} {other}");
            assert!(claim(&ctx, "w-two", &mut TurnOverride::default()).await.is_err(), "a second press, after it");
        }
    }

    /// Pressing Continue or Retry is not raising the limit: what it stopped stays stopped, and knows of its work when it is raised.
    #[tokio::test]
    async fn only_raising_the_limit_goes_on_with_what_it_stopped() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for q in [
            "INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('zb', 'B', 'm', 0, 0)",
            "INSERT INTO chats (id, title, spend_limit, created_at, updated_at) VALUES ('w-held', 't', 100, 0, 0)",
            "INSERT INTO chat_zones (chat_id, zone_id) VALUES ('w-held', 'zb')",
            "INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m', 'w-held', 'user', '[]', 1)",
            "INSERT INTO chat_usage (chat_id, input_tokens, updated_at) VALUES ('w-held', 120, 1)",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        let ctx = EngineCtx { db, http: Default::default(), active_streams: Default::default(), tool_approvals: Default::default() };
        let stop = |mid: bool| Some(serde_json::json!({ "spent": 120, "cap": 100, "midTurn": mid }));
        for (own, own_detail) in [("cancelled", None), ("turn_error", Some(serde_json::json!({ "error": "no" })))] {
            sqlx::query("DELETE FROM session_events").execute(&ctx.db).await.unwrap();
            sqlx::query("UPDATE chats SET spend_limit = 100").execute(&ctx.db).await.unwrap();
            for (lane, turn, end, detail) in [(None, "ta", own, own_detail), (Some("zb"), "tb", "spend_limit", stop(true))] {
                crate::events::record(&ctx.db, "w-held", Some(turn), lane, "turn_start", "", None).await;
                crate::events::record(&ctx.db, "w-held", Some(turn), lane, end, "", detail).await;
            }
            let (i, stops, _) = claim(&ctx, "w-held", &mut TurnOverride::default()).await.unwrap();
            assert!(stops.is_empty(), "{own}: the other zone is left as it was");
            ctx.active_streams.write().await.clear();
            // The chat's own answer runs, and stops at the limit before its first step.
            crate::events::record(&ctx.db, "w-held", Some(&i.turn_id), None, "resumed", "", None).await;
            crate::events::record(&ctx.db, "w-held", Some("ta2"), None, "turn_start", "", None).await;
            crate::events::record(&ctx.db, "w-held", Some("ta2"), None, "spend_limit", "", stop(false)).await;
            assert!(claim(&ctx, "w-held", &mut TurnOverride::default()).await.err().unwrap().to_string().contains("token limit"), "{own}: nothing to go on with yet");
            assert!(ctx.active_streams.read().await.is_empty());

            sqlx::query("UPDATE chats SET spend_limit = 500").execute(&ctx.db).await.unwrap();
            let (i, stops, _) = claim(&ctx, "w-held", &mut TurnOverride::default()).await.unwrap();
            assert_eq!(i.reason, "limit");
            let told: Vec<_> = stops.iter().map(|l| (l.lane.as_deref(), l.mid_turn)).collect();
            assert_eq!(told, [(None, true), (Some("zb"), true)], "{own}: each is told of the work it had done");
            ctx.active_streams.write().await.clear();
        }
    }

    #[tokio::test]
    async fn a_cut_off_answer_that_was_deleted_is_not_offered() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('q', 'c', 'user', '[]', 1), ('a', 'c', 'assistant', '[]', 2)").execute(&db).await.unwrap();
        crate::events::record(&db, "c", Some("t2"), None, "turn_start", "x", None).await;
        crate::events::record(&db, "c", Some("t2"), None, CUT_OFF, "x", None).await;
        assert!(interrupted_turn(&db, "c").await.is_some());
        crate::events::record(&db, "c", None, None, "messages_removed", "x", None).await;
        assert!(interrupted_turn(&db, "c").await.is_none(), "what is left is the exchange before, whole");
        // Only the half was deleted: its question still waits for an answer.
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('q2', 'c', 'user', '[]', 3)").execute(&db).await.unwrap();
        assert!(interrupted_turn(&db, "c").await.is_some());
    }

    /// Two pages of one answer were both [1] when the app had closed between them.
    #[tokio::test]
    async fn sources_are_numbered_on_after_a_close() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('num', 'x', 0, 0)").execute(&db).await.unwrap();
        let page = r#"{"ref":1,"source":"a.md"}"#;
        let rows = [
            ("user", None, "look"), ("tool", None, page), ("assistant", None, "[1]"), ("user", None, "and now?"),
            ("tool", None, r#"{"results":[{"ref":1,"url":"a"},{"ref":2,"url":"b"}]}"#), ("tool", None, "plain words"), ("tool", None, page), ("tool", Some("z"), page),
        ];
        for (n, (role, zone, text)) in rows.into_iter().enumerate() {
            let content = serde_json::json!([{ "type": "text", "text": text }]).to_string();
            sqlx::query("INSERT INTO messages (id, chat_id, role, zone_id, content, created_at) VALUES (?1, 'num', ?2, ?3, ?4, 1)").bind(n.to_string()).bind(role).bind(zone).bind(content).execute(&db).await.unwrap();
        }
        assert_eq!(next_source(&db, "num", None, None).await.unwrap(), 4);
        assert_eq!(next_source(&db, "num", Some("z"), None).await.unwrap(), 2, "a zone beside it has its own");
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('new', 'num', 'user', '[]', 2)").execute(&db).await.unwrap();
        assert_eq!(next_source(&db, "num", None, None).await.unwrap(), 1, "a new question begins at 1");
    }

    /// A chat with a panel sends each zone the round without its own part of it, so the note carries that part.
    #[tokio::test]
    async fn on_resume_a_panel_chats_zone_reads_its_own_half() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for q in [
            "INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('za', 'A', 'm', 0, 0), ('zb', 'B', 'm', 0, 0)",
            "INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES ('c', 't', 'za', 0, 0)",
            "INSERT INTO messages (id, chat_id, role, content, zone_id, tool_calls, tool_call_id, created_at) VALUES
             ('a0', 'c', 'assistant', '[{\"type\":\"text\",\"text\":\"An older answer\"}]', NULL, NULL, NULL, 1),
             ('q', 'c', 'user', '[{\"type\":\"text\",\"text\":\"Question\"}]', NULL, NULL, NULL, 2),
             ('s', 'c', 'assistant', '[]', NULL, '[{\"id\":\"k\",\"function\":{\"name\":\"bash\",\"arguments\":\"{\\\"command\\\":\\\"make\\\"}\"}}]', NULL, 3),
             ('r', 'c', 'tool', '[{\"type\":\"text\",\"text\":\"built\"}]', NULL, NULL, 'k', 4),
             ('b', 'c', 'assistant', '[{\"type\":\"text\",\"text\":\"B says\"}]', 'zb', NULL, NULL, 5),
             ('a', 'c', 'assistant', '[{\"type\":\"text\",\"text\":\"It starts with a\"}]', NULL, NULL, NULL, 6)",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        let i = Interrupted { chat_id: "c".into(), chat_title: "t".into(), turn_id: "t".into(), reason: "crash", error: None, at: 0, side_only: false };
        sqlx::query("UPDATE messages SET zone_id = NULL").execute(&db).await.unwrap();
        assert_eq!(note_for(&db, "c", &i, None).await, resume_note(&i), "a chat with one zone has it in the messages above");
        sqlx::query("UPDATE messages SET zone_id = 'zb' WHERE id = 'b'").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chat_zones (chat_id, zone_id) VALUES ('c', 'zb')").execute(&db).await.unwrap();
        let note = note_for(&db, "c", &i, None).await;
        for has in ["It starts with a", "bash", "make", "built"] {
            assert!(note.contains(has), "{has}: {note}");
        }
        assert!(!note.contains("B says") && !note.contains("An older answer"), "{note}");
    }

    #[tokio::test]
    async fn a_goals_own_chat_offers_no_second_go() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for q in [
            "INSERT INTO chats (id, title, created_at, updated_at) VALUES ('w', 't', 0, 0)",
            "INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m', 'w', 'user', '[]', 1)",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        crate::events::record(&db, "w", Some("t1"), None, "turn_start", "x", None).await;
        crate::events::record(&db, "w", Some("t1"), None, "turn_error", "x", Some(serde_json::json!({ "error": "503", "transient": true }))).await;
        let ctx = EngineCtx { db: db.clone(), http: Default::default(), active_streams: Default::default(), tool_approvals: Default::default() };
        assert_eq!(list_interrupted(&ctx).await.len(), 1);
        assert!(turn_state(&ctx, "w").await.interrupted.is_some());
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, created_at, updated_at) VALUES ('g', 't', 'd', '', '', '', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO goal_items (id, goal_id, position, title, chat_id, created_at, updated_at) VALUES ('i', 'g', 1, 'A', 'w', 0, 0)").execute(&db).await.unwrap();
        assert!(list_interrupted(&ctx).await.is_empty());
        let st = turn_state(&ctx, "w").await;
        assert!(st.interrupted.is_none() && st.failed.is_none() && st.stop_note.is_some());
    }

    #[tokio::test]
    async fn that_a_chat_has_outgrown_its_model_is_told_until_the_next_turn() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        let ctx = EngineCtx { db: db.clone(), http: Default::default(), active_streams: Default::default(), tool_approvals: Default::default() };
        let told = || async { turn_state(&ctx, "c").await.left_out.into_iter().map(|n| n.text).collect::<Vec<_>>() };
        crate::events::record(&db, "c", Some("t1"), None, "turn_start", "x", None).await;
        crate::events::record(&db, "c", Some("t1"), None, "compacted", "Summed up", Some(serde_json::json!({ "contextTokens": 1 }))).await;
        crate::events::record(&db, "c", Some("t1"), None, "compacted", "Older messages left out: 4", Some(serde_json::json!({ "count": 4, "told": 4, "note": "too long" }))).await;
        crate::events::record(&db, "c", Some("t1"), None, "compacted", "Older messages left out: 6", Some(serde_json::json!({ "count": 6, "told": 4 }))).await;
        crate::events::record(&db, "c", Some("t1"), None, "turn_end", "x", None).await;
        assert_eq!(told().await, ["too long"]);
        tokio::time::sleep(std::time::Duration::from_millis(3)).await;
        crate::events::record(&db, "c", Some("t2"), None, "turn_start", "x", None).await;
        assert!(told().await.is_empty());
    }

    #[tokio::test]
    async fn the_list_is_of_open_chats() {
        use crate::chat_lock::{as_holder, tests_support::open_for, Holder};
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, lock_kind, parent_chat_id, created_at, updated_at) VALUES ('int-shut', 't', 'app', NULL, 0, 0), ('int-sub', 't', NULL, 'int-shut', 0, 0), ('int-open', 't', NULL, NULL, 0, 0)").execute(&db).await.unwrap();
        for c in ["int-shut", "int-sub", "int-open"] {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, ?1, 'user', '[]', 1)").bind(c).execute(&db).await.unwrap();
            crate::events::record(&db, c, Some("t1"), None, "turn_start", "x", None).await;
            crate::events::record(&db, c, Some("t1"), None, "turn_error", "x", Some(serde_json::json!({ "error": "503", "transient": true }))).await;
        }
        let ctx = EngineCtx { db, http: Default::default(), active_streams: Default::default(), tool_approvals: Default::default() };
        let (opened, other) = (Holder::Device("int-opened".into()), Holder::Device("int-other".into()));
        open_for(&opened, "int-shut");
        let ids = |l: Vec<Interrupted>| { let mut v: Vec<String> = l.into_iter().map(|i| i.chat_id).collect(); v.sort(); v };
        assert_eq!(ids(as_holder(opened, list_interrupted(&ctx)).await), ["int-open", "int-shut", "int-sub"]);
        assert_eq!(ids(as_holder(other, list_interrupted(&ctx)).await), ["int-open"]);
    }

    #[tokio::test]
    async fn a_failed_turn_stays_until_something_takes_it_away() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m', 'c', 'user', '[]', 1)").execute(&db).await.unwrap();
        let key = serde_json::json!({ "error": "400 bad request", "transient": false });
        crate::events::record(&db, "c", Some("t1"), None, "turn_start", "x", None).await;
        crate::events::record(&db, "c", Some("t1"), None, "turn_error", "x", Some(key)).await;
        let failed = turn_to_resume(&db, "c", true).await.expect("the failure is stored");
        assert_eq!((failed.reason, failed.error.as_deref()), ("failed", Some("400 bad request")));
        assert!(interrupted_turn(&db, "c").await.is_none(), "not an interruption");
        // Each of these ends it for good.
        for kind in ["messages_removed", "limit_wait"] {
            crate::events::record(&db, "c", None, None, kind, "x", None).await;
            assert!(turn_to_resume(&db, "c", true).await.is_none(), "{kind}");
            sqlx::query("DELETE FROM session_events WHERE kind = ?1").bind(kind).execute(&db).await.unwrap();
        }
        // An edit takes the card away, but Retry (a stale card in another window) still runs the edited message.
        crate::events::record(&db, "c", None, None, "message_edited", "x", None).await;
        assert!(edited_since(&db, "c", failed.at).await);
        assert!(turn_to_resume(&db, "c", true).await.is_some());
        sqlx::query("DELETE FROM session_events WHERE kind = 'message_edited'").execute(&db).await.unwrap();
        // Retried (`resumed`), or stopped by the user: no card.
        crate::events::record(&db, "c", Some("t1"), None, "resumed", "x", None).await;
        assert!(turn_to_resume(&db, "c", true).await.is_none());
        sqlx::query("DELETE FROM session_events WHERE kind = 'resumed'").execute(&db).await.unwrap();
        // The message it answered is gone.
        sqlx::query("DELETE FROM messages").execute(&db).await.unwrap();
        assert!(turn_to_resume(&db, "c", true).await.is_none());
    }

    #[tokio::test]
    async fn a_wait_given_up_is_said_until_something_else_is_sent() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m', 'c', 'user', '[]', 1)").execute(&db).await.unwrap();
        crate::events::record(&db, "c", Some("t1"), None, "turn_start", "x", None).await;
        crate::events::record(&db, "c", Some("t1"), None, "turn_error", "x", Some(serde_json::json!({ "error": "429", "transient": true }))).await;
        crate::events::record(&db, "c", None, None, "limit_gave_up", "stopped waiting", None).await;
        let ctx = EngineCtx { db: db.clone(), http: Default::default(), active_streams: Default::default(), tool_approvals: Default::default() };
        let listed = list_interrupted(&ctx).await;
        assert_eq!((listed[0].reason, listed[0].error.as_deref()), ("gave_up", Some("stopped waiting")));
        assert_eq!(turn_state(&ctx, "c").await.interrupted.map(|i| i.reason), Some("gave_up"));
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        crate::events::record(&db, "c", Some("t2"), None, "turn_start", "x", None).await;
        crate::events::record(&db, "c", Some("t2"), None, "turn_end", "x", None).await;
        assert!(turn_state(&ctx, "c").await.interrupted.is_none());
    }

    #[tokio::test]
    async fn a_retry_that_never_started_can_be_retried_again() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m', 'c', 'user', '[]', 1)").execute(&db).await.unwrap();
        let key = serde_json::json!({ "error": "400 bad request", "transient": false });
        crate::events::record(&db, "c", Some("t1"), None, "turn_start", "x", None).await;
        crate::events::record(&db, "c", Some("t1"), None, "turn_error", "x", Some(key)).await;
        crate::events::record(&db, "c", Some("t1"), None, "resumed", "x", None).await;
        give_back_if_not_started(&db, "c", "t1").await;
        assert!(turn_to_resume(&db, "c", true).await.is_some(), "nothing ran, so Retry still has it");
        // One that did begin stays taken.
        crate::events::record(&db, "c", Some("t1"), None, "resumed", "x", None).await;
        crate::events::record(&db, "c", Some("t2"), None, "turn_start", "x", None).await;
        give_back_if_not_started(&db, "c", "t1").await;
        let taken: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM session_events WHERE turn_id = 't1' AND kind = 'resumed'").fetch_one(&db).await.unwrap();
        assert_eq!(taken, 1);
    }

    #[test]
    fn retrying_a_failed_answer_is_not_logged_as_a_close() {
        assert_eq!(resumed_label("failed"), "Retried the answer that failed");
        assert!(resumed_label("crash").contains("MultiZone closed"));
    }

    #[test]
    fn a_stopped_turn_names_why_first() {
        let rows = vec![
            ("runaway".to_string(), "Stopped: `read` failed 3 times in a row".to_string()),
            ("turn_error".to_string(), "The turn failed: x".to_string()),
        ];
        let why = stop_reason_of(&rows).unwrap();
        assert!(why.starts_with("Loop detection stopped it (Stopped: `read` failed"), "{why}");
        assert_eq!(stop_reason_of(&rows[1..]).as_deref(), Some("The turn failed: x"));
        assert_eq!(stop_reason_of(&[]), None);
    }

    #[test]
    fn transient_reads_the_status_first() {
        assert!(transient_message("chat/completions 503 Service Unavailable: overloaded"));
        assert!(transient_message("chat/completions 429 Too Many Requests"));
        assert!(!transient_message("chat/completions 401 Unauthorized: bad key"));
        assert!(!transient_message("chat/completions 404 Not Found: model gpt-9 does not exist"));
        assert!(transient_message("The connection to Coder dropped part-way through its answer"));
        assert!(transient_message("error sending request for url (http://localhost:8801/v1)"));
        // The wording `AppError::Http` gives an unreachable provider since round 12.
        assert!(transient_message("http error: couldn't connect to http://localhost:8801/v1/chat/completions: dns error: failed to lookup address"));
        assert!(transient_message("http error: timed out waiting for http://localhost:8801/v1/chat/completions"));
        assert!(!transient_message("The model returned an empty response — no text and no tool calls."));
    }

    /// A chat with a zone `z` beside its own, for the tests below: messages go in as the app writes them, after the last one.
    struct Clocked(SqlitePool);

    impl Clocked {
        /// `ahead`: how far the first question's time is ahead of this computer's clock (0: an ordinary chat).
        async fn new(ahead: i64) -> Self {
            let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
            crate::db::MIGRATOR.run(&db).await.unwrap();
            sqlx::raw_sql(
                "INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0);
                 INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'z', 'm', 0, 0);
                 INSERT INTO chat_zones (chat_id, zone_id) VALUES ('c', 'z');",
            )
            .execute(&db)
            .await
            .unwrap();
            let c = Clocked(db);
            c.say_at("q1", None, now_ts() + ahead).await;
            c
        }

        async fn say_at(&self, id: &str, zone: Option<&str>, at: i64) {
            let role = if id.starts_with('q') { "user" } else { "assistant" };
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, zone_id, created_at) VALUES (?1, 'c', ?2, ?3, ?4, ?5)")
                .bind(id).bind(role).bind(serde_json::json!([{ "type": "text", "text": id }]).to_string()).bind(zone).bind(at).execute(&self.0).await.unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(3)).await;
        }

        async fn say(&self, id: &str, zone: Option<&str>) {
            self.say_at(id, zone, crate::commands::message_time(&self.0, "c", now_ts()).await.unwrap()).await;
        }

        async fn log(&self, turn: &str, zone: Option<&str>, kind: &str) {
            crate::events::record(&self.0, "c", Some(turn), zone, kind, "", None).await;
            tokio::time::sleep(std::time::Duration::from_millis(3)).await;
        }
    }

    #[tokio::test]
    async fn an_earlier_answer_is_not_the_new_turns_whatever_its_time() {
        for ahead in [0, 3_600_000] {
            let c = Clocked::new(ahead).await;
            c.log("t1", None, "turn_start").await;
            c.log("s1", Some("z"), "turn_start").await;
            c.say("a1", None).await;
            c.say("s1", Some("z")).await;
            c.log("t1", None, "turn_end").await;
            assert!(side_cut(&c.0, "c").await.is_none(), "only the ending line was lost ({ahead})");
            c.log("s1", Some("z"), "turn_end").await;
            c.say("q2", None).await;
            c.log("t2", None, "turn_start").await;
            c.log("s2", Some("z"), "turn_start").await;
            c.say("a2", None).await;
            c.log("t2", None, "turn_end").await;
            // Closed before z wrote a word of its second answer.
            let i = side_cut(&c.0, "c").await.unwrap_or_else(|| panic!("Resume is offered ({ahead})"));
            assert_eq!((i.reason, i.side_only), ("crash", true));
            // The chat's own answer begun again, and closed before it wrote anything.
            c.log("t3", None, "turn_start").await;
            assert_eq!(interrupted_turn(&c.0, "c").await.map(|i| i.reason), Some("crash"), "a2 is the turn before's ({ahead})");
        }
    }

    #[tokio::test]
    async fn only_the_latest_rounds_columns_are_taken_up_again() {
        for ahead in [0, 3_600_000] {
            let c = Clocked::new(ahead).await;
            c.log("t1", None, "turn_start").await;
            c.log("s1", Some("z"), "turn_start").await;
            c.say("a1", None).await;
            c.log("t1", None, "turn_end").await;
            c.log("s1", Some("z"), "cancelled").await;
            c.say("q2", None).await;
            c.log("s2", Some("z"), "turn_start").await; // begun before the chat's own did
            c.log("t2", None, "turn_start").await;
            let lanes = |stops: Vec<LaneStop>| stops.into_iter().map(|l| l.turn_id.unwrap()).collect::<Vec<_>>();
            assert_eq!(lanes(stopped_lanes(&c.0, "c", true).await), ["t2", "s2"], "closed now ({ahead})");
            c.log("s2", Some("z"), "cancelled").await;
            c.log("t2", None, "cancelled").await;
            assert_eq!(lanes(stopped_lanes(&c.0, "c", true).await), ["t2", "s2"], "{ahead}");
            c.say("q3", None).await;
            c.log("t3", None, "turn_start").await;
            c.log("t3", None, "cancelled").await;
            assert_eq!(lanes(stopped_lanes(&c.0, "c", true).await), ["t3"], "z was stopped in the round before ({ahead})");
        }
    }

    #[tokio::test]
    async fn a_question_from_before_the_answer_is_answered_whatever_its_time() {
        for ahead in [0, 3_600_000] {
            let c = Clocked::new(ahead).await;
            c.log("t1", None, "turn_start").await;
            assert!(!answered(&c.0, "c").await);
            c.say("a1", None).await;
            c.log("t1", None, "turn_end").await;
            assert!(answered(&c.0, "c").await, "{ahead}");
            c.say("q2", None).await;
            assert!(!answered(&c.0, "c").await, "{ahead}");
        }
    }

    #[tokio::test]
    async fn a_zone_that_goes_on_is_told_its_own_part_of_this_round_only() {
        for ahead in [0, 3_600_000] {
            let c = Clocked::new(ahead).await;
            c.log("t1", None, "turn_start").await;
            c.say("first", None).await;
            c.log("t1", None, "turn_end").await;
            c.say("q2", None).await;
            c.log("t2", None, "turn_start").await;
            c.say("second", None).await;
            c.log("t2", None, "cancelled").await;
            let i = interrupted_turn(&c.0, "c").await.unwrap();
            let note = note_for(&c.0, "c", &i, None).await;
            assert!(note.contains("second") && !note.contains("[You wrote]\nfirst"), "{ahead}: {note}");
        }
    }
}
