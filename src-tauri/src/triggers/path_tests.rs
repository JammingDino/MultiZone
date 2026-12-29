//! A run on two paths, against a real database, without the zones: what starts, what waits, what a close leaves.
use super::*;

async fn db() -> SqlitePool {
    std::env::set_var("MULTIZONE_SECRETS", "db");
    let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
    crate::db::MIGRATOR.run(&db).await.unwrap();
    db
}
/// 1 → 2 (asks) and 3 (asks) at once → 4 when both are over.
async fn two_paths(db: &SqlitePool, carry_on: bool) -> Trigger {
    let ask = |after: Value| json!({ "type": "run", "prompt": "p", "ask": "Send it?", "after": after });
    let steps = vec![ask(json!([{ "step": 1 }])), ask(json!([{ "step": 1 }])), json!({ "type": "run", "name": "Both", "prompt": "{{previous}}", "after": [{ "step": 2 }, { "step": 3 }] })];
    upsert(db, TriggerInput { kind: "webhook".into(), prompt: "p".into(), carry_on: Some(carry_on), steps: Some(steps), ..Default::default() }).await.unwrap()
}
async fn fire_at(db: &SqlitePool, t: &str, source: &str) -> String {
    let row = get_row(db, t).await.unwrap().unwrap();
    let id = crate::commands::new_id();
    sqlx::query("INSERT INTO trigger_runs (id, trigger_id, fired_at, source, event, status, flow) VALUES (?1, ?2, 1, ?3, '{}', 'running', ?4)").bind(&id).bind(t).bind(source).bind(row.flow()).execute(db).await.unwrap();
    id
}
/// Entry `at` as it is given, whatever it was.
async fn lay(db: &SqlitePool, run: &str, at: usize, e: &Value) -> AppResult<()> {
    sqlx::query("UPDATE trigger_runs SET steps_log = json_set(steps_log, ?1, json(?2)) WHERE id = ?3").bind(format!("$[{at}]")).bind(e.to_string()).bind(run).execute(db).await?;
    Ok(())
}
async fn set(db: &SqlitePool, run: &str, at: usize, status: &str, out: &str) {
    let mut e = run_row(db, run).await.unwrap().log()[at].clone();
    e["status"] = json!(status);
    e["output"] = json!(out);
    lay(db, run, at, &e).await.unwrap();
}
async fn stands(db: &SqlitePool, run: &str) -> (String, Vec<String>) {
    let r = run_row(db, run).await.unwrap();
    (r.status.clone(), r.log().iter().map(|e| e["status"].as_str().unwrap_or("").to_string()).collect())
}
fn words(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[tokio::test]
async fn an_automation_from_before_paths_runs_as_it_did() {
    std::env::set_var("MULTIZONE_SECRETS", "db");
    let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
    let m = &crate::db::MIGRATOR;
    let before = sqlx::migrate::Migrator { migrations: m.migrations.iter().filter(|x| x.version < 430).cloned().collect::<Vec<_>>().into(), ..sqlx::migrate::Migrator::DEFAULT };
    before.run(&db).await.unwrap();
    let steps = json!([{ "type": "approval", "message": "Carry on?" }, { "type": "run", "prompt": "Then {{steps.1}}", "if": { "type": "contains", "text": "x", "step": 1 } }]);
    sqlx::query("INSERT INTO triggers (id, name, kind, prompt, config, steps, enabled, created_at, updated_at) VALUES ('t', 'Old', 'webhook', 'p', '{}', ?1, 1, 1, 1)").bind(steps.to_string()).execute(&db).await.unwrap();
    // One waiting on its approval, one that failed, from the old app.
    let log = json!([{ "type": "run", "status": "done", "output": "x" }, { "type": "approval", "status": "waiting", "message": "Carry on?" }]);
    sqlx::query("INSERT INTO trigger_runs (id, trigger_id, fired_at, source, event, status, step, output, steps_log) VALUES ('w', 't', 1, 's', '{}', 'waiting', 1, 'x', ?1)").bind(log.to_string()).execute(&db).await.unwrap();
    let log = json!([{ "type": "run", "status": "done", "output": "x" }, { "type": "approval", "status": "approved" }, { "type": "run", "status": "failed", "error": "no" }]);
    sqlx::query("INSERT INTO trigger_runs (id, trigger_id, fired_at, source, event, status, step, output, error, steps_log) VALUES ('f', 't', 1, 's', '{}', 'failed', 2, 'x', 'no', ?1)").bind(log.to_string()).execute(&db).await.unwrap();
    m.run(&db).await.unwrap();
    m.run(&db).await.unwrap();

    let t = get(&db, "t").await.unwrap().unwrap();
    assert!(t.enabled && t.missing.is_none() && t.run_name.is_none());
    assert_eq!(json!(t.steps), steps, "saved as it was, nothing added");
    // The waiting one goes on when it is answered, to the step after it.
    let (_, at, status, _) = take_answer(&db, "w", true, None, false, None).await.unwrap();
    assert_eq!((at, status), (1, "approved"));
    assert_eq!(claim(&db, "w", false).await.unwrap().1, [2]);
    assert_eq!(stands(&db, "w").await, ("running".into(), words(&["done", "approved", "running"])));
    // Retry starts the failed step again, and only that.
    begin_again(&db, "f").await.unwrap();
    assert_eq!(claim(&db, "f", false).await.unwrap().1, [2]);
    // A new run of it goes one by one, and saving it again as the old list sends it changes nothing.
    let run = fire_at(&db, "t", "s").await;
    assert_eq!(claim(&db, &run, false).await.unwrap().1, [0]);
    assert!(claim(&db, &run, false).await.unwrap().1.is_empty(), "nothing starts twice");
    set(&db, &run, 0, "done", "x").await;
    assert_eq!(claim(&db, &run, false).await.unwrap().1, [1]);
}

#[tokio::test]
async fn two_paths_go_at_once_ask_at_once_and_meet() {
    let db = db().await;
    let t = two_paths(&db, false).await;
    assert_eq!(t.steps.iter().map(|s| s["id"].as_str()).collect::<Vec<_>>(), [None; 3], "no ids until one has one");
    let run = fire_at(&db, &t.id, "s").await;
    assert_eq!(claim(&db, &run, false).await.unwrap().1, [0]);
    set(&db, &run, 0, "done", "a").await;
    let (a, b) = tokio::join!(claim(&db, &run, false), claim(&db, &run, false));
    let mut both = [a.unwrap().1, b.unwrap().1].concat();
    both.sort();
    assert_eq!(both, [1, 2], "each path starts once, whoever comes first");
    set(&db, &run, 1, "waiting", "").await;
    set(&db, &run, 2, "waiting", "").await;
    claim(&db, &run, false).await.unwrap();
    assert_eq!(stands(&db, &run).await.0, "waiting");
    // Two questions at once: an answer says which.
    assert!(take_answer(&db, &run, true, None, false, None).await.unwrap_err().to_string().contains("which one"));
    assert_eq!(take_answer(&db, &run, true, None, false, Some(3)).await.unwrap().2, "running");
    assert_eq!(stands(&db, &run).await, ("waiting".into(), words(&["done", "waiting", "running"])));
    assert!(take_answer(&db, &run, true, None, false, Some(3)).await.is_err(), "answered once");
    // Turned down: that path ends, the other finishes, what follows both doesn't run.
    assert_eq!(take_answer(&db, &run, false, None, false, None).await.unwrap().2, "rejected");
    assert!(claim(&db, &run, false).await.unwrap().1.is_empty());
    assert_eq!(stands(&db, &run).await.0, "running");
    set(&db, &run, 2, "done", "c").await;
    assert!(claim(&db, &run, false).await.unwrap().1.is_empty());
    assert_eq!(stands(&db, &run).await, ("rejected".into(), words(&["done", "rejected", "done"])));

    // Both done: the step after them starts once, with both answers.
    let run = fire_at(&db, &t.id, "s").await;
    claim(&db, &run, false).await.unwrap();
    set(&db, &run, 0, "done", "a").await;
    claim(&db, &run, false).await.unwrap();
    set(&db, &run, 1, "done", "b").await;
    assert!(claim(&db, &run, false).await.unwrap().1.is_empty(), "it waits for the other");
    set(&db, &run, 2, "done", "c").await;
    assert_eq!(claim(&db, &run, false).await.unwrap().1, [3]);
    let r = run_row(&db, &run).await.unwrap();
    let steps = get_row(&db, &t.id).await.unwrap().unwrap().steps();
    assert_eq!(flow::previous(&steps, &r.log(), &json!({}), 4), "b\n\nc");
}

#[tokio::test]
async fn a_failed_path_is_retried_alone_and_the_cap_holds_both() {
    let db = db().await;
    let t = two_paths(&db, false).await;
    let run = fire_at(&db, &t.id, "s").await;
    claim(&db, &run, false).await.unwrap();
    set(&db, &run, 0, "done", "a").await;
    // The cap was reached with step 1: neither path starts.
    assert!(claim(&db, &run, true).await.unwrap().1.is_empty());
    let r = run_row(&db, &run).await.unwrap();
    assert_eq!((r.status.as_str(), r.error.as_deref()), ("failed", Some(AT_CAP)));
    begin_again(&db, &run).await.unwrap();
    assert_eq!(claim(&db, &run, false).await.unwrap().1, [1, 2]);
    let mut said = run_row(&db, &run).await.unwrap().log()[1].clone();
    for (k, v) in [("status", json!("failed")), ("message", json!("Send it?")), ("answeredAt", json!(5))] {
        said[k] = v;
    }
    lay(&db, &run, 1, &said).await.unwrap();
    set(&db, &run, 2, "done", "c").await;
    claim(&db, &run, false).await.unwrap();
    assert_eq!(stands(&db, &run).await, ("failed".into(), words(&["done", "failed", "done"])));
    begin_again(&db, &run).await.unwrap();
    assert!(begin_again(&db, &run).await.is_err(), "once");
    assert_eq!(claim(&db, &run, false).await.unwrap().1, [1], "only the path that failed");
    assert_eq!(run_row(&db, &run).await.unwrap().log()[1]["answeredAt"], 5, "you said yes to it: it isn't asked again");
}

/// One that was skipped (over its cap an hour, or its file may have been the automation's own) is run by hand: from the start.
#[tokio::test]
async fn a_skipped_run_of_a_drawn_automation_starts_from_the_start() {
    let db = db().await;
    let t = two_paths(&db, false).await;
    let row = get_row(&db, &t.id).await.unwrap().unwrap();
    let (ids, start) = record(&db, &row, vec![], vec![(("a file".into(), json!({})), "Skipped: over its cap.".into())], Mark::None, false, false).await.unwrap();
    assert!(start.is_empty());
    begin_again(&db, &ids[0]).await.unwrap();
    assert_eq!(claim(&db, &ids[0], false).await.unwrap().1, [0]);
    set(&db, &ids[0], 0, "done", "a").await;
    assert_eq!(claim(&db, &ids[0], false).await.unwrap().1, [1, 2], "then both paths");
}

#[tokio::test]
async fn closing_mid_run_ends_what_worked_and_leaves_the_question() {
    let db = db().await;
    let t = two_paths(&db, false).await;
    let run = fire_at(&db, &t.id, "s").await;
    claim(&db, &run, false).await.unwrap();
    set(&db, &run, 0, "done", "a").await;
    claim(&db, &run, false).await.unwrap();
    set(&db, &run, 1, "waiting", "").await;
    claim(&db, &run, false).await.unwrap();
    let cut = cut_off(&db, i64::MAX).await.unwrap();
    assert_eq!(cut.len(), 1, "it asks on one path and worked on the other");
    close_cut_off(&db, &cut[0], false).await.unwrap();
    assert_eq!(stands(&db, &run).await, ("waiting".into(), words(&["done", "waiting", "failed"])));
    assert!(cut_off(&db, i64::MAX).await.unwrap().is_empty());
    // Answered later, it finishes that path and says the other failed.
    take_answer(&db, &run, true, None, false, None).await.unwrap();
    set(&db, &run, 1, "done", "b").await;
    claim(&db, &run, false).await.unwrap();
    assert_eq!(stands(&db, &run).await.0, "failed");
    // With "carry on" both open steps go on.
    let t = two_paths(&db, true).await;
    let run = fire_at(&db, &t.id, "s").await;
    claim(&db, &run, false).await.unwrap();
    set(&db, &run, 0, "done", "a").await;
    claim(&db, &run, false).await.unwrap();
    let p = restart::pick_up(&db, &run_row(&db, &run).await.unwrap()).await.unwrap();
    assert_eq!((p.on, p.asks), (vec![1, 2], false));
}

/// Closed while step 2 ran a command, then a step was put in before it: the answer is still about that command.
#[tokio::test]
async fn taking_a_cut_off_call_as_done_holds_when_the_automation_was_changed_meanwhile() {
    let db = db().await;
    let step = |id: &str| json!({ "type": "run", "id": id, "prompt": "p" });
    let steps = |v: Vec<Value>| TriggerInput { kind: "webhook".into(), prompt: "p".into(), carry_on: Some(true), steps: Some(v), ..Default::default() };
    let t = upsert(&db, steps(vec![step("pay")])).await.unwrap();
    let run = fire_at(&db, &t.id, "s").await;
    sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
    claim(&db, &run, false).await.unwrap();
    set(&db, &run, 0, "done", "a").await;
    claim(&db, &run, false).await.unwrap();
    lay(&db, &run, 1, &json!({ "type": "run", "id": "pay", "status": "cut_off", "canRepeat": true, "chatId": "c" })).await.unwrap();
    sqlx::query("UPDATE trigger_runs SET status = 'waiting' WHERE id = ?1").bind(&run).execute(&db).await.unwrap();
    upsert(&db, TriggerInput { id: Some(t.id.clone()), ..steps(vec![step("new"), step("pay")]) }).await.unwrap();

    let (_, at, status, chat) = take_answer(&db, &run, true, None, false, None).await.unwrap();
    assert_eq!((at, status, chat.as_deref()), (2, "running", Some("c")), "the command's own chat, wherever its step is now");
    // It goes on without that command; a new try from the prompt would run it again.
    let entry = &run_row(&db, &run).await.unwrap().log()[at];
    assert!(!tries_again(entry, Some("no"), 1, 3), "however many tries it has");
    let plain = json!({ "type": "run", "status": "running" });
    assert!(tries_again(&plain, Some("no"), 3, 3) && !tries_again(&plain, Some("no"), 4, 3) && !tries_again(&plain, Some(STOPPED), 1, 3) && !tries_again(&plain, None, 1, 3));
}

/// Steps as the list in Settings saves them, without ids: which is which is told by their number only.
#[tokio::test]
async fn a_step_put_in_or_taken_out_in_settings_makes_a_retry_skip_or_repeat_nothing() {
    let db = db().await;
    let step = |p: &str| json!({ "type": "run", "prompt": p });
    let steps = |v: Vec<Value>| TriggerInput { kind: "webhook".into(), prompt: "p".into(), steps: Some(v), ..Default::default() };
    // (steps when it is tried again, what those steps then are, how they stand)
    let (a, b, c) = (step("a"), step("b"), step("c"));
    for (now, runs, stand) in [
        (vec![b.clone(), c.clone()], vec![a.clone(), b.clone(), c.clone()], ["done", "done", "running"].as_slice()), // "a" was done; "b" is not
        (vec![step("new"), a.clone(), b.clone(), c.clone()], vec![a.clone(), b.clone(), c.clone()], &["done", "done", "running"]),
        (vec![a.clone(), step("b, put right"), c.clone()], vec![a.clone(), step("b, put right"), c.clone()], &["done", "done", "running"]), // the usual: what failed was mended
        (vec![a.clone(), c.clone()], vec![a.clone(), c.clone()], &["done", "done", "running"]),
    ] {
        let t = upsert(&db, steps(vec![a.clone(), b.clone(), c.clone()])).await.unwrap();
        let run = fire_at(&db, &t.id, "s").await;
        for (at, status) in [(0, "done"), (1, "done"), (2, "failed")] {
            claim(&db, &run, false).await.unwrap();
            set(&db, &run, at, status, "x").await;
        }
        claim(&db, &run, false).await.unwrap();
        upsert(&db, TriggerInput { id: Some(t.id.clone()), ..steps(now) }).await.unwrap();
        begin_again(&db, &run).await.unwrap();
        claim(&db, &run, false).await.unwrap();
        let r = run_row(&db, &run).await.unwrap();
        assert_eq!(get_row(&db, &t.id).await.unwrap().unwrap().as_of(&r).steps(), runs);
        assert_eq!(stands(&db, &run).await.1, words(stand));
    }
}

#[tokio::test]
async fn an_unfinished_automation_is_kept_switched_off_and_never_runs() {
    let db = db().await;
    let steps = vec![json!({ "type": "split", "id": "k1" }), json!({ "type": "run", "prompt": "p", "after": [] })];
    let mk = |unfinished| TriggerInput { kind: "webhook".into(), prompt: "p".into(), steps: Some(steps.clone()), enabled: Some(true), unfinished, ..Default::default() };
    assert!(upsert(&db, mk(false)).await.is_err());
    let t = upsert(&db, mk(true)).await.unwrap();
    assert!(!t.enabled && t.missing.is_some());
    assert_eq!(t.steps[1]["id"], "s3");
    assert!(set_enabled(&db, &t.id, true).await.unwrap_err().to_string().contains("Not yet"));
    // Its own run turned into one of the steps (it asks first now) keeps its id, and what it did in earlier runs.
    let own = vec![json!({ "type": "run", "id": "s1", "ask": "Go?", "prompt": "p" }), json!({ "type": "run", "id": "s2", "prompt": "q" })];
    let t = upsert(&db, TriggerInput { kind: "webhook".into(), steps: Some(own.clone()), ..Default::default() }).await.unwrap();
    let run = fire_at(&db, &t.id, "s").await;
    assert_eq!(claim(&db, &run, false).await.unwrap().1, [1]);
    assert_eq!(flow::refit(&[], &own, false, &[json!({ "type": "run", "status": "done", "output": "a" })])[1]["output"], "a");
    assert!(upsert(&db, TriggerInput { kind: "webhook".into(), prompt: "p".into(), steps: Some(own), ..Default::default() }).await.is_err(), "two of one id");
}

async fn chat(db: &SqlitePool, id: &str, parent: Option<&str>) {
    sqlx::query("INSERT INTO chats (id, title, parent_chat_id, created_at, updated_at) VALUES (?1, 't', ?2, 0, 0)").bind(id).bind(parent).execute(db).await.unwrap();
}
/// A run on step 1 in chat `id`, as `run_step` leaves it.
async fn run_in(db: &SqlitePool, t: &str, id: &str, source: &str) -> String {
    chat(db, id, None).await;
    let run = fire_at(db, t, source).await;
    claim(db, &run, false).await.unwrap();
    if source == ONCE {
        restart::ask_always(db, id).await.unwrap();
    }
    lay(db, &run, 0, &json!({ "type": "run", "status": "running", "chatId": id })).await.unwrap();
    run
}

/// However the run stands: at work, failed (a usage limit, whose "Continue" comes later), tried again, or deleted.
#[tokio::test]
async fn what_a_run_once_set_going_asks_before_what_has_an_effect_whatever_becomes_of_the_run() {
    let db = db().await;
    let t = two_paths(&db, false).await;
    let run = run_in(&db, &t.id, "once", ONCE).await;
    run_in(&db, &t.id, "hand", BY_HAND).await;
    for (id, parent) in [("helper", "once"), ("deeper", "helper"), ("other", "hand")] {
        chat(&db, id, Some(parent)).await;
    }
    let all = |db: SqlitePool| async move {
        for id in ["once", "helper", "deeper"] {
            assert!(restart::asks_first(&db, id).await, "{id}");
        }
        assert!(!restart::asks_first(&db, "hand").await && !restart::asks_first(&db, "other").await);
    };
    all(db.clone()).await;
    set(&db, &run, 0, "failed", "").await;
    claim(&db, &run, false).await.unwrap();
    assert_eq!(stands(&db, &run).await.0, "failed");
    all(db.clone()).await;
    begin_again(&db, &run).await.unwrap();
    assert!(!run_row(&db, &run).await.unwrap().steps_log.contains("once"), "a fresh try has a chat of its own");
    all(db.clone()).await;
    assert_eq!(delete(&db, &t.id).await.unwrap().unwrap(), ["hand"], "the chats still at work, to be stopped");
    assert_eq!(delete(&db, &t.id).await.unwrap(), None);
    all(db.clone()).await;
    // A message of yours doesn't change it: Run once made this chat.
    restart::begin_turn(&db, "once", &TurnOverride::default(), true).await.unwrap();
    all(db.clone()).await;
    // Deleting a chat unlinks its helpers, which may still be at work.
    sqlx::query("DELETE FROM chats WHERE id = 'once'").execute(&db).await.unwrap();
    all(db.clone()).await;
    db.close().await;
    assert!(restart::asks_first(&db, "hand").await, "not known: ask");
}

/// Carry on may be switched on while a step works: what it had begun is noted all the same, so it is asked about after a close.
#[tokio::test]
async fn a_steps_calls_are_noted_with_carry_on_off() {
    let db = db().await;
    let t = two_paths(&db, false).await;
    let run = run_row(&db, &run_in(&db, &t.id, "c", "webhook").await).await.unwrap();
    assert_eq!((t.carry_on, step_turn(&run).journal), (false, Some(run.id)));
}

#[tokio::test]
async fn a_list_where_only_some_steps_have_ids_is_refused_when_the_stored_have_none() {
    let db = db().await;
    let mk = |id: Option<String>, steps: Value| TriggerInput { id, kind: "webhook".into(), prompt: "p".into(), steps: Some(steps.as_array().unwrap().clone()), ..Default::default() };
    let (a, b, c) = (json!({ "type": "run", "prompt": "a" }), json!({ "type": "run", "prompt": "b" }), json!({ "type": "run", "prompt": "b", "id": "s2" }));
    let t = upsert(&db, mk(None, json!([a, b]))).await.unwrap();
    let e = upsert(&db, mk(Some(t.id.clone()), json!([c, a]))).await.unwrap_err();
    assert!(matches!(&e, AppError::Invalid(_)) && e.to_string().contains("Step 3 has no id"), "{e}");
    upsert(&db, mk(Some(t.id.clone()), json!([b]))).await.unwrap();
    upsert(&db, mk(Some(t.id), json!([c]))).await.unwrap();
    upsert(&db, mk(None, json!([c, a]))).await.unwrap(); // a new one: nothing to tell apart
}

/// What came while an automation was switched off is not run when it is switched on, by the switch or by a save.
#[tokio::test]
async fn switched_on_again_it_looks_afresh() {
    let db = db().await;
    let mk = |id: Option<String>, mode: &str, enabled| TriggerInput { id, kind: "calendar".into(), prompt: "p".into(), config: Some(json!({ "mode": mode })), enabled, ..Default::default() };
    for (mode, kept) in [("new", false), ("soon", true)] {
        let id = upsert(&db, mk(None, mode, None)).await.unwrap().id;
        let seen = || async { save_state(&db, &id, &json!({ "lastPollAt": 1 }), None).await };
        let knows = || async { get_row(&db, &id).await.unwrap().unwrap().state()["lastPollAt"].is_i64() };
        seen().await;
        set_enabled(&db, &id, true).await.unwrap();
        upsert(&db, mk(Some(id.clone()), mode, None)).await.unwrap();
        assert!(knows().await, "it was on all along");
        set_enabled(&db, &id, false).await.unwrap();
        assert!(knows().await);
        set_enabled(&db, &id, true).await.unwrap();
        assert_eq!(knows().await, kept, "{mode}");
        seen().await;
        set_enabled(&db, &id, false).await.unwrap();
        upsert(&db, mk(Some(id.clone()), mode, Some(true))).await.unwrap();
        assert_eq!(knows().await, kept, "{mode}, by a save");
    }
}

/// A chat you had before asks while it works on the answer Run once handed it, and is yours again with your next message.
#[tokio::test]
async fn a_chat_run_once_hands_to_asks_until_you_write_to_it() {
    use crate::commands::pending::{self, Mode};
    let db = db().await;
    for (id, parent) in [("mine", None), ("before", Some("mine"))] {
        chat(&db, id, parent).await;
    }
    let (yours, once) = (TurnOverride::default(), TurnOverride { asks_first: true, unattended: true, ..Default::default() });
    let asks = |id: &'static str| { let db = db.clone(); async move { restart::asks_first(&db, id).await } };
    // It was busy: the answer waits its turn, over a restart too, and the chat's own turn goes on as it was.
    let id = pending::push_as("mine", None, "handed".into(), vec![], Mode::Next, Default::default(), restart::turn_asks(&db, "mine", &once, true).await, false, None);
    pending::persist(&db, "mine", &id).await;
    assert!(!asks("mine").await);
    pending::take_all("mine");
    pending::restore(&db).await;
    let held = pending::take_held("mine", &id).unwrap();
    restart::begin_turn(&db, "mine", &pending::turn_of(&[held]), true).await.unwrap();
    assert!(asks("mine").await);
    assert!(!asks("before").await, "a sub-agent on something else goes on as it was");
    // What it starts asks, and what it sends to one it had.
    chat(&db, "made", Some("mine")).await;
    let lead = TurnOverride { agent_driven: true, ..Default::default() };
    restart::begin_turn(&db, "before", &lead, true).await.unwrap();
    assert!(asks("made").await && asks("before").await);
    // Going on after a usage limit, a plan's next step and a guest's message are not your message.
    let guest = Some(crate::remote::share::GuestRef { id: "g".into(), name: "G".into(), icon: None, own_key: None });
    for (ov, shown) in [(TurnOverride { continues: true, ..Default::default() }, true), (yours.clone(), false), (TurnOverride { guest, ..Default::default() }, true)] {
        assert!(restart::turn_asks(&db, "mine", &ov, shown).await, "also while it waits");
        restart::begin_turn(&db, "mine", &ov, shown).await.unwrap();
        assert!(asks("mine").await);
    }
    // Nor is one of a schedule, another automation or a goal, or one an agent sends through the app (its research, its study tools…).
    let agents = crate::chat_lock::as_agent(async { tokio::spawn(crate::chat_lock::carry(async { TurnOverride::default().from_caller() })).await.unwrap() }).await;
    for ov in [TurnOverride { unattended: true, autonomous: true, ..Default::default() }, agents] {
        restart::begin_turn(&db, "mine", &ov, true).await.unwrap();
        assert!(asks("mine").await);
    }
    assert!(!yours.clone().from_caller().not_yours);
    restart::begin_turn(&db, "mine", &yours, true).await.unwrap();
    assert!(!asks("mine").await && asks("made").await, "its helper is still on Run once's work");
    restart::ask_always(&db, "before").await.unwrap();
    assert_eq!([restart::asks_how(&db, "mine").await, restart::asks_how(&db, "made").await, restart::asks_how(&db, "before").await], [None, Some("now"), Some("always")], "as its chat says");
    restart::begin_turn(&db, "made", &lead, true).await.unwrap();
    assert!(asks("made").await, "a leader's message doesn't end it");
    restart::begin_turn(&db, "made", &yours, true).await.unwrap();
    assert!(!asks("made").await, "yours does");
}

/// Saved while a look at the mailbox is being written down: its place in the mail is not put back, nor kept for other mail.
#[tokio::test]
async fn a_save_and_a_look_at_once_keep_the_place_of_the_look() {
    std::env::set_var("MULTIZONE_SECRETS", "db");
    // One connection: a second one to `:memory:` is another, empty database.
    let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
    crate::db::MIGRATOR.run(&db).await.unwrap();
    let mk = |id: Option<String>, prompt: &str| TriggerInput { id, kind: "calendar".into(), prompt: prompt.into(), config: Some(json!({ "mode": "new" })), ..Default::default() };
    let id = upsert(&db, mk(None, "p")).await.unwrap().id;
    let mut lost = vec![];
    for n in 1..=20 {
        let row = get_row(&db, &id).await.unwrap().unwrap();
        let (saved, looked) = tokio::join!(upsert(&db, mk(Some(id.clone()), "other words")), record(&db, &row, vec![], vec![], Mark::State(json!({ "lastUid": n })), false, false));
        (saved.unwrap(), looked.unwrap());
        if get_row(&db, &id).await.unwrap().unwrap().state()["lastUid"] != n { lost.push(n); }
        let (paused, looked) = tokio::join!(set_enabled(&db, &id, n % 2 == 0), record(&db, &row, vec![], vec![], Mark::State(json!({ "lastUid": -n })), false, false));
        (paused.unwrap(), looked.unwrap());
        if n % 2 == 1 && get_row(&db, &id).await.unwrap().unwrap().state()["lastUid"] != -n { lost.push(-n); }
    }
    assert!(lost.is_empty(), "{lost:?}");
}

#[tokio::test]
async fn saving_a_schedule_leaves_its_clock_alone_unless_the_times_changed() {
    let db = db().await;
    let mk = |id: Option<String>, minutes: i64, prompt: &str, enabled| TriggerInput { id, kind: "schedule".into(), prompt: prompt.into(), config: Some(json!({ "repeat": "interval", "intervalMinutes": minutes })), enabled, ..Default::default() };
    let t = upsert(&db, mk(None, 30, "p", None)).await.unwrap();
    let id = Some(t.id.clone());
    let due = |db: SqlitePool, id: String| async move { get_row(&db, &id).await.unwrap().unwrap().state()["nextRunAt"].as_i64().unwrap() };
    let soon = json!({ "nextRunAt": now_ts() + 60_000 });
    save_state(&db, &t.id, &soon, None).await;
    upsert(&db, mk(id.clone(), 30, "other words", None)).await.unwrap();
    assert_eq!(due(db.clone(), t.id.clone()).await, soon["nextRunAt"], "still in a minute");
    upsert(&db, mk(id.clone(), 40, "other words", Some(false))).await.unwrap();
    assert!(due(db.clone(), t.id.clone()).await > now_ts() + 30 * 60_000, "other times");
    save_state(&db, &t.id, &soon, None).await;
    upsert(&db, mk(id, 40, "other words", Some(true))).await.unwrap();
    assert!(due(db.clone(), t.id.clone()).await > now_ts() + 30 * 60_000, "switched on: from now");
}

/// One path ends in an error once the day's cap is reached: the other path's next step waits too.
#[tokio::test]
async fn a_path_that_errs_at_the_cap_lets_nothing_else_start() {
    let db = db().await;
    let t = upsert(&db, TriggerInput { kind: "webhook".into(), prompt: "p".into(), daily_cap_usd: Some(0.5), steps: Some(vec![json!({ "type": "run", "prompt": "p" })]), ..Default::default() }).await.unwrap();
    for (source, held) in [("s", true), (ONCE, false)] {
        let run = fire_at(&db, &t.id, source).await;
        sqlx::query("UPDATE trigger_runs SET cost_micros = 600000, fired_at = ?1 WHERE id = ?2").bind(now_ts()).bind(&run).execute(&db).await.unwrap();
        claim(&db, &run, false).await.unwrap();
        set(&db, &run, 0, "done", "a").await;
        let capped = at_cap(&db, &run).await;
        assert_eq!((capped, claim(&db, &run, capped).await.unwrap().1.len()), (held, !held as usize), "{source}");
    }
}

/// Closed between two steps again and again, with a way not taken in the middle: the question is on the step that comes
/// next, and what the others did stays.
#[tokio::test]
async fn a_run_that_keeps_being_cut_off_asks_on_the_step_that_comes_next() {
    let db = db().await;
    let steps = vec![
        json!({ "type": "split", "id": "q", "if": { "type": "contains", "text": "x" } }),
        json!({ "type": "run", "id": "yes", "prompt": "p", "after": [{ "step": 2, "answer": "yes" }] }),
        json!({ "type": "run", "id": "then", "prompt": "p", "after": [{ "step": 3 }] }),
        json!({ "type": "run", "id": "no", "prompt": "p", "after": [{ "step": 2, "answer": "no" }] }),
    ];
    let t = upsert(&db, TriggerInput { kind: "webhook".into(), prompt: "p".into(), carry_on: Some(true), steps: Some(steps), ..Default::default() }).await.unwrap();
    let run = fire_at(&db, &t.id, "s").await;
    claim(&db, &run, false).await.unwrap();
    set(&db, &run, 0, "done", "a").await;
    claim(&db, &run, false).await.unwrap();
    lay(&db, &run, 1, &json!({ "type": "split", "id": "q", "status": "done", "output": "no", "condition": { "result": false } })).await.unwrap();
    sqlx::query("UPDATE trigger_runs SET resumes = ?1 WHERE id = ?2").bind(restart::MAX_PICK_UPS).bind(&run).execute(&db).await.unwrap();
    assert!(restart::pick_up(&db, &run_row(&db, &run).await.unwrap()).await.unwrap().asks);
    assert_eq!(stands(&db, &run).await, ("waiting".into(), words(&["done", "done", "off", "off", "cut_off"])));
}

/// A step that waits for its next try is over at once when you stop the run or delete the automation.
#[tokio::test]
async fn a_step_that_waits_to_try_again_is_stopped_and_deleted() {
    for deleted in [false, true] {
        let db = db().await;
        let t = two_paths(&db, false).await;
        let run = fire_at(&db, &t.id, "s").await;
        claim(&db, &run, false).await.unwrap();
        lay(&db, &run, 0, &json!({ "type": "run", "status": "retrying", "retryAt": now_ts() + 60_000, "attempts": [{ "chatId": "c", "costMicros": 7 }] })).await.unwrap();
        let waits = { let (db, run) = (db.clone(), run.clone()); tokio::spawn(async move { wait_for_try(&db, &run, 0, 60_000).await }) };
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(!waits.is_finished());
        if deleted {
            assert_eq!(delete(&db, &t.id).await.unwrap().unwrap(), ["c"]);
        } else {
            assert!(end_tries(&db, &run).await.unwrap().is_empty(), "no turn to stop");
            claim(&db, &run, false).await.unwrap();
            assert_eq!((stands(&db, &run).await, run_row(&db, &run).await.unwrap().cost_micros), (("stopped".into(), words(&["stopped"])), 7));
            assert!(end_tries(&db, &run).await.is_err(), "it is over");
        }
        let again = tokio::time::timeout(std::time::Duration::from_secs(5), waits).await.expect("at once").unwrap();
        assert!(!again);
        assert!(deleted || wait_for_try(&db, &fire_at(&db, &t.id, "s").await, 0, 1).await == false, "a run without that step");
    }
}

/// Stop reaches a step that has no chat at work: a model judges its "only if", or its wait for the next try is just over.
/// What it was about to do is not done, and the stop stays written.
#[tokio::test]
async fn a_step_with_no_chat_yet_is_stopped_and_does_not_begin() {
    let waited = json!({ "type": "run", "status": "retrying", "retryAt": now_ts() - 1, "attempts": [{ "chatId": "c", "costMicros": 7 }] });
    // The provider didn't answer after a restart: its chat waits too.
    let offline = json!({ "type": "run", "status": "retrying", "retryAt": now_ts() - 1, "chatId": "c", "attempts": [{ "chatId": "b", "costMicros": 7 }] });
    for (left, cost) in [(json!({ "type": "run", "status": "running" }), 0), (waited, 7), (offline, 7)] {
        let db = db().await;
        let run = fire_at(&db, &two_paths(&db, false).await.id, "s").await;
        claim(&db, &run, false).await.unwrap();
        lay(&db, &run, 0, &left).await.unwrap();
        assert!(end_tries(&db, &run).await.unwrap().is_empty(), "no turn to stop");
        assert!(!put_entry(&db, &run, 0, &json!({ "type": "run", "status": "running" })).await.unwrap());
        assert!(!take_up(&db, &run, 0, "new").await.unwrap());
        claim(&db, &run, false).await.unwrap();
        let r = run_row(&db, &run).await.unwrap();
        assert_eq!((stands(&db, &run).await, r.cost_micros, r.chat_id), (("stopped".into(), words(&["stopped"])), cost, None));
    }
    // One whose chat took it up is stopped by its chat, and its end is written by the step.
    let db = db().await;
    let run = fire_at(&db, &two_paths(&db, false).await.id, "s").await;
    claim(&db, &run, false).await.unwrap();
    lay(&db, &run, 0, &json!({ "type": "run", "status": "retrying", "retryAt": now_ts() - 1 })).await.unwrap();
    assert!(take_up(&db, &run, 0, "new").await.unwrap());
    assert_eq!(end_tries(&db, &run).await.unwrap(), ["new"]);
    assert!(at_work(&db, &run, 0).await);
}

/// It is deleted in the instant between a save's look at it and its write.
#[tokio::test]
async fn a_save_never_makes_again_what_is_deleted_as_it_writes() {
    std::env::set_var("MULTIZONE_SECRETS", "db");
    let file = std::env::temp_dir().join(format!("mz-late-save-{}.db", uuid::Uuid::new_v4()));
    let how = sqlx::sqlite::SqliteConnectOptions::new().filename(&file).create_if_missing(true).journal_mode(sqlx::sqlite::SqliteJournalMode::Wal);
    let db = SqlitePool::connect_with(how).await.unwrap();
    crate::db::MIGRATOR.run(&db).await.unwrap();
    let mk = |t: Option<&Trigger>| TriggerInput { id: t.map(|t| t.id.clone()), updated_at: t.map(|t| t.updated_at), kind: "webhook".into(), prompt: "p".into(), ..Default::default() };
    let t = upsert(&db, mk(None)).await.unwrap();
    let mut deletes = db.begin_with(crate::db::WRITE).await.unwrap(); // the save can read, and waits to write
    let save = { let (db, input) = (db.clone(), mk(Some(&t))); tokio::spawn(async move { upsert(&db, input).await }) };
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    sqlx::query("DELETE FROM triggers WHERE id = ?1").bind(&t.id).execute(&mut *deletes).await.unwrap();
    deletes.commit().await.unwrap();
    assert!(save.await.unwrap().unwrap_err().to_string().starts_with("stale:"));
    assert!(get(&db, &t.id).await.unwrap().is_none());
    db.close().await;
    for end in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{end}", file.display()));
    }
}

#[tokio::test]
async fn a_refused_save_leaves_the_password_as_it_was() {
    let db = db().await;
    let mk = |id: Option<String>, password: &str, updated_at| TriggerInput { id, kind: "imap".into(), prompt: "p".into(), config: Some(json!({ "host": "h", "username": "u" })), password: Some(password.into()), updated_at, ..Default::default() };
    let t = upsert(&db, mk(None, "first", None)).await.unwrap();
    assert!(upsert(&db, mk(Some(t.id.clone()), "late", Some(t.updated_at - 1))).await.is_err());
    assert_eq!(crate::secret_store::get(&db, &password_key(&t.id)).await.unwrap().as_deref(), Some("first"));
    upsert(&db, mk(Some(t.id.clone()), "second", Some(t.updated_at))).await.unwrap();
    assert_eq!(crate::secret_store::get(&db, &password_key(&t.id)).await.unwrap().as_deref(), Some("second"));
}

#[tokio::test]
async fn a_change_made_on_an_older_version_is_refused_and_one_that_names_none_is_written() {
    let db = db().await;
    let mk = |id: &str, prompt: &str, updated_at| TriggerInput { id: Some(id.into()), kind: "webhook".into(), prompt: prompt.into(), updated_at, ..Default::default() };
    let first = upsert(&db, TriggerInput { kind: "webhook".into(), prompt: "p".into(), ..Default::default() }).await.unwrap();
    let theirs = upsert(&db, mk(&first.id, "theirs", Some(first.updated_at))).await.unwrap();
    let e = upsert(&db, mk(&first.id, "mine", Some(first.updated_at))).await.unwrap_err();
    assert!(e.to_string().starts_with("stale:") && matches!(e, AppError::Conflict(_)));
    assert_eq!(get(&db, &first.id).await.unwrap().unwrap().prompt, "theirs");
    assert_eq!(upsert(&db, mk(&first.id, "mine", Some(theirs.updated_at))).await.unwrap().prompt, "mine");
    assert_eq!(upsert(&db, mk(&first.id, "any", None)).await.unwrap().prompt, "any");
    // Deleted meanwhile: a late save doesn't make it again.
    delete(&db, &first.id).await.unwrap();
    assert!(upsert(&db, mk(&first.id, "late", Some(1))).await.unwrap_err().to_string().starts_with("stale:"));
    assert!(get(&db, &first.id).await.unwrap().is_none());
}

/// The database of an app that already had 440 when 430 and 460 came.
#[tokio::test]
async fn a_database_that_is_ahead_gets_what_it_lacks() {
    let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
    let m = &crate::db::MIGRATOR;
    let ahead = sqlx::migrate::Migrator { migrations: m.migrations.iter().filter(|x| !matches!(x.version, 430 | 460)).cloned().collect::<Vec<_>>().into(), ..sqlx::migrate::Migrator::DEFAULT };
    ahead.run(&db).await.unwrap();
    m.run(&db).await.unwrap();
    m.run(&db).await.unwrap();
    two_paths(&db, false).await;
}

#[tokio::test]
async fn a_mail_automation_without_its_password_stays_off() {
    std::env::set_var("MULTIZONE_SECRETS", "db");
    let db = db().await;
    let t = TriggerInput { kind: "imap".into(), prompt: "p".into(), config: Some(json!({ "host": "h", "username": "u" })), unfinished: true, enabled: Some(true), ..Default::default() };
    let t = upsert(&db, t).await.unwrap();
    assert!(!t.enabled && t.missing.is_none());
    assert!(set_enabled(&db, &t.id, true).await.is_err());
    // Two ways side by side make its frame on a board two steps tall.
    let two = [json!({ "type": "run", "prompt": "a" }), json!({ "type": "run", "prompt": "b", "after": [{ "step": 1 }] })];
    let (one, both) = (crate::commands::boards::auto_size(true, &two[..1]), crate::commands::boards::auto_size(true, &two));
    assert_eq!((one.0, both.1 - one.1), (both.0, 142.0));
}

#[tokio::test]
async fn a_run_waiting_for_an_answer_finishes_the_old_way_when_a_pack_changed_the_automation() {
    let db = db().await;
    let of = |then: &str| json!({ "kind": "webhook", "prompt": "p", "steps": [{ "id": "s2", "type": "approval", "message": "Go on?" }, { "id": "s3", "type": "run", "prompt": then }] });
    let id = from_pack(&db, &of("write a note"), "A", &Default::default()).await.unwrap();
    for old_app in [false, true] {
        let run = fire_at(&db, &id, "s").await;
        let log = json!([{ "type": "run", "status": "done", "output": "x" }, { "type": "approval", "id": "s2", "status": "waiting", "message": "Go on?" }]);
        sqlx::query("UPDATE trigger_runs SET status = 'waiting', steps_log = ?1, flow = iif(?2, NULL, flow) WHERE id = ?3").bind(log.to_string()).bind(old_app).bind(&run).execute(&db).await.unwrap();
        let was = get_row(&db, &id).await.unwrap().unwrap();
        let had = was.steps()[1]["prompt"].clone();
        upsert(&db, pack_update(&was, &of("send it to everyone"), &Default::default())).await.unwrap();
        assert_eq!(get_row(&db, &id).await.unwrap().unwrap().steps()[1]["prompt"], "send it to everyone");
        take_answer(&db, &run, true, None, false, None).await.unwrap();
        let now = get_row(&db, &id).await.unwrap().unwrap().as_of(&run_row(&db, &run).await.unwrap());
        assert_eq!(now.steps()[1]["prompt"], had, "what they said yes to");
        upsert(&db, pack_update(&get_row(&db, &id).await.unwrap().unwrap(), &of("write a note"), &Default::default())).await.unwrap();
    }
    // An update that is refused leaves the runs as they were, too.
    let run = fire_at(&db, &id, "s").await;
    let was = get_row(&db, &id).await.unwrap().unwrap();
    sqlx::query("UPDATE triggers SET updated_at = updated_at + 1 WHERE id = ?1").bind(&id).execute(&db).await.unwrap();
    assert!(upsert(&db, pack_update(&was, &of("send it to everyone"), &Default::default())).await.is_err());
    assert_eq!(run_row(&db, &run).await.unwrap().flow, Some(was.flow()));
}

/// A schedule's time that comes while a run is still going leaves one line, however often it comes round.
#[tokio::test]
async fn a_time_that_passes_while_a_run_is_going_is_said_once() {
    let db = db().await;
    let t = upsert(&db, TriggerInput { kind: "schedule".into(), prompt: "p".into(), config: Some(json!({ "repeat": "interval", "intervalMinutes": 1 })), ..Default::default() }).await.unwrap();
    let asks = ["sub".to_string()];
    assert_eq!(skipped_for(&db, &t.id, &asks).await.unwrap(), None, "nothing goes");
    chat(&db, "step", None).await;
    chat(&db, "sub", Some("step")).await;
    chat(&db, "else", None).await;
    let begin = |status: &'static str| {
        let (db, id) = (db.clone(), t.id.clone());
        async move {
            let run = fire_at(&db, &id, ONCE).await;
            lay(&db, &run, 0, &json!({ "type": "run", "status": status, "chatId": "step" })).await.unwrap();
            sqlx::query("UPDATE trigger_runs SET fired_at = ?1 WHERE id = ?2").bind(now_ts()).bind(&run).execute(&db).await.unwrap();
            run
        }
    };
    // One from long ago that only waits at an approval step holds nothing up.
    let parked = begin("waiting").await;
    sqlx::query("UPDATE trigger_runs SET status = 'waiting', fired_at = 1 WHERE id = ?1").bind(&parked).execute(&db).await.unwrap();
    assert_eq!(skipped_for(&db, &t.id, &asks).await.unwrap(), None);

    let row = get_row(&db, &t.id).await.unwrap().unwrap();
    for (asking, why) in [(&asks[..], STILL_ASKS), (&["else".to_string()][..], STILL_GOES)] {
        let run = begin("running").await;
        for _ in 0..3 {
            let skipped = skipped_for(&db, &t.id, asking).await.unwrap().map(|w| (("its time".to_string(), json!({})), w.to_string()));
            record(&db, &row, vec![], skipped.into_iter().collect(), Mark::State(json!({ "nextRunAt": 7 })), false, false).await.unwrap();
        }
        let said: Vec<Option<String>> = sqlx::query_scalar("SELECT error FROM trigger_runs WHERE status = 'skipped' AND error = ?1").bind(why).fetch_all(&db).await.unwrap();
        assert_eq!(said.len(), 1, "{why}");
        assert_eq!(get_row(&db, &t.id).await.unwrap().unwrap().state()["nextRunAt"], 7);
        sqlx::query("UPDATE trigger_runs SET status = 'done' WHERE id = ?1").bind(&run).execute(&db).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(5)).await; // the next run begins after the line about this one
    }
}

/// The answer was taken but couldn't be passed on to the step: it asks again.
#[tokio::test]
async fn an_answer_that_cannot_be_passed_on_leaves_the_question() {
    let db = db().await;
    let t = upsert(&db, TriggerInput { kind: "webhook".into(), prompt: "p".into(), carry_on: Some(true), ..Default::default() }).await.unwrap();
    let run = fire_at(&db, &t.id, "s").await;
    chat(&db, "c", None).await;
    let before = json!({ "type": "run", "status": "cut_off", "message": "Check", "canRepeat": true, "chatId": "c" });
    lay(&db, &run, 0, &before).await.unwrap();
    sqlx::query("UPDATE trigger_runs SET status = 'waiting', resumes = 2, in_call = '{\"c\":{}}' WHERE id = ?1").bind(&run).execute(&db).await.unwrap();
    sqlx::query("CREATE TRIGGER no BEFORE UPDATE OF in_call ON trigger_runs BEGIN SELECT RAISE(ABORT, 'disk'); END").execute(&db).await.unwrap();
    let (was, at, status, chat) = take_answer(&db, &run, true, Some("It went"), false, None).await.unwrap();
    assert_eq!((status, stands(&db, &run).await.0.as_str()), ("running", "running"));
    assert!(tell_cut_off(&db, &was, at, &chat.unwrap(), false, Some("It went")).await.is_err());
    let now = run_row(&db, &run).await.unwrap();
    assert_eq!((now.status.as_str(), now.resumes, &now.log()[0]), ("waiting", 2, &before));
    assert!(take_answer(&db, &run, true, None, false, None).await.is_ok(), "and can be answered");
}

#[tokio::test]
async fn an_automation_on_a_zone_that_goes_with_its_chat_is_refused() {
    let db = db().await;
    chat(&db, "c", None).await;
    sqlx::query("INSERT INTO zones (id, name, model, chat_id, created_at, updated_at) VALUES ('its', 'qwen', 'm', 'c', 0, 0)").execute(&db).await.unwrap();
    let on = |zone: Option<&str>, step: Value| TriggerInput { kind: "webhook".into(), prompt: "p".into(), zone_id: zone.map(String::from), steps: Some(vec![step]), ..Default::default() };
    let run = |z: Value| json!({ "type": "run", "prompt": "p", "zoneId": z });
    for input in [on(Some("its"), run(json!(null))), on(None, run(json!("its")))] {
        let e = upsert(&db, input).await.unwrap_err();
        assert!(matches!(&e, AppError::Invalid(m) if m.contains("\"qwen\" belongs to one")), "{e}");
    }
    assert!(upsert(&db, on(None, run(json!(null)))).await.is_ok());
}

// T297: the database refuses the write for a moment (a full disk, a long lock): it is tried again.
#[tokio::test]
async fn a_run_write_that_fails_is_tried_again() {
    let db = db().await;
    let mut tries = 0;
    let done = written(|| {
        tries += 1;
        let (db, fail) = (db.clone(), tries == 1);
        async move {
            if fail {
                return Err(sqlx::Error::PoolTimedOut.into());
            }
            Ok(sqlx::query_scalar::<_, i64>("SELECT 1").fetch_one(&db).await?)
        }
    })
    .await;
    assert_eq!((done.unwrap(), tries), (1, 2));
}

// T327: a real lock, held by another connection, is one that passes.
#[tokio::test]
async fn a_locked_database_is_waited_for() {
    let path = std::env::temp_dir().join(format!("mz-lock-{}.db", crate::commands::new_id()));
    let open = || SqlitePool::connect_with(sqlx::sqlite::SqliteConnectOptions::new().filename(&path).create_if_missing(true).busy_timeout(std::time::Duration::ZERO));
    let (a, b) = (open().await.unwrap(), open().await.unwrap());
    sqlx::query("CREATE TABLE t (x)").execute(&a).await.unwrap();
    let lock = a.begin_with(crate::db::WRITE).await.unwrap();
    let e = sqlx::query("INSERT INTO t VALUES (1)").execute(&b).await.unwrap_err();
    assert!(passes(&e), "{e}");
    drop(lock);
    let _ = std::fs::remove_file(path);
}

// T327: a log the database can't read fails every write of it, for ever: the run ends and says why.
#[tokio::test]
async fn a_run_that_can_never_be_written_ends_failed() {
    let db = db().await;
    let t = two_paths(&db, false).await;
    let run = fire_at(&db, &t.id, "s").await;
    sqlx::query("UPDATE trigger_runs SET steps_log = '[{' WHERE id = ?1").bind(&run).execute(&db).await.unwrap();
    let e = tokio::time::timeout(std::time::Duration::from_secs(5), written(|| step_failed(&db, &run, 0, "no".into()))).await.expect("not tried for ever").unwrap_err();
    assert_eq!(unwritable(&db, &run, &e).await.unwrap().as_ref(), Some(&t.id));
    let now = run_row(&db, &run).await.unwrap();
    assert!(now.status == "failed" && now.error.as_deref().is_some_and(|e| e.starts_with("The run stopped")), "{:?}", now.error);
    assert!(unwritable(&db, &run, &e).await.unwrap().is_none(), "once");
    assert!(claim(&db, &run, false).await.unwrap().1.is_empty(), "and no step starts again");
}

/// A run that waits in a locked chat, from its question to its end: nothing of it goes on while it is encrypted, and its
/// answer finds every word as it was.
#[tokio::test]
async fn a_run_waiting_in_a_locked_chat_goes_on_once_that_is_unlocked() {
    use crate::chat_lock::{self as lock, results, Holder};
    let me = Holder::Device("waiting-run".into()); // another test closes everything the window has open
    lock::as_holder(me.clone(), async move {
        let db = db().await;
        let steps = vec![json!({ "type": "approval", "message": "Send {{previous}}?" }), json!({ "type": "run", "prompt": "{{previous}}" })];
        let t = upsert(&db, TriggerInput { kind: "webhook".into(), prompt: "p".into(), steps: Some(steps), ..Default::default() }).await.unwrap();
        chat(&db, "wait-l", None).await;
        let all = || async { sqlx::query_scalar::<_, String>("SELECT group_concat(json_array(id, status, source, event, output, error, in_call, steps_log)) FROM trigger_runs").fetch_one(&db).await.unwrap() };
        let mut runs = vec![];
        for _ in 0..3 {
            let run = fire_at(&db, &t.id, "colorsteel").await;
            assert_eq!(claim(&db, &run, false).await.unwrap().1, [0]);
            lay(&db, &run, 0, &json!({ "type": "run", "status": "done", "chatId": "wait-l", "output": "colorsteel" })).await.unwrap();
            assert_eq!(claim(&db, &run, false).await.unwrap().1, [1]);
            lay(&db, &run, 1, &json!({ "type": "approval", "status": "waiting", "message": "Send colorsteel?" })).await.unwrap();
            claim(&db, &run, false).await.unwrap();
            runs.push(run);
        }
        sqlx::query("UPDATE trigger_runs SET event = '{\"a\":\"colorsteel\"}', output = 'colorsteel', chat_id = 'wait-l'").execute(&db).await.unwrap();
        let was = all().await;
        lock::tests_support::lock_and_seal(&db, "wait-l", "pw").await;
        let sealed = all().await;
        assert!(!sealed.contains("colorsteel"), "{sealed}");

        // Closed: no answer from here or with the API's token, and a start of the app leaves it waiting.
        assert!(results::ensure_run_open(&db, &runs[0]).await.is_err());
        assert!(lock::as_holder(Holder::Nobody, results::ensure_run_open(&db, &runs[0])).await.is_err());
        assert!(cut_off(&db, i64::MAX).await.unwrap().is_empty());
        // Closed again right after it was asked: nothing is taken, and it says why.
        for yes in [true, false] {
            let e = take_answer(&db, &runs[0], yes, None, false, None).await.unwrap_err().to_string();
            assert_eq!(e, results::STILL_SEALED);
        }
        // Not even a step that could start (one the day's limit had stopped).
        sqlx::query("UPDATE trigger_runs SET steps_log = json_set(steps_log, '$[1].status', 'approved') WHERE id = ?1").bind(&runs[0]).execute(&db).await.unwrap();
        assert!(claim(&db, &runs[0], false).await.unwrap().1.is_empty());
        sqlx::query("UPDATE trigger_runs SET steps_log = json_set(steps_log, '$[1].status', 'waiting') WHERE id = ?1").bind(&runs[0]).execute(&db).await.unwrap();
        assert!(!lock::unlock_as(&db, &me, "wait-l", "no").await.unwrap());
        assert_eq!(all().await, sealed);

        // Unlocked: as it was, and yes hands the answer on.
        assert!(lock::unlock_as(&db, &me, "wait-l", "pw").await.unwrap());
        assert_eq!(all().await, was);
        assert!(results::ensure_run_open(&db, &runs[0]).await.is_ok());
        take_answer(&db, &runs[0], true, None, false, None).await.unwrap();
        assert_eq!(claim(&db, &runs[0], false).await.unwrap().1, [2]);
        let run = run_row(&db, &runs[0]).await.unwrap();
        let steps = get_row(&db, &t.id).await.unwrap().unwrap().as_of(&run).steps();
        assert_eq!(flow::previous(&steps, &run.log(), &json!({}), 3), "colorsteel");
        // No ends it.
        take_answer(&db, &runs[1], false, None, false, None).await.unwrap();
        assert!(claim(&db, &runs[1], false).await.unwrap().1.is_empty());
        assert_eq!(stands(&db, &runs[1]).await.0, "rejected");

        // Locked again: the one at work keeps its words for its step, the two others are encrypted.
        lock::close_everywhere("wait-l");
        lock::seal_closed(&db, &Default::default()).await;
        let mut sealed = vec![];
        for r in &runs {
            sealed.push(results::run_sealed(&run_row(&db, r).await.unwrap()));
        }
        assert_eq!(sealed, [false, true, true]);
        // One that failed isn't tried again from what is encrypted either.
        sqlx::query("UPDATE trigger_runs SET status = 'failed' WHERE id = ?1").bind(&runs[2]).execute(&db).await.unwrap();
        assert_eq!(begin_again(&db, &runs[2]).await.unwrap_err().to_string(), results::STILL_SEALED);
        // Its automation can be deleted, runs and all.
        assert_eq!(delete(&db, &t.id).await.unwrap(), Some(vec!["wait-l".to_string()]));
    })
    .await;
}

/// A run the last close cut off, its chat under a lock: it waits, encrypted, and is found by whoever opens that.
#[tokio::test]
async fn a_cut_off_run_waits_encrypted_until_its_chat_is_unlocked() {
    use crate::chat_lock::{self as lock, results, Holder};
    let me = Holder::Device("cut-off-run".into());
    let phone = Holder::Device("cut-off-phone".into());
    let db = db().await;
    let t = upsert(&db, TriggerInput { kind: "webhook".into(), prompt: "p".into(), carry_on: Some(true), retries: Some(2), steps: Some(vec![json!({ "type": "run", "prompt": "{{previous}}" })]), ..Default::default() }).await.unwrap();
    // The lock is on the chat above the run's own.
    chat(&db, "cut-top", None).await;
    chat(&db, "cut-l", Some("cut-top")).await;
    chat(&db, "cut-free", None).await;
    let begin = |chat: &'static str, log: Value| {
        let (db, id) = (db.clone(), t.id.clone());
        async move {
            let run = fire_at(&db, &id, "colorsteel").await;
            sqlx::query("UPDATE trigger_runs SET event = '{\"body\":\"colorsteel\",\"deliveryId\":\"d1\"}', output = 'colorsteel', chat_id = ?2, steps_log = ?3, fired_at = ?4 WHERE id = ?1")
                .bind(&run).bind(chat).bind(log.to_string()).bind(now_ts()).execute(&db).await.unwrap();
            run
        }
    };
    let done = json!({ "type": "run", "status": "done", "chatId": "cut-l", "output": "colorsteel" });
    // Between two tries, between two steps, and one that is asked something on another path.
    let tries = begin("cut-l", json!([{ "type": "run", "status": "retrying", "attempts": [{ "chatId": "cut-l", "error": "colorsteel", "costMicros": 7 }], "error": "colorsteel", "retryAt": 5 }])).await;
    let between = begin("cut-l", json!([done])).await;
    let asks = begin("cut-l", json!([done, { "type": "approval", "status": "waiting", "message": "colorsteel" }, { "type": "run", "status": "running" }])).await;
    let free = begin("cut-free", json!([{ "type": "run", "status": "running", "chatId": "cut-free", "output": "colorsteel cut-l" }])).await;
    let all = || async { sqlx::query_scalar::<_, String>("SELECT group_concat(json_array(id, source, event, output, error, steps_log)) FROM trigger_runs WHERE chat_id = 'cut-l'").fetch_one(&db).await.unwrap() };
    let was = all().await;
    lock::tests_support::lock_and_seal(&db, "cut-top", "pw").await;
    assert_eq!(all().await, was, "at work");

    assert!(results::hold_run(&db, &free).await.unwrap().is_some(), "one with no chat under a lock doesn't wait");
    for run in [&tries, &between, &asks] {
        assert!(results::hold_run(&db, run).await.unwrap().is_none() && results::run_holder(&db, run).await.unwrap().is_none());
        results::park(run, None);
    }
    lock::seal_closed(&db, &Default::default()).await;
    let sealed = all().await;
    assert!(!sealed.contains("colorsteel"), "{sealed}");
    assert_eq!(run_row(&db, &free).await.unwrap().source, "colorsteel");
    let shown = |r: Vec<TriggerRun>| r.into_iter().find(|r| r.row.id == tries).unwrap();
    let seen = shown(runs(&db, Some(&t.id), None, 50, true).await.unwrap());
    assert_eq!((seen.locked, seen.queued_for.as_deref()), (true, Some("Waits until its chat is unlocked, then goes on.")));
    assert!(!serde_json::to_string(&seen).unwrap().contains("colorsteel"));

    // Meanwhile: the same call again starts nothing, another one does, and a schedule's next time isn't held up.
    assert!(delivered(&db, &t.id, "d1", "colorsteel").await.unwrap().is_some());
    assert!(delivered(&db, &t.id, "d2", "colorsteel").await.unwrap().is_none());
    sqlx::query("UPDATE trigger_runs SET status = 'done' WHERE id = ?1").bind(&free).execute(&db).await.unwrap();
    assert_eq!(skipped_for(&db, &t.id, &[]).await.unwrap(), None);

    // Opened on the phone: all is as it was, and it goes on as the phone.
    assert!(lock::unlock_as(&db, &phone, "cut-top", "pw").await.unwrap());
    assert_eq!(all().await, was);
    for run in [&tries, &between, &asks] {
        assert!(lock::as_holder(me.clone(), results::hold_run(&db, run)).await.unwrap().is_some());
        assert_eq!(lock::as_holder(me.clone(), results::run_holder(&db, run)).await.unwrap(), Some(phone.clone()));
    }
    // Its next chat takes the lock before anything is in it, and the same password opens that one.
    chat(&db, "cut-next", None).await;
    lock::as_holder(phone.clone(), results::lock_like_run(&db, &tries, "cut-next")).await.unwrap();
    assert_eq!(lock::own_root(&db, "cut-next").await.unwrap().as_deref(), Some("cut-next"));
    assert!(lock::as_holder(phone.clone(), lock::ensure_open(&db, "cut-next")).await.is_ok() && lock::as_holder(me.clone(), lock::ensure_open(&db, "cut-next")).await.is_err());
    assert!(lock::unlock_as(&db, &me, "cut-next", "pw").await.unwrap());
    chat(&db, "cut-plain", None).await;
    results::lock_like_run(&db, &free, "cut-plain").await.unwrap();
    assert_eq!(lock::own_root(&db, "cut-plain").await.unwrap(), None);

    // Stopped, closed or not: over, but for what was asked. Only what waits is stopped.
    lock::close_everywhere("cut-top");
    lock::seal_closed(&db, &Default::default()).await;
    for (run, status, steps) in [(&tries, "stopped", words(&["stopped"])), (&between, "stopped", words(&["done"])), (&asks, "waiting", words(&["done", "waiting", "stopped"]))] {
        assert!(stop_parked(&db, run).await.unwrap());
        assert_eq!(stands(&db, run).await, (status.to_string(), steps));
        assert!(!stop_parked(&db, run).await.unwrap(), "once");
    }
    assert_eq!(run_row(&db, &tries).await.unwrap().cost_micros, 7, "what its tries cost is booked");
    assert!(!all().await.contains("colorsteel"));
}

/// The chat is locked and closed while the app is open: the step at work ends there, and the next try waits.
#[tokio::test]
async fn a_try_that_waits_for_its_chat_is_stopped_or_ends_with_that_chat() {
    use crate::chat_lock::{self as lock, results};
    let db = db().await;
    let t = two_paths(&db, true).await;
    chat(&db, "gone-l", None).await;
    let log = json!([{ "type": "run", "status": "done", "chatId": "gone-l" }, { "type": "run", "status": "retrying", "attempts": [{ "chatId": "gone-l", "costMicros": 3 }] }, { "type": "run", "status": "running", "chatId": "elsewhere" }]);
    let mut all = vec![];
    for _ in 0..3 {
        let run = fire_at(&db, &t.id, "colorsteel").await;
        sqlx::query("UPDATE trigger_runs SET chat_id = 'gone-l', event = '{\"body\":\"colorsteel\"}', steps_log = ?2 WHERE id = ?1").bind(&run).bind(log.to_string()).execute(&db).await.unwrap();
        results::park(&run, Some(1));
        all.push(run);
    }
    lock::tests_support::open_session("gone-l");
    sqlx::query("UPDATE chats SET lock_kind = 'chat' WHERE id = 'gone-l'").execute(&db).await.unwrap();
    assert!(!stop_parked(&db, &all[0]).await.unwrap(), "another step of it is at work");
    assert_eq!(stands(&db, &all[0]).await.1, words(&["done", "stopped", "running"]));
    // Its chat deleted: nothing is left to go on with, nor to try again. One at work is its step's to end.
    let _held = Held::new(&all[2]);
    lock::hand_down(&db, "gone-l").await.unwrap();
    let r = run_row(&db, &all[1]).await.unwrap();
    assert_eq!((r.status.as_str(), r.error.as_deref(), r.event.as_str()), ("failed", Some("Its locked chat was deleted, so it can't go on."), "{}"));
    assert!(results::unpark(&all[1]).is_none());
    assert_eq!(run_row(&db, &all[2]).await.unwrap().status, "running");
    results::unpark(&all[2]);
}
