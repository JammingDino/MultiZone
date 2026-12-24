//! Questions a running turn is waiting on (`ask_user`, 0.24).
//!
//! The model asks one to four short questions and the turn *pauses inside the
//! tool call*: the card in the chat (or on a paired phone) answers it, and the
//! same turn goes on with the answers as the tool's result. Stop, or "decide
//! yourself", ends the wait. Nobody-is-there turns (schedules, sub-agents,
//! API callers) never wait: they are told to decide at once.
//!
//! A process-wide table rather than `AppState` plumbing: a question is
//! answered by its id, from any route or window, and dies with its turn.

use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use tokio::sync::oneshot;

/// What the model reads when nobody can be asked, or the user says so.
pub const DECIDE_YOURSELF: &str = "The user did not answer. Decide yourself: pick the recommended option (or the most sensible one), carry on, and say in one line what you chose.";

pub enum Reply {
    Answers(Vec<Value>),
    Skipped,
}

struct Pending {
    chat_id: String,
    /// The zone that asks, when it answers beside the chat's own.
    zone_id: Option<String>,
    questions: Value,
    requested_at: i64,
    tx: oneshot::Sender<Reply>,
}

static GATE: LazyLock<Mutex<HashMap<String, Pending>>> = LazyLock::new(Default::default);

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PendingQuestion {
    pub id: String,
    pub chat_id: String,
    pub zone_id: Option<String>,
    pub questions: Value,
    pub requested_at: i64,
}

/// The tool result for a question nobody was asked.
pub fn skipped_result(why: &str) -> String {
    json!({ "skipped": true, "answers": [], "note": format!("{why} {DECIDE_YOURSELF}") }).to_string()
}

/// Register a question and hand back its id and the channel its answer arrives on.
pub fn open(chat_id: &str, zone_id: Option<&str>, questions: Value) -> (String, oneshot::Receiver<Reply>) {
    let (tx, rx) = oneshot::channel();
    let id = crate::commands::new_id();
    let mut gate = GATE.lock().unwrap();
    gate.retain(|_, p| !p.tx.is_closed()); // a turn dropped before it could close its question must not leave it here for good
    gate.insert(
        id.clone(),
        Pending { chat_id: chat_id.to_string(), zone_id: zone_id.map(str::to_string), questions, requested_at: crate::commands::now_ts(), tx },
    );
    drop(gate);
    (id, rx)
}

pub fn close(id: &str) {
    GATE.lock().unwrap().remove(id);
}

/// Questions waiting now (all chats, or one), oldest first. One whose turn is gone is dropped.
pub fn pending(chat_id: Option<&str>) -> Vec<PendingQuestion> {
    let mut gate = GATE.lock().unwrap();
    gate.retain(|_, p| !p.tx.is_closed());
    let mut out: Vec<PendingQuestion> = gate
        .iter()
        .filter(|(_, p)| chat_id.map_or(true, |c| p.chat_id == c))
        .map(|(id, p)| PendingQuestion { id: id.clone(), chat_id: p.chat_id.clone(), zone_id: p.zone_id.clone(), questions: p.questions.clone(), requested_at: p.requested_at })
        .collect();
    out.sort_by_key(|q| q.requested_at);
    out
}

/// Answer a question. `answers` is one entry per question (a string, or an array of strings for
/// a multi-select); `skip` is "decide yourself". Returns the chat it belonged to, or `None` when
/// nothing is waiting under that id (already answered, stopped, or never asked).
pub fn answer(id: &str, answers: Vec<Value>, skip: bool) -> Option<String> {
    let p = GATE.lock().unwrap().remove(id)?;
    let chat = p.chat_id.clone();
    p.tx.send(if skip { Reply::Skipped } else { Reply::Answers(answers) }).ok().map(|_| chat)
}

/// Stop: every question in these chats ends as skipped (the turn is being cancelled anyway).
pub fn cancel_chats(chat_ids: &[String]) {
    let mut gate = GATE.lock().unwrap();
    let ids: Vec<String> = gate.iter().filter(|(_, p)| chat_ids.contains(&p.chat_id)).map(|(k, _)| k.clone()).collect();
    for id in ids {
        if let Some(p) = gate.remove(&id) {
            let _ = p.tx.send(Reply::Skipped);
        }
    }
}

/// The tool result for an answered question: each question beside its answer.
pub fn answered_result(questions: &Value, answers: &[Value]) -> String {
    let qs = questions.as_array().cloned().unwrap_or_default();
    let list: Vec<Value> = qs
        .iter()
        .enumerate()
        .map(|(i, q)| json!({ "question": q["question"], "answer": answers.get(i).cloned().unwrap_or(Value::Null) }))
        .collect();
    json!({ "skipped": false, "answers": list }).to_string()
}

/// Whether a zone's tool config turns live questions off (`"ask_user": "off"`).
pub fn zone_off(tool_config: &str) -> bool {
    serde_json::from_str::<Value>(tool_config).ok().and_then(|c| c.get("ask_user").and_then(Value::as_str).map(|s| s == "off")).unwrap_or(false)
}

/// Why a question must not wait, or `None` when the user is there to be asked: a run nobody is at
/// (a schedule, an API caller waiting on the reply, a sub-agent or compete candidate) or a zone with questions off.
pub fn nobody_to_ask(unattended: bool, tool_config: &str) -> Option<&'static str> {
    if unattended {
        Some("Nobody is at the window for this run.")
    } else if zone_off(tool_config) {
        Some("This zone does not ask the user questions.")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_answer_resumes_the_waiting_call() {
        let qs = json!([{ "question": "Which?", "options": ["A", "B"] }]);
        let (id, rx) = open("chat-q1", None, qs.clone());
        assert_eq!(pending(Some("chat-q1")).len(), 1);
        let waiter = tokio::spawn(async move { rx.await });
        assert_eq!(answer(&id, vec![json!("B")], false).as_deref(), Some("chat-q1"));
        let Ok(Reply::Answers(a)) = waiter.await.unwrap() else { panic!("no answer") };
        let out: Value = serde_json::from_str(&answered_result(&qs, &a)).unwrap();
        assert_eq!(out["answers"][0]["answer"], "B");
        assert!(pending(Some("chat-q1")).is_empty());
        assert!(answer(&id, vec![], false).is_none(), "answered once");
    }

    #[tokio::test]
    async fn skip_and_stop_say_decide_yourself() {
        let (id, rx) = open("chat-q2", None, json!([]));
        answer(&id, vec![], true);
        assert!(matches!(rx.await, Ok(Reply::Skipped)));
        let (_id, rx) = open("chat-q3", None, json!([]));
        cancel_chats(&["chat-q3".to_string()]);
        assert!(matches!(rx.await, Ok(Reply::Skipped)));
        assert!(skipped_result("Nobody is at the window.").contains("Decide yourself"));
    }

    #[test]
    fn a_question_whose_turn_vanished_is_swept_by_the_next_one() {
        let (id, rx) = open("chat-q4", None, json!([]));
        drop(rx); // the turn was dropped without closing it
        let (_id2, _rx2) = open("chat-q5", None, json!([]));
        assert!(!GATE.lock().unwrap().contains_key(&id));
    }

    #[test]
    fn unattended_runs_and_quiet_zones_never_wait() {
        assert!(nobody_to_ask(true, "{}").is_some(), "schedules, sub-agents, compete candidates");
        assert!(nobody_to_ask(false, r#"{"ask_user":"off"}"#).is_some());
        assert!(nobody_to_ask(false, "{}").is_none(), "an interactive chat waits by default");
        assert!(skipped_result(nobody_to_ask(true, "{}").unwrap()).contains("\"skipped\":true"));
    }

    #[test]
    fn a_zone_can_turn_questions_off() {
        assert!(zone_off(r#"{"ask_user":"off"}"#));
        assert!(!zone_off("{}"));
        assert!(!zone_off("not json"));
    }
}
