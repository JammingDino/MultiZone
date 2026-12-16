//! Streamed text on its way to the app's windows (and, through them, every device following along).
//!
//! A model sends a token at a time, a fast one more than a hundred a second, and every event runs a script in each
//! window, shown or not. The window draws text 30 times a second, so more of the same text waits for up to one such
//! step and goes as one event. Anything else goes at once, after the text before it, so the order never changes.

use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const EVERY: Duration = Duration::from_millis(33);

struct Run {
    held: Option<Value>,
    sent: Instant,
}

/// One entry per chat (and perspective zone) in the middle of some text.
#[derive(Default)]
pub struct Hold(Mutex<HashMap<String, Run>>);

fn run_of(env: &Value) -> String {
    format!("{} {}", env["chatId"].as_str().unwrap_or(""), env["perspectiveZoneId"].as_str().unwrap_or(""))
}

/// Add `env`'s text to `held` when it is more of the same.
fn merge(held: &mut Value, env: &Value) -> bool {
    let (a, b) = (&held["event"], &env["event"]);
    if a["type"] != b["type"] || a["index"] != b["index"] {
        return false;
    }
    let (Some(was), Some(more)) = (a["delta"].as_str(), b["delta"].as_str()) else { return false };
    held["event"]["delta"] = format!("{was}{more}").into();
    true
}

impl Hold {
    /// Sends `env` with `emit`, or holds it: then the key to `flush` after `EVERY` is returned. Sent under the lock, so
    /// two threads cannot swap an order.
    pub fn send(&self, env: Value, emit: impl Fn(Value)) -> Option<String> {
        let key = run_of(&env);
        let mut runs = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(env["event"]["type"].as_str(), Some("token" | "thinking_token" | "tool_call_args_delta")) {
            if let Some(held) = runs.remove(&key).and_then(|r| r.held) {
                emit(held);
            }
            emit(env);
            return None;
        }
        let Some(run) = runs.get_mut(&key) else {
            runs.insert(key, Run { held: None, sent: Instant::now() });
            emit(env);
            return None;
        };
        match &mut run.held {
            Some(held) => {
                if !merge(held, &env) {
                    emit(std::mem::replace(held, env));
                }
                None // its flush is already on the way
            }
            None if run.sent.elapsed() >= EVERY => {
                run.sent = Instant::now();
                emit(env);
                None
            }
            None => {
                run.held = Some(env);
                Some(key)
            }
        }
    }

    pub fn flush(&self, key: &str, emit: impl Fn(Value)) {
        let mut runs = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(run) = runs.get_mut(key) {
            if let Some(held) = run.held.take() {
                run.sent = Instant::now();
                emit(held);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;

    fn text(chat: &str, kind: &str, delta: &str) -> Value {
        json!({ "chatId": chat, "event": { "type": kind, "delta": delta } })
    }

    #[test]
    fn joins_a_run_and_keeps_the_order() {
        let (hold, out) = (Hold::default(), RefCell::new(Vec::new()));
        let emit = |v: Value| out.borrow_mut().push(format!("{} {}", v["chatId"].as_str().unwrap(), v["event"]["delta"].as_str().or(v["event"]["type"].as_str()).unwrap()));
        assert!(hold.send(text("a", "token", "One"), emit).is_none()); // the first at once
        let key = hold.send(text("a", "token", " two"), emit).expect("held, with one flush to come");
        assert!(hold.send(text("a", "token", " three"), emit).is_none());
        hold.send(text("b", "token", "Other"), emit); // another chat waits for nobody
        hold.send(text("a", "thinking_token", "hm"), emit); // other text sends what was held
        hold.send(json!({ "chatId": "a", "event": { "type": "done" } }), emit);
        hold.flush(&key, emit); // late: nothing left
        assert_eq!(*out.borrow(), ["a One", "b Other", "a  two three", "a hm", "a done"]);
    }

    #[test]
    fn the_rest_comes_with_the_flush() {
        let (hold, out) = (Hold::default(), RefCell::new(String::new()));
        let emit = |v: Value| out.borrow_mut().push_str(v["event"]["delta"].as_str().unwrap());
        hold.send(text("a", "token", "x"), emit);
        let key = hold.send(text("a", "token", "y"), emit).unwrap();
        assert_eq!(*out.borrow(), "x");
        hold.flush(&key, emit);
        assert_eq!(*out.borrow(), "xy");
    }
}
