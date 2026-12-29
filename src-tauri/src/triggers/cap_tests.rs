//! A schedule that an automation's agent made counts towards that automation's daily cap (migration 600).
use super::*;
use crate::schedule::{self, ScheduleInput};

/// Three automations: `night` with a cap of $2, `free` with none, `mine` a schedule the user made. A run of each, in a chat of its name.
async fn db() -> SqlitePool {
    std::env::set_var("MULTIZONE_SECRETS", "db");
    let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
    crate::db::MIGRATOR.run(&db).await.unwrap();
    for (id, cap) in [("night", Some(2.0)), ("free", None)] {
        upsert(&db, TriggerInput { id: Some(id.into()), name: id.into(), kind: "webhook".into(), prompt: "p".into(), daily_cap_usd: cap, ..Default::default() }).await.unwrap();
    }
    made(&db, "mine", None).await;
    for id in ["night", "free", "mine"] {
        ran(&db, id, "done", 0).await;
    }
    sqlx::query("INSERT INTO chats (id, title, parent_chat_id, created_at, updated_at) VALUES ('helper', 'h', 'night', 0, 0), ('other', 'o', NULL, 0, 0)").execute(&db).await.unwrap();
    db
}
async fn made(db: &SqlitePool, id: &str, chat: Option<&str>) {
    let run = ScheduleInput { id: Some(id.into()), name: id.into(), prompt: "p".into(), repeat: Some("interval".into()), interval_minutes: Some(5), created_by_chat_id: chat.map(String::from), ..Default::default() };
    schedule::upsert(db, run).await.unwrap();
    // The order they were made in, also when that was in the same millisecond.
    sqlx::query("UPDATE triggers SET created_at = (SELECT MAX(created_at) + 1 FROM triggers) WHERE id = ?1").bind(id).execute(db).await.unwrap();
}
/// A run of it in the chat of its name, which cost this much.
async fn ran(db: &SqlitePool, id: &str, status: &str, micros: i64) {
    sqlx::query("INSERT OR IGNORE INTO chats (id, title, created_at, updated_at) VALUES (?1, ?1, 0, 0)").bind(id).execute(db).await.unwrap();
    sqlx::query("INSERT INTO trigger_runs (id, trigger_id, fired_at, source, status, cost_micros, chat_id, steps_log) VALUES (?1, ?2, ?3, 's', ?4, ?5, ?2, json_array(json_object('type', 'run', 'status', 'done', 'chatId', ?2)))")
        .bind(crate::commands::new_id()).bind(id).bind(now_ts()).bind(status).bind(micros).execute(db).await.unwrap();
}
async fn row(db: &SqlitePool, id: &str) -> Row {
    get_row(db, id).await.unwrap().unwrap()
}
async fn held(db: &SqlitePool, id: &str) -> bool {
    cap_reached(db, &row(db, id).await).await
}
/// The user's (or an agent's) save of it with this cap.
async fn save(db: &SqlitePool, id: &str, cap: Option<f64>, by_agent: bool) {
    let r = row(db, id).await;
    upsert(db, TriggerInput { id: Some(id.into()), name: r.name.clone(), kind: r.kind.clone(), prompt: "q".into(), config: Some(r.config()), daily_cap_usd: cap, by_agent, ..Default::default() }).await.unwrap();
}

#[tokio::test]
async fn a_schedule_an_agent_made_and_its_automation_spend_from_one_cap() {
    let db = db().await;
    made(&db, "a", Some("night")).await;
    made(&db, "b", Some("helper")).await;
    ran(&db, "a", "done", 700_000).await;
    made(&db, "c", Some("a")).await; // by the agent of a schedule that was made so
    for id in ["a", "b", "c"] {
        assert_eq!(row(&db, id).await.made_by.as_deref(), Some("night"), "{id}");
    }
    ran(&db, "b", "done", 700_000).await;
    ran(&db, "night", "done", 500_000).await;
    assert!(!held(&db, "night").await && !held(&db, "c").await, "$1.90 of $2");
    ran(&db, "c", "done", 100_000).await;
    for id in ["night", "a", "b", "c"] {
        assert!(held(&db, id).await, "{id}: together $2");
    }
    assert_eq!(get(&db, "night").await.unwrap().unwrap().spent_today_usd, 2.0);
    let towards = json!({ "id": "night", "name": "night", "dailyCapUsd": 2.0, "spentTodayUsd": 2.0, "unpriced": false });
    assert_eq!(get(&db, "a").await.unwrap().unwrap().counts_towards, Some(towards.clone()));
    assert_eq!(schedule::get(&db, "a").await.unwrap().unwrap().counts_towards, Some(towards.clone()));
    assert_eq!(schedule::list(&db).await.unwrap().iter().filter(|r| r.counts_towards.as_ref() == Some(&towards)).count(), 3);
    // Yesterday's is not today's.
    sqlx::query("UPDATE trigger_runs SET fired_at = fired_at - 2 * 86400000").execute(&db).await.unwrap();
    assert!(!held(&db, "a").await && !held(&db, "night").await);
}

#[tokio::test]
async fn what_the_user_made_or_what_was_there_before_is_never_held() {
    let db = db().await;
    made(&db, "asked", Some("other")).await; // an agent's, in a chat of the user's
    made(&db, "a", Some("night")).await;
    sqlx::query("UPDATE triggers SET made_by = NULL WHERE id = 'a'").execute(&db).await.unwrap(); // as migration 600 leaves one from before
    ran(&db, "night", "done", 9_000_000).await;
    for id in ["mine", "asked", "a"] {
        assert!(!held(&db, id).await, "{id}");
        assert!(schedule::get(&db, id).await.unwrap().unwrap().counts_towards.is_none(), "{id}");
    }
    // An agent's later change of one doesn't take it in.
    made(&db, "mine", Some("night")).await;
    assert_eq!(row(&db, "mine").await.made_by, None);
}

#[tokio::test]
async fn a_chat_that_was_there_before_is_the_automations_only_while_it_runs() {
    let db = db().await;
    sqlx::query("UPDATE triggers SET chat_id = 'other' WHERE id = 'night'").execute(&db).await.unwrap();
    sqlx::query("INSERT INTO trigger_runs (id, trigger_id, fired_at, source, status, chat_id) VALUES ('r', 'night', ?1, 's', 'running', 'other')").bind(now_ts()).execute(&db).await.unwrap();
    assert_eq!(works_for(&db, "other").await.unwrap().as_deref(), Some("night"));
    sqlx::query("UPDATE trigger_runs SET status = 'done' WHERE id = 'r'").execute(&db).await.unwrap();
    assert_eq!(works_for(&db, "other").await.unwrap(), None);
    // The same for a chat that works on an answer handed to it.
    handed().lock().unwrap().insert("cap-tests-handed".into(), "night".into());
    assert_eq!(works_for(&db, "cap-tests-handed").await.unwrap().as_deref(), Some("night"));
    handed().lock().unwrap().remove("cap-tests-handed");
    assert_eq!(works_for(&db, "cap-tests-handed").await.unwrap(), None);
}

#[tokio::test]
async fn the_cap_as_it_is_now_holds() {
    let db = db().await;
    made(&db, "a", Some("night")).await;
    made(&db, "b", Some("free")).await;
    ran(&db, "a", "done", 1_000_000).await;
    ran(&db, "b", "done", 1_000_000).await;
    // (night's cap, is its schedule held?)
    for (cap, is_held) in [(Some(2.0), false), (Some(0.5), true), (Some(3.0), false), (None, false), (Some(1.0), true)] {
        save(&db, "night", cap, false).await;
        assert_eq!((held(&db, "a").await, held(&db, "night").await), (is_held, is_held), "{cap:?}");
        assert_eq!(get(&db, "a").await.unwrap().unwrap().counts_towards.is_some(), cap.is_some());
    }
    // One given later holds what was made before it was given, too.
    assert!(!held(&db, "b").await);
    save(&db, "free", Some(1.0), false).await;
    assert!(held(&db, "b").await);
}

#[tokio::test]
async fn a_cap_the_user_gives_a_schedule_is_its_own() {
    let db = db().await;
    made(&db, "a", Some("night")).await;
    ran(&db, "a", "done", 1_500_000).await;
    ran(&db, "night", "done", 600_000).await;
    // An agent's is held as well, not instead.
    save(&db, "a", Some(50.0), true).await;
    assert!(held(&db, "a").await && held(&db, "night").await);
    // The user's save that leaves the cap as it is changes nothing of that.
    save(&db, "a", Some(50.0), false).await;
    assert_eq!(row(&db, "a").await.made_by.as_deref(), Some("night"));
    save(&db, "a", Some(5.0), false).await;
    assert!(!held(&db, "a").await && !held(&db, "night").await, "each has its own now: $1.50 of $5, $0.60 of $2");
    assert!(get(&db, "a").await.unwrap().unwrap().counts_towards.is_none());
    ran(&db, "a", "done", 3_500_000).await;
    assert!(held(&db, "a").await && !held(&db, "night").await);
}

#[tokio::test]
async fn deleting_the_automation_leaves_its_schedules_its_cap() {
    let db = db().await;
    for id in ["a", "b", "c"] {
        made(&db, id, Some("night")).await;
    }
    made(&db, "x", Some("free")).await;
    ran(&db, "night", "done", 1_200_000).await;
    let before = row(&db, "a").await.updated_at;
    delete(&db, "night").await.unwrap().unwrap();
    let a = row(&db, "a").await;
    assert_eq!((a.daily_cap_micros, a.made_by.clone(), a.updated_at > before), (Some(2_000_000), None, true));
    assert_eq!(a.notice.as_deref(), Some("\"night\" was deleted. Its limit of $2.00 a day is this one's now."));
    assert_eq!((row(&db, "b").await.made_by.as_deref(), row(&db, "c").await.made_by.as_deref()), (Some("a"), Some("a")), "one cap for all of them");
    assert!(!held(&db, "a").await);
    ran(&db, "c", "done", 800_000).await;
    assert!(held(&db, "a").await && held(&db, "b").await && held(&db, "c").await, "with what night spent today");
    // Nothing to hand on: none is held by another.
    delete(&db, "free").await.unwrap().unwrap();
    let x = row(&db, "x").await;
    assert_eq!((x.daily_cap_micros, x.made_by, x.notice), (None, None, None));
}

#[tokio::test]
async fn what_a_deleted_schedule_spent_today_still_counts() {
    let db = db().await;
    for id in ["a", "b", "c"] {
        made(&db, id, Some("night")).await;
        ran(&db, id, "done", 700_000).await;
    }
    sqlx::query("UPDATE triggers SET chat_id = 'other' WHERE id = 'c'").execute(&db).await.unwrap();
    assert!(schedule::delete(&db, "a").await.unwrap());
    assert!(delete(&db, "b").await.unwrap().is_some());
    sqlx::query("DELETE FROM chats WHERE id = 'other'").execute(&db).await.unwrap(); // and the schedule that adds to it
    assert!(get_row(&db, "c").await.unwrap().is_none());
    assert_eq!(spent_today(&db, "night").await, 2_100_000);
    let said = runs(&db, Some("night"), Some("skipped"), 10, true).await.unwrap();
    assert_eq!(said.len(), 3);
    assert!(said.iter().any(|r| r.row.error.as_deref() == Some("\"a\" was deleted. What it spent today still counts towards the daily limit.")));
    assert_eq!(last_hour(&db, "night").await.unwrap(), 1, "they are no runs");
    // The user's own leaves nothing behind.
    ran(&db, "mine", "done", 700_000).await;
    schedule::delete(&db, "mine").await.unwrap();
    assert_eq!(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM trigger_runs WHERE source LIKE 'one that shared%'").fetch_one(&db).await.unwrap(), 3);
}

#[tokio::test]
async fn turning_on_what_is_on_does_not_ask_about_the_cap() {
    let db = db().await;
    ran(&db, "night", "done", 2_000_000).await;
    assert!(set_enabled(&db, "night", true).await.unwrap().enabled);
    set_enabled(&db, "night", false).await.unwrap();
    assert!(set_enabled(&db, "night", true).await.unwrap_err().to_string().contains("daily limit"));
}

#[tokio::test]
async fn a_schedule_the_cap_stops_says_whose_it_is() {
    let db = db().await;
    made(&db, "a", Some("night")).await;
    ran(&db, "night", "done", 2_000_000).await;
    let t = row(&db, "a").await;
    let c = used_up(&db, "a").await.unwrap();
    let (title, message, why) = said_at_cap(&t, &c, 2.0, &spent_words(&db, &c).await, false, "Tue 29 Dec");
    assert_eq!(title, "\"a\" was paused at the spending limit of \"night\"");
    assert!(message.contains("daily cap of \"night\": $2.00 was spent today, that cap is $2.00. Turn it on again to carry on"), "{message}");
    assert_eq!(why, "Paused: reached the daily spending limit of $2.00 of \"night\", which it counts towards, on Tue 29 Dec. Raise that limit, or turn it on again the next day.");
    let (ids, start) = record(&db, &t, vec![("s".into(), json!({}))], vec![], Mark::None, true, false).await.unwrap();
    assert!(start.is_empty());
    assert_eq!(run_row(&db, &ids[0]).await.unwrap().error.as_deref(), Some("Skipped: it counts towards the daily spending limit of \"night\", and that was reached."));
    // Between two steps, for one that was given some.
    let (ids, _) = record(&db, &t, vec![("s".into(), json!({}))], vec![], Mark::None, false, false).await.unwrap();
    assert!(claim(&db, &ids[0], true).await.unwrap().1.is_empty());
    let e = run_row(&db, &ids[0]).await.unwrap().error.unwrap();
    assert!(e.starts_with("Stopped: it counts towards the daily spending limit of \"night\""), "{e}");
    // The automation's own words stay as they were, and say when others spent from it.
    let night = row(&db, "night").await;
    let c = used_up(&db, "night").await.unwrap();
    for (others, who) in [(false, "It has spent $2.00 today, its cap is $2.00."), (true, "It and the schedules it made have spent $2.00 today, its cap is $2.00.")] {
        let (title, message, why) = said_at_cap(&night, &c, 2.0, &spent_words(&db, &c).await, others, "Tue 29 Dec");
        assert!(title == "\"night\" was paused at its spending limit" && message.starts_with(who) && why == "Paused: reached its daily spending limit of $2.00 on Tue 29 Dec. Raise the limit, or turn it on again the next day.", "{message}");
    }
    assert!(counted_with(&db, "night").await && !counted_with(&db, "a").await);
}

#[tokio::test]
async fn an_agents_changes_stay_inside_the_cap() {
    use crate::api::{credentials as rules, FromAgent};
    let db = db().await;
    made(&db, "a", Some("night")).await;
    ran(&db, "a", "done", 0).await;
    let by = |chat: &str| FromAgent { chat: chat.into(), zone: None };
    let edit = |id: &str, on: Option<bool>| ScheduleInput { id: Some(id.into()), prompt: "more".into(), enabled: on, ..Default::default() };
    let e = rules::run_filed(&db, &by("night"), &edit("mine", None)).await.unwrap_err().to_string();
    assert!(e.contains("works for \"night\"") && e.contains("\"mine\" is outside that cap") && e.contains("Make a new schedule"), "{e}");
    for (chat, id, on) in [("night", "mine", Some(false)), ("night", "a", None), ("a", "a", None), ("a", "night", None), ("free", "mine", None), ("other", "mine", None), ("night", "new", None)] {
        rules::run_filed(&db, &by(chat), &edit(id, on)).await.unwrap_or_else(|e| panic!("{chat} changes {id}: {e}"));
    }
    let other = |on| TriggerInput { id: Some("free".into()), kind: "webhook".into(), prompt: "more".into(), enabled: on, ..Default::default() };
    assert!(rules::trigger_input(&db, &by("a"), &other(None)).await.is_err());
    assert!(rules::trigger_input(&db, &by("a"), &other(Some(false))).await.is_ok() && rules::trigger_input(&db, &by("other"), &other(None)).await.is_ok());

    // Not deleted while it runs; the tool turns it off instead.
    ran(&db, "a", "running", 0).await;
    ran(&db, "mine", "running", 0).await;
    let e = rules::capped_deleted(&db, "a").await.unwrap_err().to_string();
    assert!(e.contains("nothing was deleted") && e.contains("turn it off"), "{e}");
    assert!(rules::capped_deleted(&db, "mine").await.is_ok() && rules::capped_deleted(&db, "night").await.is_ok());
    let told = crate::tools::schedule::cancel(&json!({ "id": "a" }), &db).await.unwrap();
    assert!(told.contains("Turned off") && !row(&db, "a").await.enabled, "{told}");
    sqlx::query("UPDATE trigger_runs SET status = 'done'").execute(&db).await.unwrap();
    crate::tools::schedule::cancel(&json!({ "id": "a" }), &db).await.unwrap();
    assert!(get_row(&db, "a").await.unwrap().is_none());
}

/// The tool an agent has: what it makes is held from the start.
#[tokio::test]
async fn the_schedule_tool_counts_what_it_makes() {
    let db = db().await;
    let args = json!({ "prompt": "p", "repeat": "every", "every_minutes": 5, "target": "new_chat" });
    for (chat, by) in [("night", Some("night")), ("helper", Some("night")), ("other", None)] {
        let told: Value = serde_json::from_str(&crate::tools::schedule::schedule(&args, &db, chat, None).await.unwrap()).unwrap();
        assert_eq!(row(&db, told["id"].as_str().unwrap()).await.made_by.as_deref(), by, "{chat}");
    }
}

/// Answering one path of a run started the others too, while the limit they count towards still held.
#[tokio::test]
async fn an_answer_does_not_start_what_the_cap_it_counts_towards_stopped() {
    let db = db().await;
    made(&db, "a", Some("night")).await;
    ran(&db, "a", "running", 0).await;
    let run: String = sqlx::query_scalar("SELECT id FROM trigger_runs WHERE trigger_id = 'a'").fetch_one(&db).await.unwrap();
    sqlx::query("UPDATE trigger_runs SET steps_log = '[]' WHERE id = ?1").bind(&run).execute(&db).await.unwrap();
    ran(&db, "night", "done", 2_000_000).await;
    assert!(claim(&db, &run, true).await.unwrap().1.is_empty());
    let r = run_row(&db, &run).await.unwrap();
    assert!(r.error.as_deref().unwrap().contains("\"night\"") && still_at_cap(&db, &r).await.unwrap(), "{:?}", r.error);
    save(&db, "night", Some(9.0), false).await;
    assert!(!still_at_cap(&db, &r).await.unwrap(), "raised");
}

/// A model nobody gave a price is not free: what it cost is said to be more than what is known of it.
#[tokio::test]
async fn what_has_no_price_is_said_and_not_shown_as_nothing() {
    let db = db().await;
    let shows = |id: &'static str| {
        let db = db.clone();
        async move { serde_json::to_value(get(&db, id).await.unwrap().unwrap()).unwrap() }
    };
    assert_eq!(shows("night").await["unpriced"], false);
    sqlx::query("INSERT INTO providers (id, name, base_url, created_at, updated_at) VALUES ('p', 'P', 'https://api.example.com/v1', 0, 0)").execute(&db).await.unwrap();
    sqlx::query("INSERT INTO zones (id, name, provider_id, model, created_at, updated_at) VALUES ('z', 'Z', 'p', 'nobody-priced-this', 0, 0)").execute(&db).await.unwrap();
    sqlx::query("INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES ('c', 'c', 'z', 0, 0)").execute(&db).await.unwrap();
    let used = |tokens: i64| sqlx::query("INSERT INTO chat_usage (chat_id, input_tokens, output_tokens, updated_at) VALUES ('c', ?1, 0, 0) ON CONFLICT DO UPDATE SET input_tokens = ?1").bind(tokens).execute(&db);
    used(1000).await.unwrap();
    let before = chat_cost(&db, "c").await;
    assert!(before.unpriced && !cost_since(&db, "c", before).await.unpriced, "nothing was used since");
    used(3000).await.unwrap();
    assert_eq!(cost_since(&db, "c", before).await, Cost { micros: 0, tokens: 2000, unpriced: true });

    // A step cut off by a close, and what a schedule of its agent used: both count towards the one cap.
    sqlx::query("INSERT INTO trigger_runs (id, trigger_id, fired_at, source, event, status, step, steps_log) VALUES ('r', 'night', ?1, 's', '{}', 'running', 1, json_array(json_object('type', 'run', 'status', 'running', 'chatId', 'c')))").bind(now_ts()).execute(&db).await.unwrap();
    let run = run_row(&db, "r").await.unwrap();
    let mut step = run.log().remove(0);
    restart::charge(&db, &run, 0, &mut step).await;
    assert!(put_entry(&db, "r", 0, &step).await.unwrap());
    let r = runs(&db, Some("night"), None, 5, true).await.unwrap().into_iter().find(|r| r.row.id == "r").unwrap();
    assert!(r.unpriced && r.steps[0]["unpriced"] == true && r.row.cost_micros == 0, "{r:?}");
    made(&db, "a", Some("night")).await;
    let (night, a) = (shows("night").await, shows("a").await);
    assert_eq!((&night["unpriced"], &night["spentTodayUsd"], &a["unpriced"], &a["countsTowards"]["unpriced"]), (&json!(true), &json!(0.0), &json!(false), &json!(true)));
    ran(&db, "night", "done", 2_000_000).await;
    let c = used_up(&db, "night").await.unwrap();
    assert_eq!(spent_words(&db, &c).await, "$2.00+");
    // Yesterday's is not today's.
    sqlx::query("UPDATE trigger_runs SET fired_at = ?1").bind(local_midnight_ms() - 1).execute(&db).await.unwrap();
    assert_eq!(shows("night").await["unpriced"], false);
    // A try made today, of a run from before.
    assert!(put_entry(&db, "r", 0, &json!({ "type": "run", "status": "done", "attempts": [{ "chatId": "c", "costMicros": 0, "unpriced": true, "at": now_ts() }] })).await.unwrap());
    assert_eq!(shows("night").await["unpriced"], true);
}

/// A step that is still at work: what it and its sub-agents have spent so far counts, with the other steps at work.
#[tokio::test]
async fn a_step_stops_in_the_middle_at_the_daily_limit() {
    let db = db().await;
    made(&db, "a", Some("night")).await;
    let going = |trigger: &'static str, chat: &'static str, source: &'static str| {
        let db = db.clone();
        async move {
            sqlx::query("INSERT OR IGNORE INTO chats (id, title, created_at, updated_at) VALUES (?1, ?1, 0, 0)").bind(chat).execute(&db).await.unwrap();
            sqlx::query("INSERT INTO trigger_runs (id, trigger_id, fired_at, source, status, chat_id, steps_log) VALUES (?1, ?2, ?3, ?4, 'running', ?1, json_array(json_object('type', 'run', 'status', 'running', 'chatId', ?1, 'costBefore', 100000)))")
                .bind(chat).bind(trigger).bind(now_ts()).bind(source).execute(&db).await.unwrap();
        }
    };
    let costs = |chat: &'static str, micros: i64| {
        let db = db.clone();
        async move {
            sqlx::query("INSERT INTO chat_usage (chat_id, reported_cost_micros, updated_at) VALUES (?1, ?2, 0) ON CONFLICT DO UPDATE SET reported_cost_micros = ?2").bind(chat).bind(micros).execute(&db).await.unwrap();
        }
    };
    going("night", "one", "s").await;
    going("night", "hand", BY_HAND).await;
    going("a", "sched", "s").await;
    sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Z', 'm', 0, 0)").execute(&db).await.unwrap();
    sqlx::query("INSERT INTO chats (id, title, parent_chat_id, initiated_by_zone_id, created_at, updated_at) VALUES ('sub', 's', 'one', 'z', 0, 0)").execute(&db).await.unwrap();
    costs("one", 1_500_000).await;
    costs("sub", 400_000).await;
    assert_eq!(step_over_cap(&db, "one").await, None, "$1.80 of $2: the chat had cost $0.10 before");
    costs("hand", 300_000).await;
    for chat in ["one", "sub"] {
        assert_eq!(step_over_cap(&db, chat).await.as_deref(), Some(AT_CAP), "{chat}");
    }
    assert_eq!(step_over_cap(&db, "hand").await, None, "a run by hand is never held");
    assert_eq!(step_over_cap(&db, "other").await, None);
    // Those that share a limit see what each is spending now, both ways.
    assert!(step_over_cap(&db, "sched").await.is_some_and(|w| w.starts_with(AT_OTHERS_CAP)), "what the automation it counts towards is spending");
    costs("hand", 100_000).await;
    assert_eq!((step_over_cap(&db, "one").await, step_over_cap(&db, "sched").await), (None, None), "$1.80 again");
    costs("sched", 300_000).await;
    assert_eq!(step_over_cap(&db, "one").await.as_deref(), Some(AT_CAP), "what a schedule of its own is spending");
    // Another's limit, by its name; and with none, none.
    ran(&db, "night", "done", 2_000_000).await;
    assert!(step_over_cap(&db, "sched").await.unwrap().starts_with(&format!("{AT_OTHERS_CAP}\"night\"")));
    save(&db, "night", None, false).await;
    assert_eq!(step_over_cap(&db, "one").await, None);

    // The step didn't do its work, whatever it had written by then.
    assert_eq!(outcome(&db, "one".into(), 0, 0).await.unwrap().2, None);
    crate::events::record(&db, "one", Some("t"), None, "spend_limit", "x", Some(json!({ "error": AT_CAP }))).await;
    assert_eq!(outcome(&db, "one".into(), 0, 0).await.unwrap().2.as_deref(), Some(AT_CAP));
    // The chat's own token limit ends a step as before.
    crate::events::record(&db, "sub", Some("t"), None, "spend_limit", "x", Some(json!({ "spent": 5, "cap": 5 }))).await;
    assert_eq!(outcome(&db, "sub".into(), 0, 0).await.unwrap().2, None);
}

/// The clock was a month ahead, and was put right: what ran meanwhile is of days still to come, not of this one, for weeks.
#[tokio::test]
async fn a_clock_put_back_does_not_leave_it_held() {
    let db = db().await;
    ran(&db, "night", "done", 2_000_000).await;
    assert!(held(&db, "night").await && last_hour(&db, "night").await.unwrap() == 2);
    sqlx::query("UPDATE trigger_runs SET fired_at = fired_at + 30 * 86400000").execute(&db).await.unwrap();
    assert!(!held(&db, "night").await);
    assert_eq!((spent_today(&db, "night").await, last_hour(&db, "night").await.unwrap()), (0, 0));
    // Put back by a little: still what was spent, and still this hour's.
    sqlx::query("UPDATE trigger_runs SET fired_at = ?1").bind(now_ts() + 60_000).execute(&db).await.unwrap();
    assert_eq!(last_hour(&db, "night").await.unwrap(), 2);
}
