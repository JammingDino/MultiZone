//! What a goal does when it can't get on (docs/GOALS.md, "When something is in the way"): what a turn's error means for the
//! goal, and the waits that end by themselves. A wait is kept in memory: after a restart the first try finds out again.

use crate::commands::now_ts;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

const MINUTE: i64 = 60_000;
/// A wait this long is worth a card and a notice; a shorter one only shows on the goal's page.
pub const WORTH_TELLING: i64 = 30 * MINUTE;

/// What a turn's error means for the goal it is part of.
#[derive(Debug, PartialEq)]
pub enum Trouble {
    /// This turn's own: the item is tried again, and counted.
    Own,
    /// The plan's usage limit; it lifts then.
    Limit(i64),
    /// The provider isn't answering, or turns requests away for now. Any turn would fail.
    Outage(&'static str),
    /// No turn can work until the user puts it right: the key, the account or the model.
    Blocked,
}

/// `plan`: the plan report of the CLI that ran the turn, if one did.
pub fn read(error: &str, plan: Option<&Value>, now: i64) -> Trouble {
    if let Some(reset) = crate::limit_resume::reset_of(error, plan, now) {
        return Trouble::Limit(reset + MINUTE);
    }
    let status = error.split(|c: char| !c.is_ascii_digit()).filter(|w| w.len() == 3).find_map(|w| w.parse::<u16>().ok().filter(|c| (400..600).contains(c)));
    if crate::commands::messages::resume::transient_message(error) {
        return Trouble::Outage(if status == Some(429) { "the model's provider is turning requests away (too many at once, or the account's quota is used up)" } else { "the model's provider isn't answering" });
    }
    let gone = ["not found: zone", "not found: provider", "no provider configured"].iter().any(|w| error.contains(w));
    if gone || (error.contains("provider error") && matches!(status, Some(401..=404))) {
        return Trouble::Blocked;
    }
    Trouble::Own
}

/// Did git (or the app) fail because the disk took no more, or refused the write?
pub fn cannot_write(error: &str) -> bool {
    let e = error.to_lowercase();
    ["no space left", "not enough space", "disk is full", "disk quota", "read-only file system", "insufficient permission", "permission denied", "access is denied"].iter().any(|w| e.contains(w))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Wait {
    pub why: String,
    pub since: i64,
    pub until: i64,
    tries: usize,
    /// The next try has been set off (or asked for).
    fired: bool,
    /// The card that told the user, once one did.
    pub card: Option<String>,
}

impl Wait {
    pub fn note(&self) -> String {
        format!("Waiting: {}. It tries again by itself at {}, and goes on from where it stopped. **Check in now** tries at once.", self.why, clock(self.until))
    }
}

/// A time as a note says it: with its day when that isn't today.
pub fn clock(at: i64) -> String {
    use chrono::{Local, TimeZone};
    let t = Local.timestamp_millis_opt(at).earliest().unwrap_or_else(Local::now);
    t.format(if t.date_naive() == Local::now().date_naive() { "%H:%M" } else { "%H:%M on %a %-d %b" }).to_string()
}

type Waits = HashMap<String, Wait>;

fn waits() -> &'static Mutex<Waits> {
    static MAP: OnceLock<Mutex<Waits>> = OnceLock::new();
    MAP.get_or_init(Default::default)
}

/// How long until the next try, after this many: a provider down for a day is asked four times an hour.
fn gap(tries: usize) -> i64 {
    [2, 5, 10, 15][tries.min(3)] * MINUTE
}

fn put(map: &mut Waits, goal: &str, why: &str, until: Option<i64>, now: i64) -> Wait {
    let w = map.entry(goal.into()).or_insert_with(|| Wait { why: String::new(), since: now, until: 0, tries: 0, fired: true, card: None });
    // A second worker that fails on the same thing changes nothing.
    if w.fired || w.why != why {
        w.until = until.unwrap_or(now + gap(w.tries)).max(now + MINUTE / 2);
        w.tries += 1;
        w.fired = false;
        w.why = why.into();
    }
    w.clone()
}

fn due(map: &mut Waits, now: i64) -> Vec<String> {
    map.iter_mut().filter(|(_, w)| !w.fired && w.until <= now).map(|(id, w)| { w.fired = true; id.clone() }).collect()
}

/// This goal waits: until then, or (none) a little longer after each try.
pub fn hold(goal: &str, why: &str, until: Option<i64>) -> Wait {
    put(&mut waits().lock().unwrap(), goal, why, until, now_ts())
}

pub fn holding(goal: &str) -> bool {
    waits().lock().unwrap().get(goal).is_some_and(|w| !w.fired)
}

/// The wait itself, until a turn works.
pub fn current(goal: &str) -> Option<Wait> {
    waits().lock().unwrap().get(goal).cloned()
}

/// What this goal waits for, or last did.
pub fn why(goal: &str) -> Option<String> {
    waits().lock().unwrap().get(goal).map(|w| w.why.clone())
}

/// Try at once: the user asked, or the next try is due.
pub fn try_now(goal: &str) {
    if let Some(w) = waits().lock().unwrap().get_mut(goal) {
        w.fired = true;
    }
}

pub fn told(goal: &str, card: String) {
    if let Some(w) = waits().lock().unwrap().get_mut(goal) {
        w.card = Some(card);
    }
}

/// A turn worked: the wait is over.
pub fn over(goal: &str) -> Option<Wait> {
    waits().lock().unwrap().remove(goal)
}

fn wakes() -> &'static Mutex<HashMap<String, i64>> {
    static MAP: OnceLock<Mutex<HashMap<String, i64>>> = OnceLock::new();
    MAP.get_or_init(Default::default)
}

/// Look at this goal again then. It goes on with what it is doing meanwhile, check-ins too.
pub fn wake(goal: &str, at: i64) {
    wakes().lock().unwrap().insert(goal.into(), at);
}

/// The goals whose next try is due, or that asked to be looked at now.
pub fn due_now() -> Vec<String> {
    let now = now_ts();
    let mut ids = due(&mut waits().lock().unwrap(), now);
    wakes().lock().unwrap().retain(|id, at| {
        let later = *at > now;
        if !later {
            ids.push(id.clone());
        }
        later
    });
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_says_whether_waiting_helps() {
        let e = |m: &str| read(m, None, 0);
        assert!(matches!(e("provider error: chat/completions 503 Service Unavailable: {}"), Trouble::Outage(w) if w.contains("isn't answering")));
        assert!(matches!(e("http error: error sending request for url"), Trouble::Outage(_)));
        assert!(matches!(e("provider error: chat/completions 429 Too Many Requests: slow down"), Trouble::Outage(w) if w.contains("turning requests away")));
        assert_eq!(e("provider error: chat/completions 429 Too Many Requests: You've reached your usage limit. It resets soon."), Trouble::Limit(31 * MINUTE));
        // A stated wait is used; a clock time is read in this computer's zone, so only a length is checked here.
        assert_eq!(e("provider error: chat/completions 429 Too Many Requests: usage limit, try again in 2h"), Trouble::Limit(121 * MINUTE));
        let plan = serde_json::json!({ "status": "rejected", "seenAt": 0, "resetsAt": 7200 });
        assert_eq!(read("the CLI stopped", Some(&plan), 0), Trouble::Limit(7_260_000));
        assert_eq!(e("provider error: chat/completions 401 Unauthorized: bad key"), Trouble::Blocked);
        assert_eq!(e("not found: zone z1"), Trouble::Blocked);
        assert_eq!(e("provider error: chat/completions 400 Bad Request: maximum context length"), Trouble::Own);
        assert_eq!(e("provider error: The model returned an empty response"), Trouble::Own);
    }

    #[test]
    fn a_wait_grows_and_two_workers_that_fail_together_count_once() {
        let mut m = Waits::new();
        let a = put(&mut m, "g", "x", None, 0);
        assert_eq!((a.until, put(&mut m, "g", "x", None, 1000)), (2 * MINUTE, a.clone()));
        let mut now = 0;
        for want in [5, 10, 15, 15] {
            assert!(due(&mut m, now).is_empty());
            now = m["g"].until;
            assert_eq!(due(&mut m, now), ["g"]);
            assert!(due(&mut m, now).is_empty(), "set off once");
            assert_eq!(put(&mut m, "g", "x", None, now).until, now + want * MINUTE);
        }
        assert_eq!(m["g"].since, 0);
        assert!(m["g"].until - m["g"].since > WORTH_TELLING);
    }

    #[test]
    fn a_goal_is_looked_at_again_once() {
        wake("wake-test", 0);
        assert!(due_now().contains(&"wake-test".to_string()));
        assert!(!due_now().contains(&"wake-test".to_string()));
    }

    #[test]
    fn a_disk_that_refuses_is_known() {
        assert!(cannot_write("error: insufficient permission for adding an object to repository database .git/objects"));
        assert!(cannot_write("fatal: write error: No space left on device"));
        assert!(!cannot_write("CONFLICT (content): Merge conflict in a.txt"));
    }
}
