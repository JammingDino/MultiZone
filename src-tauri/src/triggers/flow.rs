//! How an automation's steps follow each other (docs/TRIGGERS.md, "Two ways"), and what of a run can start next. Pure.
//!
//! Step 0 is what set it off, step 1 the automation's own run (none when its prompt is empty), `steps[0]` step 2.
//! A step without `after` follows the one before it, so an automation from before this is one line, as it was.
//! `after: [{step, answer?}]` names what it follows (earlier steps only, so nothing can go round); more than one: the
//! paths meet there. A `split` step answers its `if` with yes or no, and each step after it says which it follows.
//!
//! What a step waits for: everything it follows has ended. It runs when at least one of those came through; a path the
//! run didn't take gives nothing and is not waited for. A step that failed, was stopped or turned down ends its path:
//! what follows it doesn't run, the other paths go on.

use serde_json::{json, Value};

pub struct Link {
    pub step: usize,
    pub answer: Option<bool>,
}

/// What step `n` follows.
pub fn after(steps: &[Value], n: usize) -> Vec<Link> {
    match n.checked_sub(2).and_then(|i| steps.get(i)).map(|s| &s["after"]) {
        Some(Value::Array(a)) => a.iter().filter_map(|l| Some(Link { step: l["step"].as_u64()? as usize, answer: l["answer"].as_str().map(|a| a == "yes") })).collect(),
        _ => vec![Link { step: n - 1, answer: None }],
    }
}

/// The lasting name of step `n`: arrows on a board, places and run history hold on to it while numbers move.
pub fn id_of(steps: &[Value], n: usize) -> String {
    if n == 1 && steps.iter().any(|s| s["id"] == "s1") {
        return "s0".into(); // it has no run of its own: the step that was is one of the steps now, under its old id
    }
    n.checked_sub(2).and_then(|i| steps.get(i)).and_then(|s| s["id"].as_str()).map_or_else(|| format!("s{n}"), String::from)
}

/// What step `n` was named, if it was.
pub fn name_of(run_name: Option<&str>, steps: &[Value], n: usize) -> Option<String> {
    let name = if n == 1 { run_name } else { n.checked_sub(2).and_then(|i| steps.get(i)).and_then(|s| s["name"].as_str()) };
    name.map(str::trim).filter(|t| !t.is_empty()).map(String::from)
}

/// Step `n` in a sentence: its name, else its number.
pub fn called(run_name: Option<&str>, steps: &[Value], n: usize) -> String {
    name_of(run_name, steps, n).map_or_else(|| format!("step {n}"), |t| format!("\"{t}\""))
}

/// The number of the step with the lasting name `id`.
pub fn number_of(steps: &[Value], id: &str) -> Option<usize> {
    (1..=steps.len() + 1).find(|n| id_of(steps, *n) == id)
}

fn is(e: &Value, any: &[&str]) -> bool {
    e["status"].as_str().is_some_and(|s| any.contains(&s))
}
pub fn working(e: &Value) -> bool {
    is(e, &["running", "retrying"])
}
/// Its turn waits for the user's answer to a question (`restart::Asks`): a step at work, unlike one that is [`asking`].
pub fn asks(e: &Value) -> bool {
    working(e) && e["asks"] == true
}
pub fn asking(e: &Value) -> bool {
    is(e, &["waiting", "cut_off"])
}
fn later(e: &Value) -> bool {
    is(e, &["later"])
}
fn ended_badly(e: &Value) -> bool {
    is(e, &["failed", "stopped", "rejected"])
}
fn off(e: &Value) -> bool {
    is(e, &["off"])
}

/// Did the run come through from `l.step` this way?
fn live(log: &[Value], l: &Link) -> bool {
    if l.step == 0 {
        return true;
    }
    let e = &log[l.step - 1];
    !off(e) && l.answer.map_or(true, |yes| e["condition"]["result"] == yes)
}

/// The log of a run, an entry for every step: those it never came to are `later`. The entries keep what they had.
pub fn full_log(steps: &[Value], own_run: bool, mut log: Vec<Value>) -> Vec<Value> {
    log.truncate(steps.len() + 1);
    for n in log.len() + 1..=steps.len() + 1 {
        let mut e = json!({ "type": if n == 1 { "run" } else { steps[n - 2]["type"].as_str().unwrap_or("run") }, "status": "later" });
        if let Some(id) = n.checked_sub(2).and_then(|i| steps[i]["id"].as_str()) {
            e["id"] = json!(id);
        }
        log.push(e);
    }
    if !own_run && later(&log[0]) {
        log[0]["status"] = json!("none");
    }
    log
}

/// Never come to, and nothing kept on it (what you had said yes to before a retry).
fn blank(e: &Value) -> bool {
    is(e, &["later", "none"]) && e.as_object().is_some_and(|o| o.keys().all(|k| matches!(&k[..], "type" | "status" | "id")))
}

/// As it is stored: without the steps at the end that it never came to.
pub fn stored(log: &[Value]) -> Vec<Value> {
    let n = log.iter().rposition(|e| !later(e) || !blank(e)).map_or(0, |i| i + 1);
    log[..n].to_vec()
}

/// The log of a run fitted to steps that were changed since: each entry goes with its step.
pub fn refit(was: &[Value], now: &[Value], own_run: bool, log: &[Value]) -> Vec<Value> {
    let mut out = full_log(now, own_run, vec![]);
    for (i, e) in log.iter().enumerate().filter(|(_, e)| !blank(e)) {
        let id = e["id"].as_str().map_or_else(|| id_of(was, i + 1), String::from);
        if let Some(n) = number_of(now, &id) {
            out[n - 1] = e.clone();
        }
    }
    out
}

/// Can what a run did not be told to its steps any more? Steps without ids (from the list in Settings) are known by their
/// number only: once one the run got to isn't what it was, a step may have been taken out or put in before it.
pub fn lost_track(was: &[Value], now: &[Value], log: &[Value]) -> bool {
    now.iter().all(|s| s["id"].is_null()) && log.iter().enumerate().skip(1).any(|(i, e)| !blank(e) && now.get(i - 1) != was.get(i - 1))
}

/// What can start now, as step numbers, after marking in `log` what the run went past.
pub fn ready(steps: &[Value], log: &mut [Value]) -> Vec<usize> {
    let mut out = vec![];
    for n in 1..=steps.len() + 1 {
        if !later(&log[n - 1]) {
            continue;
        }
        let links = after(steps, n);
        let over = |l: &Link| l.step == 0 || { let e = &log[l.step - 1]; !later(e) && !working(e) && !asking(e) && !ended_badly(e) };
        if links.is_empty() || !links.iter().all(over) {
            continue;
        }
        if links.iter().any(|l| live(log, l)) {
            out.push(n);
        } else {
            log[n - 1]["status"] = json!("off");
        }
    }
    out
}

/// How a run with nothing left to start stands.
pub fn status(log: &[Value]) -> &'static str {
    let any = |s: &[&str]| log.iter().any(|e| is(e, s));
    if log.iter().any(asking) {
        "waiting"
    } else if log.iter().any(working) {
        "running"
    } else if any(&["failed"]) {
        "failed"
    } else if any(&["stopped"]) {
        "stopped"
    } else if any(&["rejected"]) {
        "rejected"
    } else {
        "done"
    }
}

/// How many steps the run has behind it.
pub fn behind(log: &[Value]) -> usize {
    log.iter().filter(|e| !later(e) && !working(e) && !asking(e) && !is(e, &["rejected"])).count()
}

/// Everything step `n` comes after, near or far.
pub fn before(steps: &[Value], n: usize) -> Vec<usize> {
    let (mut out, mut todo) = (vec![], vec![n]);
    while let Some(n) = todo.pop().filter(|n| *n > 0) {
        for l in after(steps, n) {
            if !out.contains(&l.step) {
                out.push(l.step);
                todo.push(l.step);
            }
        }
    }
    out
}

/// What step `n` is handed: the last answer on each path that came to it, one after the other. A step that was skipped,
/// only asked, or split the way passes on what it was given; before the first answer that is what set it off.
pub fn previous(steps: &[Value], log: &[Value], event: &Value, n: usize) -> String {
    fn walk(steps: &[Value], log: &[Value], n: usize, out: &mut Vec<usize>) {
        for l in after(steps, n).iter().filter(|l| live(log, l)) {
            if l.step > 0 && !(log[l.step - 1]["status"] == "done" && log[l.step - 1]["type"] != "split") {
                walk(steps, log, l.step, out);
            } else if !out.contains(&l.step) {
                out.push(l.step);
            }
        }
    }
    let mut from = vec![];
    if n > 1 {
        walk(steps, log, n, &mut from);
    }
    from.iter().map(|s| if *s == 0 { event_text(event) } else { log[s - 1]["output"].as_str().unwrap_or("").to_string() }).collect::<Vec<_>>().join("\n\n")
}

/// What set it off, as text to look in: its fields one under the other.
pub fn event_text(event: &Value) -> String {
    let words = |v: &Value| v.as_str().map_or_else(|| v.to_string(), String::from);
    event.as_object().map_or_else(String::new, |o| o.iter().filter(|(k, v)| *k != "trigger" && !v.is_null()).map(|(_, v)| words(v)).collect::<Vec<_>>().join("\n"))
}

/// Give every step a lasting id once one has one, so numbers can move without anything losing its step. `was`: the steps
/// as they were: once they have ids, a new one gets one that no step had, also not one taken out longer ago.
pub fn with_ids(mut steps: Vec<Value>, was: &[Value]) -> Vec<Value> {
    if steps.iter().all(|s| s["id"].is_null()) {
        return steps;
    }
    let had = was.iter().any(|s| !s["id"].is_null());
    for i in 0..steps.len() {
        if steps[i]["id"].is_null() && had {
            steps[i]["id"] = json!(crate::commands::new_id());
        } else if steps[i]["id"].is_null() {
            let taken = |id: &str| id == "s1" || steps.iter().any(|s| s["id"] == id);
            let id = std::iter::once(format!("s{}", i + 2)).chain((1..).map(|k| format!("s{}-{k}", i + 2))).find(|id| !taken(id)).unwrap_or_default();
            steps[i]["id"] = json!(id);
        }
    }
    steps
}

/// How the steps are joined: only to earlier ones, a split's by its answer.
pub fn check_links(steps: &[Value]) -> Result<(), String> {
    let mut ids = vec![];
    for (i, s) in steps.iter().enumerate() {
        let n = i + 2;
        if !s["name"].is_null() && !s["name"].as_str().is_some_and(|t| t.chars().count() <= 80) {
            return Err(format!("Step {n}'s name is text, at most 80 characters."));
        }
        if !s["id"].is_null() {
            let id = s["id"].as_str().filter(|t| !t.is_empty() && *t != "s0" && *t != "on" && t.len() <= 40 && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).ok_or_else(|| format!("Step {n}'s id is letters, numbers, - and _, at most 40."))?;
            if ids.iter().any(|x: &String| x == id) {
                return Err(format!("Two steps are called \"{id}\"; each step's id is its own."));
            }
            ids.push(id.to_string());
        }
        if !s["after"].is_null() {
            let Some(a) = s["after"].as_array() else { return Err(format!("Step {n}'s after is a list, like [{{\"step\": 1}}].")) };
            for l in a {
                let from = l["step"].as_u64().map(|f| f as usize).ok_or_else(|| format!("Step {n}'s after names steps by number, like [{{\"step\": 1}}]."))?;
                if from >= n {
                    return Err(format!("Step {n} can only come after an earlier step, so a run never goes round (it names step {from})."));
                }
                if !(l["answer"].is_null() || l["answer"] == "yes" || l["answer"] == "no") {
                    return Err(format!("Step {n}'s after has an answer that isn't yes or no."));
                }
                if a.iter().filter(|o| o["step"] == l["step"] && o["answer"] == l["answer"]).count() > 1 {
                    return Err(format!("Step {n} names step {from} twice in after."));
                }
            }
        }
        for l in after(steps, n) {
            let splits = l.step >= 2 && steps[l.step - 2]["type"] == "split";
            if splits && l.answer.is_none() {
                return Err(format!("Step {n} comes after a split: say which answer it follows, like \"after\": [{{\"step\": {}, \"answer\": \"yes\"}}].", l.step));
            }
            if !splits && l.answer.is_some() {
                return Err(format!("Step {n} follows an answer of step {}, which isn't a split.", l.step));
            }
        }
    }
    Ok(())
}

/// What is still missing before these steps can run, in plain words. None: they can.
pub fn missing(prompt: &str, steps: &[Value]) -> Option<String> {
    if !prompt.trim().is_empty() && steps.iter().any(|s| s["id"] == "s1") {
        return Some("The id s1 is the automation's own run's, the one its prompt says; give that step another.".into());
    }
    let empty = |v: &Value| v.as_str().map_or(true, |t| t.trim().is_empty());
    let named = |i: usize| steps[i]["name"].as_str().filter(|t| !t.trim().is_empty()).map_or_else(|| format!("Step {}", i + 2), |t| format!("\"{t}\""));
    for (i, s) in steps.iter().enumerate() {
        if after(steps, i + 2).is_empty() {
            return Some(format!("{} isn't connected to anything.", named(i)));
        }
        if s["type"] == "run" && empty(&s["prompt"]) {
            return Some(format!("{} has nothing to do yet: a run step needs a prompt.", named(i)));
        }
        let c = &s["if"];
        if s["type"] == "split" && c.is_null() || !c.is_null() && empty(&c[if c["type"] == "model" { "question" } else { "text" }]) {
            return Some(format!("{} has nothing to check for yet.", named(i)));
        }
    }
    (prompt.trim().is_empty() && !steps.iter().any(|s| s["type"] == "run")).then(|| "A trigger needs a prompt: what the zone should do when it fires.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(after: Value) -> Value {
        json!({ "type": "run", "prompt": "p", "after": after })
    }
    /// 1, then a split: yes to 3, no to 4, both into 5.
    fn diamond() -> Vec<Value> {
        vec![
            json!({ "type": "split", "if": { "type": "contains", "text": "bug" } }),
            run(json!([{ "step": 2, "answer": "yes" }])),
            run(json!([{ "step": 2, "answer": "no" }])),
            run(json!([{ "step": 3 }, { "step": 4 }])),
        ]
    }
    fn done(out: &str) -> Value {
        json!({ "type": "run", "status": "done", "output": out })
    }
    fn split(yes: bool) -> Value {
        json!({ "type": "split", "status": "done", "condition": { "result": yes }, "output": if yes { "yes" } else { "no" } })
    }

    #[test]
    fn a_line_without_after_goes_one_by_one() {
        let steps = vec![json!({ "type": "approval" }), json!({ "type": "run", "prompt": "p" })];
        let mut log = full_log(&steps, true, vec![]);
        assert_eq!(ready(&steps, &mut log), [1]);
        assert!(stored(&log).is_empty());
        log[0] = done("a");
        assert_eq!(ready(&steps, &mut log), [2]);
        log[1]["status"] = json!("waiting");
        assert!(ready(&steps, &mut log).is_empty());
        assert_eq!((status(&log), behind(&log)), ("waiting", 1));
        log[1]["status"] = json!("approved");
        assert_eq!(ready(&steps, &mut log), [3]);
        assert_eq!(previous(&steps, &log, &json!({}), 3), "a", "an approval passes on what it was given");
        log[1]["status"] = json!("rejected");
        assert!(ready(&steps, &mut log).is_empty());
        assert_eq!((status(&log), stored(&log).len()), ("rejected", 2));
    }

    #[test]
    fn a_split_goes_one_way_and_the_join_does_not_wait_for_the_other() {
        let steps = diamond();
        let mut log = full_log(&steps, true, vec![done("a bug"), split(true)]);
        assert_eq!(ready(&steps, &mut log), [3]);
        assert_eq!(log[3]["status"], "off");
        log[2] = done("cause");
        assert_eq!(ready(&steps, &mut log), [5]);
        assert_eq!(previous(&steps, &log, &json!({}), 5), "cause", "the way not taken gives nothing");
        assert_eq!(previous(&steps, &log, &json!({}), 3), "a bug", "a split passes on what it was given");
        log[4] = done("x");
        assert!(ready(&steps, &mut log).is_empty());
        assert_eq!(status(&log), "done");
    }

    #[test]
    fn two_at_once_meet_when_both_are_over() {
        let steps = vec![run(json!([{ "step": 1 }])), run(json!([{ "step": 1 }])), run(json!([{ "step": 2 }, { "step": 3 }]))];
        let mut log = full_log(&steps, true, vec![done("a")]);
        assert_eq!(ready(&steps, &mut log), [2, 3]);
        log[1] = done("b");
        log[2]["status"] = json!("running");
        assert!(ready(&steps, &mut log).is_empty(), "waits for the other");
        log[2]["status"] = json!("skipped");
        assert_eq!(ready(&steps, &mut log), [4]);
        assert_eq!(previous(&steps, &log, &json!({}), 4), "b\n\na", "the skipped one hands on what it was given");
        log[2]["status"] = json!("failed");
        assert!(ready(&steps, &mut log).is_empty(), "a path that failed holds the join back");
        assert_eq!(status(&log), "failed");
        log[1]["status"] = json!("waiting");
        assert_eq!(status(&log), "waiting", "the other path still asks");
    }

    #[test]
    fn a_whole_side_that_is_not_taken_is_passed_over() {
        let mut steps = diamond();
        steps.push(run(json!([{ "step": 4 }])));
        let mut log = full_log(&steps, true, vec![done("a"), split(true), done("c")]);
        assert_eq!(ready(&steps, &mut log), [5]);
        assert_eq!((log[3]["status"].as_str(), log[5]["status"].as_str()), (Some("off"), Some("off")));
    }

    #[test]
    fn without_an_own_run_the_steps_get_what_set_it_off() {
        let steps = vec![json!({ "type": "split", "if": { "type": "contains", "text": "x" }, "after": [{ "step": 0 }] })];
        let mut log = full_log(&steps, false, vec![]);
        assert_eq!((ready(&steps, &mut log), log[0]["status"].as_str()), (vec![2], Some("none")));
        assert_eq!(previous(&steps, &log, &json!({ "trigger": "T", "subject": "Hi", "n": 2 }), 2), "2\nHi".to_string());
    }

    #[test]
    fn links_are_checked_and_never_go_round() {
        assert!(check_links(&diamond()).is_ok());
        let e = |s: &[Value]| check_links(s).unwrap_err();
        assert!(e(&[run(json!([{ "step": 2 }]))]).contains("never goes round"));
        assert!(e(&[run(json!([{ "step": 3 }])), run(json!([{ "step": 2 }]))]).contains("never goes round"));
        assert!(e(&[diamond()[0].clone(), json!({ "type": "run", "prompt": "p" })]).contains("which answer"));
        assert!(e(&[run(json!([{ "step": 1, "answer": "yes" }]))]).contains("isn't a split"));
        assert!(e(&[run(json!([{ "step": 1 }, { "step": 1 }]))]).contains("twice"));
        assert!(e(&[json!({ "type": "approval", "id": "on" })]).contains("id is letters"));
        assert_eq!(missing("p", &[run(json!([]))]).unwrap(), "Step 2 isn't connected to anything.");
        assert_eq!(missing("", &[json!({ "type": "approval" })]).unwrap(), "A trigger needs a prompt: what the zone should do when it fires.");
        assert!(missing("", &[run(json!([{ "step": 0 }]))]).is_none(), "its steps are what it does");
        assert!(missing("p", &[json!({ "type": "run", "name": "Look", "prompt": " " })]).unwrap().starts_with("\"Look\" has nothing to do"));
    }

    #[test]
    fn a_run_finds_its_steps_again_after_they_were_changed() {
        let was = vec![json!({ "type": "run", "prompt": "q" })];
        let now = with_ids(vec![json!({ "type": "run", "prompt": "new", "id": "k1" }), json!({ "type": "run", "prompt": "q", "id": "s2" })], &was);
        let log = refit(&was, &now, true, &[done("a"), done("b")]);
        assert_eq!((log[0]["output"].as_str(), log[1]["status"].as_str(), log[2]["output"].as_str()), (Some("a"), Some("later"), Some("b")));
        let ids = with_ids(vec![json!({ "type": "approval" }), json!({ "type": "approval", "id": "s2" })], &[]);
        assert_eq!((ids[0]["id"].as_str(), number_of(&ids, "s2")), (Some("s2-1"), Some(3)));
        assert!(with_ids(vec![json!({ "type": "approval" })], &[])[0].get("id").is_none(), "an older one stays as it was");
        // Step 3 was taken out and another put at the end: it is a new one, not the one that ran.
        let was = [json!({ "type": "run", "id": "s2" }), json!({ "type": "run", "id": "s3" })];
        let cut = with_ids(vec![was[0].clone()], &was);
        let id = with_ids(vec![was[0].clone(), json!({ "type": "run" })], &cut)[1]["id"].clone();
        assert!(id != "s3" && check_links(&[was[0].clone(), json!({ "type": "run", "id": id })]).is_ok(), "also two saves later: {id}");
    }
}
