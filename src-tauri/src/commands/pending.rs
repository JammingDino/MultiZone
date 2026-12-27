//! Messages the user typed while a turn was already running (0.9.12).
//!
//! Until now the composer had exactly one state while the model worked: a Stop
//! button. Anything you noticed mid-turn — a wrong direction to correct, a
//! second bug you spotted while watching the first one being fixed — you had to
//! hold in your head until the turn ended, or throw the turn away to say it.
//!
//! Both are avoidable, and they are two different asks, so there are two modes:
//!
//! * **Steer** — hand it to the model *inside* the running turn. The agentic
//!   loop drains this at the top of each step, so the note lands at the next
//!   point where the model is choosing what to do rather than interrupting a
//!   half-written sentence. Not a cancel: everything it has done so far stands.
//! * **Next** — hold it until the turn is finished, then send it as an ordinary
//!   message. This is the "queue the follow-up while I think of it" case.
//!
//! A steer the model never got to (it finished the turn first) is not dropped —
//! it falls through to the same follow-up turn a `next` message gets, which is
//! what the user meant either way. A *cancelled* turn drops the queue instead:
//! stop means stop.
//!
//! The registry is process-global, like the background-subagent one in
//! `tools::subchat`, because the GUI and the HTTP API build their own
//! `EngineCtx` and both drive the same chats.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use sqlx::SqlitePool;
use tauri::{AppHandle, State};

use crate::chat_lock::seal::sealed_sql;
use crate::commands::messages::{EngineCtx, InputPart, StreamPayload, StreamSink, SIMPLE_ZONE_ID, SMART_ZONE_ID};
use crate::error::AppResult;
use crate::state::AppState;

/// When a queued message should reach the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// At the running turn's next step.
    Steer,
    /// As a fresh turn once this one has finished.
    Next,
}

/// The zone and model picked for one message, as `POST .../messages` takes them; none of them = the chat's own.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pick {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zone_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

impl Pick {
    pub fn new(zone_id: Option<String>, model: Option<String>) -> Self {
        let set = |s: Option<String>| s.filter(|s| !s.trim().is_empty());
        Self { zone_id: set(zone_id), model: set(model) }
    }

    /// When a message with this pick can go out: a running turn keeps its own zone and model, so one picked for another waits.
    pub fn mode(&self, asked: Mode) -> Mode {
        if *self == Self::default() { asked } else { Mode::Next }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Pending {
    pub id: String,
    pub text: String,
    /// Sent to the model unseen, as the composer would: a `/skill`'s
    /// instructions, so the word still loads it when the message was queued.
    pub hidden: Vec<String>,
    pub mode: Mode,
    #[serde(flatten)]
    pub pick: Pick,
    /// Left behind by a turn that failed or was stopped: shown as a chip with
    /// Send now / Discard, and never delivered by a later turn on its own.
    pub held: bool,
    /// Run once's work (`triggers::restart::turn_asks`): the turn it starts asks before what has an effect.
    #[serde(skip)]
    pub asks_first: bool,
    /// An agent sent it (a sub-agent's lead), so the turn it starts is no person's.
    #[serde(skip)]
    pub from_agent: bool,
    /// Not typed by you just now: the `stops_so_far` when it was asked for. A Stop of the chat since then is for it too.
    #[serde(skip)]
    pub stops_before: Option<u64>,
}

impl Pending {
    pub fn stopped(&self, chat_id: &str) -> bool {
        self.stops_before.is_some_and(|n| crate::commands::messages::stopped_since(chat_id, n))
    }
}

static QUEUES: OnceLock<Mutex<HashMap<String, Vec<Pending>>>> = OnceLock::new();

fn queues() -> &'static Mutex<HashMap<String, Vec<Pending>>> {
    QUEUES.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Add your own message to a chat's queue. Returns its id.
#[cfg(test)]
pub fn push(chat_id: &str, id: Option<String>, text: String, hidden: Vec<String>, mode: Mode) -> String {
    push_as(chat_id, id, text, hidden, mode, Pick::default(), false, false, None)
}

/// [`push`], saying whether it is Run once's work and whether an agent sent it.
pub fn push_as(chat_id: &str, id: Option<String>, text: String, hidden: Vec<String>, mode: Mode, pick: Pick, asks_first: bool, from_agent: bool, stops_before: Option<u64>) -> String {
    let id = crate::commands::id_or_new(id);
    let mut map = queues().lock().unwrap();
    map.entry(chat_id.to_string())
        .or_default()
        .push(Pending { id: id.clone(), text, hidden, mode, pick, held: false, asks_first, from_agent, stops_before });
    id
}

/// [`push_as`] behind the chat's running turn; `None` when none is running. The turn's end takes the chat out of `streams`
/// and then empties the queue, so with `streams` locked across the look and the push nothing is left with no turn to send it.
/// `tell` shows the chip under its id. Called before the push: once queued it may be delivered at any moment, and a chip
/// shown after that stayed for good.
pub async fn push_if_running(
    streams: &tokio::sync::RwLock<HashMap<String, std::sync::Arc<std::sync::atomic::AtomicBool>>>,
    chat_id: &str,
    id: Option<String>,
    text: String,
    hidden: Vec<String>,
    mode: Mode,
    pick: Pick,
    asks_first: bool,
    from_agent: bool,
    stops_before: Option<u64>,
    tell: impl FnOnce(&str),
) -> Option<String> {
    let running = streams.read().await;
    running.contains_key(chat_id).then(|| {
        let id = crate::commands::id_or_new(id);
        tell(&id);
        push_as(chat_id, Some(id), text, hidden, mode, pick, asks_first, from_agent, stops_before)
    })
}

/// [`push_if_running`], its row written first: nothing can take the message before it is kept, so nothing has to guess
/// afterwards whether one that is gone from the queue was saved.
#[allow(clippy::too_many_arguments)]
pub async fn queue_if_running(
    db: &SqlitePool,
    streams: &tokio::sync::RwLock<HashMap<String, std::sync::Arc<std::sync::atomic::AtomicBool>>>,
    chat_id: &str,
    id: Option<String>,
    text: String,
    hidden: Vec<String>,
    mode: Mode,
    pick: Pick,
    asks_first: bool,
    from_agent: bool,
    stops_before: Option<u64>,
    tell: impl FnOnce(&str),
) -> Option<String> {
    let id = crate::commands::id_or_new(id);
    let row = Pending { id: id.clone(), text: text.clone(), hidden: hidden.clone(), mode, pick: pick.clone(), held: false, asks_first, from_agent, stops_before };
    write_row(db, chat_id, &row).await;
    let queued = push_if_running(streams, chat_id, Some(id.clone()), text, hidden, mode, pick, asks_first, from_agent, stops_before, tell).await;
    if queued.is_none() {
        forget(db, &[id]).await;
    }
    queued
}

/// One chat's queued and held messages, in order.
pub fn list(chat_id: &str) -> Vec<Pending> {
    queues().lock().unwrap().get(chat_id).cloned().unwrap_or_default()
}

/// Take a held message out for Send now.
pub fn take_held(chat_id: &str, id: &str) -> Option<Pending> {
    let mut map = queues().lock().unwrap();
    let list = map.get_mut(chat_id)?;
    let at = list.iter().position(|p| p.id == id && p.held)?;
    let p = list.remove(at);
    if list.is_empty() {
        map.remove(chat_id);
    }
    Some(p)
}

// ── Durable copy (migration 310) ─────────────────────────────────────────────
// The registry above stays the hot path; these keep the table in step with it so a restart
// can bring the queue back, held. Failures are logged, not fatal: the in-memory queue still works.

/// Write a queued message (by id) to the table again.
#[cfg(test)]
pub async fn persist(db: &SqlitePool, chat_id: &str, id: &str) {
    let Some(p) = list(chat_id).into_iter().find(|p| p.id == id) else { return };
    write_row(db, chat_id, &p).await;
    // Delivered while it was being written: its `forget` found no row yet, and this one would come back after a restart.
    if !list(chat_id).iter().any(|p| p.id == id) {
        forget(db, &[id.to_string()]).await;
    }
}

async fn write_row(db: &SqlitePool, chat_id: &str, p: &Pending) {
    let mode = if p.mode == Mode::Steer { "steer" } else { "next" };
    let hidden = serde_json::to_string(&p.hidden).unwrap_or_else(|_| "[]".into());
    let r = sqlx::query(
        "INSERT OR REPLACE INTO pending_messages (id, chat_id, text, hidden, mode, state, asks_first, zone_id, model) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )
    .bind(&p.id)
    .bind(chat_id)
    .bind(&p.text)
    .bind(hidden)
    .bind(mode)
    .bind(if p.held { "held" } else { "queued" })
    .bind(p.asks_first)
    .bind(&p.pick.zone_id)
    .bind(&p.pick.model)
    .execute(db)
    .await;
    if let Err(e) = r {
        tracing::warn!("could not keep queued message {}: {e}", p.id);
    }
}

/// The messages were delivered or discarded: drop their rows.
pub async fn forget(db: &SqlitePool, ids: &[String]) {
    for id in ids {
        if let Err(e) = sqlx::query("DELETE FROM pending_messages WHERE id = ?1").bind(id).execute(db).await {
            tracing::warn!("could not drop queued message {id}: {e}");
        }
    }
}

/// A path that takes messages out without a db in hand (a background sub-agent's `settle`) leaves
/// their rows behind: drop every row of the chat that the registry no longer holds, but those `going` into its next
/// turn, which drops them as it saves them.
pub async fn sync_chat_but(db: &SqlitePool, chat_id: &str, going: &[Pending]) {
    let live: Vec<String> = list(chat_id).iter().chain(going).map(|p| p.id.clone()).collect();
    // One still encrypted is in the table alone: the registry gets it when its chat is opened.
    let rows: Vec<String> = sqlx::query_scalar(&format!("SELECT id FROM pending_messages WHERE chat_id = ?1 AND NOT {}", sealed_sql("text")))
        .bind(chat_id)
        .fetch_all(db)
        .await
        .unwrap_or_default();
    forget(db, &rows.into_iter().filter(|id| !live.contains(id)).collect::<Vec<_>>()).await;
}

#[cfg(test)]
pub async fn sync_chat(db: &SqlitePool, chat_id: &str) {
    sync_chat_but(db, chat_id, &[]).await;
}

/// A stop or failure left these behind.
pub async fn mark_held(db: &SqlitePool, ids: &[String]) {
    for id in ids {
        let _ = sqlx::query("UPDATE pending_messages SET state = 'held' WHERE id = ?1").bind(id).execute(db).await;
    }
}

/// At start: whatever a restart cut off comes back as held chips, never sent on its own.
pub async fn restore(db: &SqlitePool) {
    let _ = sqlx::query("DELETE FROM pending_messages WHERE chat_id NOT IN (SELECT id FROM chats)").execute(db).await;
    let _ = sqlx::query("UPDATE pending_messages SET state = 'held'").execute(db).await;
    bring_back(db, None).await;
}

/// Put rows of the table that the registry doesn't hold into it, held: all of them, or `only` these. One still
/// encrypted waits for its chat to be opened, which brings it back.
pub async fn bring_back(db: &SqlitePool, only: Option<&[String]>) {
    let rows: Vec<(String, String, String, String, String, bool, Option<String>, Option<String>)> = sqlx::query_as(&format!(
        "SELECT id, chat_id, text, hidden, mode, asks_first, zone_id, model FROM pending_messages WHERE NOT {} AND NOT {} ORDER BY seq",
        sealed_sql("text"),
        sealed_sql("hidden"),
    ))
    .fetch_all(db)
    .await
    .unwrap_or_default();
    let mut map = queues().lock().unwrap();
    for (id, chat, text, hidden, mode, asks_first, zone_id, model) in rows {
        if only.is_some_and(|only| !only.contains(&id)) {
            continue;
        }
        let list = map.entry(chat).or_default();
        if list.iter().any(|p| p.id == id) {
            continue;
        }
        let mode = if mode == "steer" { Mode::Steer } else { Mode::Next };
        list.push(Pending { id, text, hidden: serde_json::from_str(&hidden).unwrap_or_default(), mode, pick: Pick { zone_id, model }, held: true, asks_first, from_agent: false, stops_before: None });
    }
}

/// Take the `steer` entries for a chat, in the order they were queued, leaving
/// anything marked `next` for the follow-up turn. Called once per step of the
/// agentic loop, so it must stay cheap when the queue is empty — which is
/// almost always.
pub fn take_steers(chat_id: &str) -> Vec<Pending> {
    let mut map = queues().lock().unwrap();
    let Some(list) = map.get_mut(chat_id) else {
        return Vec::new();
    };
    let mut taken = Vec::new();
    list.retain(|p| {
        if p.mode == Mode::Steer && !p.held {
            taken.push(p.clone());
            false
        } else {
            true
        }
    });
    if list.is_empty() {
        map.remove(chat_id);
    }
    taken
}

/// Take everything left for a chat — the `next` messages plus any steer the
/// turn ended before reaching.
pub fn take_all(chat_id: &str) -> Vec<Pending> {
    let mut map = queues().lock().unwrap();
    let Some(list) = map.get_mut(chat_id) else { return Vec::new() };
    let (held, taken) = std::mem::take(list).into_iter().partition(|p| p.held);
    *list = held;
    if list.is_empty() {
        map.remove(chat_id);
    }
    taken
}

/// Of what is about to go out as one message, those picked for the same zone and model as the first; from the first
/// that isn't, they wait for the turn after.
pub fn alike(chat_id: &str, mut queued: Vec<Pending>) -> Vec<Pending> {
    let other = queued.iter().position(|p| p.pick != queued[0].pick).unwrap_or(queued.len());
    let later = queued.split_off(other);
    if !later.is_empty() {
        put_back(chat_id, later);
    }
    queued
}

/// Back at the front of the queue: taken, and then not saved.
pub fn put_back(chat_id: &str, queued: Vec<Pending>) {
    queues().lock().unwrap().entry(chat_id.to_string()).or_default().splice(0..0, queued);
}

/// Keep what a failed or stopped turn left behind, for the user to send or discard: sent, it is theirs.
pub fn hold(chat_id: &str, queued: Vec<Pending>) {
    let mut map = queues().lock().unwrap();
    map.entry(chat_id.to_string()).or_default().extend(queued.into_iter().map(|p| Pending { held: true, from_agent: false, stops_before: None, ..p }));
}

/// [`hold`], each row written first: only then is there anything for Send now to take. A row written as it was being sent
/// came back after a crash, sent already.
pub async fn keep_held(db: &SqlitePool, chat_id: &str, queued: Vec<Pending>) {
    for p in &queued {
        write_row(db, chat_id, &Pending { held: true, ..p.clone() }).await;
    }
    let zones: std::collections::HashSet<String> = queued.iter().filter_map(|p| p.pick.zone_id.clone()).collect();
    hold(chat_id, queued);
    // One deleted while these were out of the queue: `zone_gone` had nothing to find then.
    for z in zones.iter().filter(|z| ![SIMPLE_ZONE_ID, SMART_ZONE_ID].contains(&z.as_str())) {
        if let Ok(None) = sqlx::query_scalar::<_, i64>("SELECT 1 FROM zones WHERE id = ?1").bind(z).fetch_optional(db).await {
            zone_gone(db, z).await;
        }
    }
}

/// A zone was deleted: what waits to be sent to it goes out in its chat's own zone instead.
pub async fn zone_gone(db: &SqlitePool, zone_id: &str) {
    for p in queues().lock().unwrap().values_mut().flatten().filter(|p| p.pick.zone_id.as_deref() == Some(zone_id)) {
        p.pick = Pick::default();
    }
    if let Err(e) = sqlx::query("UPDATE pending_messages SET zone_id = NULL, model = NULL WHERE zone_id = ?1").bind(zone_id).execute(db).await {
        tracing::warn!("could not move what was queued for zone {zone_id}: {e}");
    }
}

/// Drop one queued message before it is delivered (the ✕ on its chip).
pub fn remove(chat_id: &str, id: &str) -> bool {
    let mut map = queues().lock().unwrap();
    let Some(list) = map.get_mut(chat_id) else {
        return false;
    };
    let before = list.len();
    list.retain(|p| p.id != id);
    let removed = list.len() != before;
    if list.is_empty() {
        map.remove(chat_id);
    }
    removed
}

/// Queue a message for a chat whose turn is already running.
///
/// Returns the id it was queued under and whether a turn is actually in flight.
/// `running: false` means the turn ended between the user pressing send and this
/// call — the message is *not* queued, and the caller should send it normally
/// rather than leave it sitting in a queue with nothing to drain it.
///
/// `zone_id` and `model`: picked for this message alone, as in a send. It then waits for the turn's end, whatever `mode` says.
#[tauri::command(root = "crate")]
pub async fn queue_chat_message(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
    id: Option<String>,
    text: String,
    hidden: Option<Vec<String>>,
    mode: Mode,
    zone_id: Option<String>,
    model: Option<String>,
) -> AppResult<serde_json::Value> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let pick = Pick::new(zone_id, model);
    let mode = pick.mode(mode);
    // Every window and the phone show the chip, not only the one that typed it.
    let tell = |id: &str| StreamSink::tauri(app).emit(&chat_id, StreamPayload::PendingQueued { id: id.into(), text: text.clone(), mode, pick: pick.clone() });
    let Some(id) = queue_if_running(&state.db, &state.active_streams, &chat_id, id, text.clone(), hidden.unwrap_or_default(), mode, pick.clone(), false, false, None, tell).await else {
        return Ok(serde_json::json!({ "running": false, "id": serde_json::Value::Null }));
    };
    Ok(serde_json::json!({ "running": true, "id": id }))
}

/// Queued `next` messages as one turn's input: their text joined, then every
/// hidden part they carried.
pub fn as_parts(queued: &[Pending]) -> Vec<InputPart> {
    let text = queued.iter().map(|p| p.text.as_str()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
    let hidden = queued.iter().flat_map(|p| p.hidden.iter().cloned()).map(|text| InputPart::HiddenText { text });
    // Hidden parts alone (the app's own line) stay that: an empty text would show as an empty message.
    (!text.is_empty()).then_some(InputPart::Text { text }).into_iter().chain(hidden).collect()
}

/// How the turn that sends them runs: as your own message, unless one of them is Run once's work or agents sent them all.
pub fn turn_of(queued: &[Pending]) -> crate::commands::messages::TurnOverride {
    let pick = queued.first().map(|p| p.pick.clone()).unwrap_or_default();
    crate::commands::messages::TurnOverride {
        zone_id: pick.zone_id,
        model: pick.model,
        asks_first: queued.iter().any(|p| p.asks_first),
        agent_driven: !queued.is_empty() && queued.iter().all(|p| p.from_agent),
        from_queue: queued.to_vec(),
        ..Default::default()
    }
}

/// Drop a queued message that hasn't been delivered yet.
#[tauri::command(root = "crate")]
pub async fn cancel_pending_message(state: State<'_, AppState>, chat_id: String, message_id: String) -> AppResult<bool> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let removed = remove(&chat_id, &message_id);
    forget(&state.db, &[message_id]).await;
    Ok(removed)
}

/// The chat's queued and held messages (what a window or phone lists on opening it).
#[tauri::command(root = "crate")]
pub async fn list_pending_messages(state: State<'_, AppState>, chat_id: String) -> AppResult<Vec<Pending>> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    Ok(list(&chat_id))
}

/// Discard: drop one, and tell every window.
#[tauri::command(root = "crate")]
pub async fn discard_pending_message(app: AppHandle, state: State<'_, AppState>, chat_id: String, pid: String) -> AppResult<bool> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let removed = remove(&chat_id, &pid);
    forget(&state.db, &[pid.clone()]).await;
    StreamSink::tauri(app).emit(&chat_id, StreamPayload::PendingCleared { ids: vec![pid] });
    Ok(removed)
}

/// Send now on a held message: it goes out as an ordinary message, with the hidden parts it
/// carried (a `/skill`'s instructions), in the background.
#[tauri::command(root = "crate")]
pub async fn send_pending_message(app: AppHandle, state: State<'_, AppState>, chat_id: String, pid: String) -> AppResult<()> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let p = take_held(&chat_id, &pid).ok_or_else(|| crate::error::AppError::NotFound(format!("held message {pid}")))?;
    let sink = StreamSink::tauri(app);
    sink.emit(&chat_id, StreamPayload::PendingCleared { ids: vec![pid] });
    let ctx = EngineCtx::from_state(&state);
    let (ov, parts) = (turn_of(std::slice::from_ref(&p)), as_parts(&[p]));
    tokio::spawn(crate::chat_lock::carry(async move {
        if let Err(e) = crate::commands::messages::run_send_entry(&ctx, &sink, &chat_id, parts, ov).await {
            tracing::warn!("held message for {chat_id} failed to send: {e}");
        }
    }));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::new_id;

    #[test]
    fn steers_drain_first_and_next_messages_survive() {
        let chat = format!("chat-{}", new_id());
        push(&chat, Some("a".into()), "steer one".into(), vec![], Mode::Steer);
        push(&chat, Some("b".into()), "after".into(), vec![], Mode::Next);
        push(&chat, Some("c".into()), "steer two".into(), vec![], Mode::Steer);

        let steers = take_steers(&chat);
        assert_eq!(
            steers.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["a", "c"],
            "steers drain in queue order"
        );
        assert!(take_steers(&chat).is_empty(), "and only once");

        let rest = take_all(&chat);
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].id, "b");
        assert!(take_all(&chat).is_empty());
    }

    #[test]
    fn held_messages_wait_for_the_user_and_are_not_delivered_by_a_later_turn() {
        let chat = format!("chat-{}", new_id());
        push(&chat, Some("a".into()), "left over".into(), vec![], Mode::Next);
        hold(&chat, take_all(&chat));
        push(&chat, Some("b".into()), "new".into(), vec![], Mode::Next);
        assert_eq!(take_all(&chat).iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["b"]);
        assert!(take_all(&chat).is_empty(), "the held one is still there, untouched");
        assert!(remove(&chat, "a"), "Discard removes it");
    }

    #[tokio::test]
    async fn a_waiting_message_keeps_the_zone_and_model_picked_for_it() {
        let db = db().await;
        let chat = format!("chat-{}", new_id());
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES (?1, 't', 0, 0)").bind(&chat).execute(&db).await.unwrap();
        let pick = Pick::new(Some("z".into()), Some(" ".into()));
        assert_eq!(pick.model, None, "nothing typed is no model");
        assert_eq!((pick.mode(Mode::Steer), Pick::default().mode(Mode::Steer)), (Mode::Next, Mode::Steer), "a running turn keeps its zone");
        for (id, p) in [("a", &pick), ("b", &pick), ("c", &Pick::default()), ("d", &pick)] {
            push_as(&chat, Some(format!("{chat}{id}")), id.into(), vec![], Mode::Next, p.clone(), false, false, None);
            persist(&db, &chat, &format!("{chat}{id}")).await;
        }
        let texts = |q: &[Pending]| q.iter().map(|p| p.text.clone()).collect::<Vec<_>>();
        let first = alike(&chat, take_all(&chat));
        assert_eq!((texts(&first), turn_of(&first).zone_id.as_deref()), (vec!["a".into(), "b".into()], Some("z")));
        forget(&db, &first.iter().map(|p| p.id.clone()).collect::<Vec<_>>()).await;
        let then = alike(&chat, take_all(&chat));
        assert_eq!((texts(&then), turn_of(&then).zone_id), (vec!["c".to_string()], None), "the chat's own, in a turn of its own");
        // A restart keeps it too.
        take_all(&chat);
        restore(&db).await;
        assert_eq!(list(&chat).into_iter().find(|p| p.text == "d").unwrap().pick, pick);
        // Its zone deleted: the chat's own, now and after a restart.
        zone_gone(&db, "z").await;
        assert_eq!(list(&chat).into_iter().find(|p| p.text == "d").unwrap().pick, Pick::default());
        take_all(&chat);
        restore(&db).await;
        assert_eq!(list(&chat).into_iter().find(|p| p.text == "d").unwrap().pick, Pick::default());
        // Deleted while it was on its way out: held again it is for the chat's own too, or Send now would fail each time. A quick chat's stays.
        let quick = Pick::new(Some(SIMPLE_ZONE_ID.into()), None);
        for (id, p) in [("e", &pick), ("f", &quick)] {
            push_as(&chat, Some(format!("{chat}{id}")), id.into(), vec![], Mode::Next, p.clone(), false, false, None);
        }
        let out = take_all(&chat);
        zone_gone(&db, "z").await;
        keep_held(&db, &chat, out).await;
        let picks = || list(&chat).into_iter().filter(|p| "ef".contains(&p.text)).map(|p| p.pick).collect::<Vec<_>>();
        assert_eq!(picks(), [Pick::default(), quick.clone()]);
        queues().lock().unwrap().remove(&chat);
        restore(&db).await;
        assert_eq!(picks(), [Pick::default(), quick]);
        queues().lock().unwrap().remove(&chat);
    }

    #[test]
    fn removing_the_last_entry_clears_the_chat_key() {
        let chat = format!("chat-{}", new_id());
        push(&chat, Some("x".into()), "hi".into(), vec![], Mode::Next);
        assert!(remove(&chat, "x"));
        assert!(!remove(&chat, "x"), "a second removal is a no-op");
        assert!(!queues().lock().unwrap().contains_key(&chat));
    }

    #[test]
    fn queued_messages_keep_their_hidden_skill_parts() {
        let q = vec![
            Pending { id: "a".into(), text: "one /review".into(), hidden: vec!["skill: review".into()], mode: Mode::Next, pick: Pick::default(), held: false, asks_first: false, from_agent: false, stops_before: None },
            Pending { id: "b".into(), text: "two".into(), hidden: vec![], mode: Mode::Next, pick: Pick::default(), held: false, asks_first: false, from_agent: false, stops_before: None },
        ];
        let parts = as_parts(&q);
        assert!(matches!(&parts[0], InputPart::Text { text } if text == "one /review\n\ntwo"));
        assert!(matches!(&parts[1], InputPart::HiddenText { text } if text == "skill: review"));
        assert_eq!(parts.len(), 2);
    }

    /// The turn's end takes the chat out and then empties its queue. A message that saw it running, and was put in the queue
    /// after that, was never sent. The queue held here is the pause between the look and the push.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_turn_cannot_end_between_the_look_and_the_push() {
        let chat = format!("chat-{}", new_id());
        let streams = std::sync::Arc::new(tokio::sync::RwLock::new(HashMap::from([(chat.clone(), Default::default())])));
        let send = |streams: std::sync::Arc<tokio::sync::RwLock<_>>, chat: String| tokio::spawn(async move { push_if_running(&streams, &chat, None, "hi".into(), vec![], Mode::Next, Pick::default(), false, false, None, |_| ()).await });
        let queue = queues().lock().unwrap();
        let sent = send(streams.clone(), chat.clone());
        std::thread::sleep(std::time::Duration::from_millis(200));
        let could_end = streams.try_write().is_ok();
        drop(queue);
        assert!(!could_end);
        assert!(sent.await.unwrap().is_some());
        streams.write().await.remove(&chat);
        assert_eq!(take_all(&chat).len(), 1, "the turn's end finds it");
        assert_eq!(send(streams, chat.clone()).await.unwrap(), None);
        assert!(list(&chat).is_empty(), "nothing is left to send it");
    }

    /// A steer may be delivered the moment it is queued. The chip told of after that came back for good.
    #[tokio::test]
    async fn the_chip_is_told_of_before_the_message_can_be_delivered() {
        let chat = format!("chat-{}", new_id());
        let streams = tokio::sync::RwLock::new(HashMap::from([(chat.clone(), Default::default())]));
        let mut told = None;
        let id = push_if_running(&streams, &chat, None, "hi".into(), vec![], Mode::Steer, Pick::default(), false, false, None, |id| {
            assert!(list(&chat).is_empty(), "nothing could take it yet");
            told = Some(id.to_string());
        })
        .await;
        assert!(id.is_some() && id == told, "under the id it is queued with");
        assert_eq!(take_all(&chat).len(), 1);
        push_if_running(&streams, "ended", None, "hi".into(), vec![], Mode::Next, Pick::default(), false, false, None, |_| panic!("not queued, so no chip")).await;
    }

    #[test]
    fn hidden_text_alone_is_queued_as_it_was_sent() {
        let line = Pending { id: "a".into(), text: "".into(), hidden: vec!["The plan was approved".into()], mode: Mode::Next, pick: Pick::default(), held: false, asks_first: false, from_agent: false, stops_before: None };
        assert!(matches!(&as_parts(std::slice::from_ref(&line))[..], [InputPart::HiddenText { .. }]), "no empty message above it");
        let words = Pending { text: "go".into(), hidden: vec![], ..line.clone() };
        assert!(matches!(&as_parts(&[line, words])[0], InputPart::Text { text } if text == "go"));
    }

    #[test]
    fn a_leads_late_message_starts_a_turn_nobody_sits_at() {
        let chat = format!("chat-{}", new_id());
        push_as(&chat, None, "from the lead".into(), vec![], Mode::Steer, Pick::default(), false, true, None);
        let left = take_all(&chat);
        assert!(turn_of(&left).agent_driven);
        push(&chat, None, "mine".into(), vec![], Mode::Next);
        assert!(!turn_of(&[left[0].clone(), take_all(&chat).remove(0)]).agent_driven, "you are there");
        hold(&chat, left);
        assert!(!turn_of(&list(&chat)).agent_driven, "Send now is yours");
    }

    async fn db() -> SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&pool).await.unwrap();
        pool
    }

    async fn rows(db: &SqlitePool, chat: &str) -> Vec<(String, String)> {
        sqlx::query_as("SELECT id, state FROM pending_messages WHERE chat_id = ?1 ORDER BY seq").bind(chat).fetch_all(db).await.unwrap()
    }

    /// A steer can be delivered before its row is written; the row then stayed, and a restart offered it again.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_message_delivered_at_once_leaves_no_row() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::init(dir.path()).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('quick', 't', 0, 0)").execute(&db).await.unwrap();
        for _ in 0..300 {
            let id = push("quick", None, "hi".into(), vec![], Mode::Steer);
            let drain = { let db = db.clone(); tokio::spawn(async move { forget(&db, &take_steers("quick").into_iter().map(|p| p.id).collect::<Vec<_>>()).await }) };
            persist(&db, "quick", &id).await;
            drain.await.unwrap();
        }
        assert_eq!(rows(&db, "quick").await, []);
    }

    // T327: an agent's message asked for before Stop, queued while the chat winds down.
    #[tokio::test]
    async fn a_stop_is_for_what_was_asked_for_before_it_and_not_for_what_you_type_after() {
        let chat = format!("chat-{}", new_id());
        let before = crate::commands::messages::stops_so_far();
        crate::commands::messages::stop_turns(&Default::default(), &mut vec![chat.clone()]).await;
        let after = crate::commands::messages::stops_so_far();
        for (id, stops) in [("late", Some(before)), ("yours", None), ("new", Some(after))] {
            push_as(&chat, Some(id.into()), id.into(), vec![], Mode::Next, Pick::default(), false, stops.is_some(), stops);
        }
        let (late, sent): (Vec<_>, Vec<_>) = take_all(&chat).into_iter().partition(|p| p.stopped(&chat));
        let ids = |q: &[Pending]| q.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
        assert_eq!((ids(&late), ids(&sent)), (vec!["late".to_string()], vec!["yours".to_string(), "new".to_string()]));
        // Sent by hand from its chip, it goes.
        hold(&chat, late);
        assert!(!take_held(&chat, "late").unwrap().stopped(&chat));
    }

    #[tokio::test]
    async fn queued_messages_are_stored_in_order_with_their_skill_parts() {
        let db = db().await;
        let chat = format!("chat-{}", new_id());
        for (id, hidden) in [("a", vec!["skill: review".to_string()]), ("b", vec![])] {
            push(&chat, Some(id.into()), format!("msg {id}"), hidden, Mode::Next);
            persist(&db, &chat, id).await;
        }
        assert_eq!(rows(&db, &chat).await, [("a".into(), "queued".into()), ("b".into(), "queued".into())]);
        let hidden: String = sqlx::query_scalar("SELECT hidden FROM pending_messages WHERE id = 'a'").fetch_one(&db).await.unwrap();
        assert_eq!(hidden, r#"["skill: review"]"#);
        // Delivered: the rows go.
        forget(&db, &["a".into(), "b".into()]).await;
        assert!(rows(&db, &chat).await.is_empty());
    }

    #[tokio::test]
    async fn a_restart_brings_the_queue_back_held_then_send_and_discard_work() {
        let db = db().await;
        let chat = format!("chat-{}", new_id());
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES (?1,'t',0,0)").bind(&chat).execute(&db).await.unwrap();
        push(&chat, Some("a".into()), "/review this".into(), vec!["skill: review".into()], Mode::Next);
        push(&chat, Some("b".into()), "second".into(), vec![], Mode::Steer);
        persist(&db, &chat, "a").await;
        persist(&db, &chat, "b").await;
        // The process "dies": the in-memory registry is gone, the table is not.
        queues().lock().unwrap().remove(&chat);
        assert!(list(&chat).is_empty());

        restore(&db).await;
        let l = list(&chat);
        assert_eq!(l.iter().map(|p| (p.id.as_str(), p.held)).collect::<Vec<_>>(), [("a", true), ("b", true)]);
        assert!(rows(&db, &chat).await.iter().all(|(_, s)| s == "held"));
        assert!(take_all(&chat).is_empty(), "never delivered by a turn on its own");
        assert!(take_steers(&chat).is_empty());

        // Send now keeps the skill part.
        let p = take_held(&chat, "a").unwrap();
        assert!(matches!(&as_parts(&[p])[1], InputPart::HiddenText { text } if text == "skill: review"));
        forget(&db, &["a".into()]).await;
        // Discard.
        assert!(remove(&chat, "b"));
        forget(&db, &["b".into()]).await;
        assert!(rows(&db, &chat).await.is_empty() && list(&chat).is_empty());
        assert!(take_held(&chat, "a").is_none(), "a second Send now finds nothing");
    }

    #[tokio::test]
    async fn a_settled_sub_agent_run_leaves_no_rows_behind() {
        let db = db().await;
        let chat = format!("sub-{}", new_id());
        push(&chat, Some("a".into()), "late".into(), vec![], Mode::Next);
        persist(&db, &chat, "a").await;
        take_all(&chat); // what `settle` does, with no db in hand
        sync_chat(&db, &chat).await;
        assert!(rows(&db, &chat).await.is_empty(), "so a restart does not bring it back held");
        // A held one stays.
        push(&chat, Some("h".into()), "kept".into(), vec![], Mode::Next);
        persist(&db, &chat, "h").await;
        let q = take_all(&chat);
        hold(&chat, q);
        sync_chat(&db, &chat).await;
        assert_eq!(rows(&db, &chat).await.len(), 1);
    }

    /// A background sub-agent's turn takes its queued message before it is saved: killed there, it was gone.
    #[tokio::test]
    async fn a_message_on_its_way_into_the_chat_keeps_its_row() {
        let db = db().await;
        let chat = format!("sub-{}", new_id());
        push(&chat, Some("a".into()), "mine".into(), vec![], Mode::Next);
        persist(&db, &chat, "a").await;
        let going = take_all(&chat); // `settle`: it goes into the next turn
        sync_chat_but(&db, &chat, &going).await;
        assert_eq!(rows(&db, &chat).await.len(), 1, "until the message is saved");
    }

    /// The turn ends while the message is first being written: taken, its row was then dropped before it was saved.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_turn_that_ends_as_a_message_is_first_written_does_not_drop_its_row() {
        let db = db().await;
        let chat = format!("chat-{}", new_id());
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES (?1, 't', 0, 0)").bind(&chat).execute(&db).await.unwrap();
        let streams = std::sync::Arc::new(tokio::sync::RwLock::new(HashMap::from([(chat.clone(), Default::default())])));
        let busy = db.acquire().await.unwrap(); // the one connection: the write waits
        let sent = {
            let (db, streams, chat) = (db.clone(), streams.clone(), chat.clone());
            tokio::spawn(async move { queue_if_running(&db, &streams, &chat, None, "hi".into(), vec![], Mode::Next, Pick::default(), false, false, None, |_| ()).await })
        };
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let mut taken = take_all(&chat); // the turn's end, meanwhile
        drop(busy);
        assert!(sent.await.unwrap().is_some());
        taken.extend(take_all(&chat));
        assert_eq!(taken.len(), 1, "sent once");
        assert_eq!(rows(&db, &chat).await.len(), 1, "and kept until it is saved");
        // The turn over: not queued, and no row left to offer it again.
        streams.write().await.remove(&chat);
        assert_eq!(queue_if_running(&db, &streams, &chat, None, "late".into(), vec![], Mode::Next, Pick::default(), false, false, None, |_| ()).await, None);
        assert_eq!(rows(&db, &chat).await.len(), 1);
    }

    /// The database is busy as a failed send's message is held again, and Send now is pressed at that moment.
    #[tokio::test]
    async fn a_held_message_can_be_sent_only_once_its_row_is_written() {
        let db = db().await; // one connection
        let chat = format!("chat-{}", new_id());
        push(&chat, Some("a".into()), "x".into(), vec![], Mode::Next);
        let (q, busy) = (take_all(&chat), db.acquire().await.unwrap());
        let held = tokio::spawn({ let (db, chat) = (db.clone(), chat.clone()); async move { keep_held(&db, &chat, q).await } });
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(take_held(&chat, "a").is_none(), "sent now, its row would be written after it");
        drop(busy);
        held.await.unwrap();
        assert_eq!(rows(&db, &chat).await, [("a".into(), "held".into())]);
        assert!(take_held(&chat, "a").is_some());
    }

    #[tokio::test]
    async fn rows_of_deleted_chats_are_dropped_on_restore() {
        let db = db().await;
        push("gone", Some("z".into()), "x".into(), vec![], Mode::Next);
        persist(&db, "gone", "z").await;
        queues().lock().unwrap().remove("gone");
        restore(&db).await;
        assert!(list("gone").is_empty() && rows(&db, "gone").await.is_empty());
    }

    #[tokio::test]
    async fn a_failed_turn_marks_its_queue_held_in_the_table() {
        let db = db().await;
        let chat = format!("chat-{}", new_id());
        push(&chat, Some("a".into()), "x".into(), vec![], Mode::Next);
        persist(&db, &chat, "a").await;
        let q = take_all(&chat);
        hold(&chat, q);
        mark_held(&db, &["a".into()]).await;
        assert_eq!(rows(&db, &chat).await, [("a".into(), "held".into())]);
        assert!(list(&chat)[0].held);
    }
}
