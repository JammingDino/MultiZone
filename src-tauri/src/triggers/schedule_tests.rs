//! Schedules as automations (docs/designs/one-automations.md): the move of migration 550, the clock on both sides of it, and
//! /api/schedules as a view on the one store.
use super::*;
use crate::schedule::{self, ScheduleInput, ScheduledRun};

const MIN: i64 = 60_000;
const DAY: i64 = 86_400_000;

async fn empty() -> SqlitePool {
    std::env::set_var("MULTIZONE_SECRETS", "db");
    SqlitePool::connect("sqlite::memory:").await.unwrap()
}
async fn db() -> SqlitePool {
    let db = empty().await;
    crate::db::MIGRATOR.run(&db).await.unwrap();
    sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 'Mine', 0, 0)").execute(&db).await.unwrap();
    db
}
/// A database of the version before, with a schedule of every shape around `now`.
async fn before(now: i64) -> SqlitePool {
    let db = empty().await;
    let m = &crate::db::MIGRATOR;
    let old = sqlx::migrate::Migrator { migrations: m.migrations.iter().filter(|x| x.version < 550).cloned().collect::<Vec<_>>().into(), ..sqlx::migrate::Migrator::DEFAULT };
    old.run(&db).await.unwrap();
    for q in [
        "INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 'Mine', 0, 0), ('gone', 'g', 0, 0), ('watched', 'w', 0, 0), ('ran', 'r', 0, 0), ('cut', 'x', 0, 0), ('fine', 'f', 0, 0)",
        "INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Night', 'm', 0, 0), ('zgone', 'Old', 'm', 0, 0)",
        "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p', 'P', 0, 0), ('pgone', 'G', 0, 0)",
        "INSERT INTO triggers (id, name, kind, prompt, config, created_at, updated_at) VALUES ('auto', 'A', 'webhook', 'p', '{\"public\":false}', 1, 1), ('twin', 'T', 'webhook', 'p', '{\"public\":false}', 1, 1)",
        "INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m1', 'cut', 'user', 'go', 5), ('m2', 'fine', 'user', 'go', 5)",
    ] {
        sqlx::query(q).execute(&db).await.unwrap();
    }
    let nine = schedule::next_after("daily", None, Some("09:00"), &[], chrono::TimeZone::timestamp_millis_opt(&Local, now).unwrap()).unwrap();
    let sunday = schedule::next_after("weekly", None, Some("09:00"), &[0], chrono::TimeZone::timestamp_millis_opt(&Local, now).unwrap()).unwrap();
    // id, target, chat, zone, project, watch, repeat, minutes, time, days, next, on, last, last chat, error
    #[allow(clippy::type_complexity)]
    let rows: Vec<(&str, &str, Option<&str>, Option<&str>, Option<&str>, Option<&str>, &str, Option<i64>, Option<&str>, Option<&str>, Option<i64>, bool, Option<i64>, Option<&str>, Option<&str>)> = vec![
        ("once-ran", "new_chat", None, None, None, None, "once", None, None, None, None, false, Some(now - DAY), Some("ran"), None),
        ("once-due", "new_chat", None, Some("z"), Some("p"), None, "once", None, None, None, Some(now - 5 * MIN), true, None, None, None),
        ("once-later", "chat", Some("c"), None, None, None, "once", None, None, None, Some(now + 3 * DAY), true, None, None, None),
        ("once-off", "new_chat", None, None, None, None, "once", None, None, None, Some(now + DAY), false, None, None, None),
        ("minutes", "new_chat", None, Some("z"), None, Some("watched"), "interval", Some(30), Some("12:00"), Some("[1,2,3]"), Some(now + 7 * MIN), true, Some(now - 23 * MIN), Some("ran"), Some("no model")),
        ("minutes-due", "chat", Some("c"), None, None, None, "interval", Some(1), None, None, Some(now - 1), true, Some(now - MIN), Some("c"), None),
        ("minutes-far", "new_chat", None, None, None, None, "interval", Some(60), None, None, Some(now + 9 * DAY), true, None, None, None),
        ("daily", "new_chat", None, None, Some("p"), None, "daily", Some(60), Some("09:00"), None, Some(nine), true, Some(now - DAY), Some("ran"), None),
        ("daily-missed", "new_chat", None, None, None, None, "daily", None, Some("09:00"), None, Some(nine - 4 * DAY), true, Some(now - 5 * DAY), Some("ran"), None),
        ("weekly", "new_chat", None, None, None, None, "weekly", None, Some("09:00"), Some("[0]"), Some(sunday), true, None, None, None),
        ("weekly-off", "new_chat", None, None, None, None, "weekly", None, Some("09:00"), Some("[0]"), Some(now - 40 * DAY), false, None, None, None),
        ("in-gone-chat", "chat", Some("gone"), None, None, None, "interval", Some(5), None, None, Some(now), true, None, None, None),
        ("watch-gone", "new_chat", None, None, None, Some("gone"), "interval", Some(5), None, None, Some(now + MIN), true, None, None, None),
        ("no-chat", "chat", None, None, None, None, "interval", Some(5), None, None, Some(now + MIN), true, None, None, None),
        ("zone-gone", "new_chat", None, Some("zgone"), Some("pgone"), None, "interval", Some(5), None, None, Some(now + MIN), true, None, None, None),
        ("cut-first", "new_chat", None, None, None, None, "interval", Some(60), None, None, Some(now + 50 * MIN), true, None, Some("cut"), None),
        ("cut-again", "new_chat", None, None, None, None, "once", None, None, None, None, false, Some(3), Some("cut"), Some("before")),
        ("went-fine", "new_chat", None, None, None, None, "once", None, None, None, None, false, Some(3), Some("fine"), None),
        ("twin", "new_chat", None, None, None, None, "interval", Some(5), None, None, Some(now + MIN), true, Some(7), Some("ran"), None),
    ];
    for (i, r) in rows.iter().enumerate() {
        sqlx::query("INSERT INTO scheduled_runs (id, name, prompt, target, chat_id, zone_id, project_id, watch_chat_id, repeat, interval_minutes, time_of_day, weekdays, next_run_at, enabled, last_run_at, last_chat_id, last_error, created_by_chat_id, created_at, updated_at)
                     VALUES (?1, 'Run ' || ?1, 'Do {{this}} \"now\"', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, 'ran', ?16, ?16)")
            .bind(r.0).bind(r.1).bind(r.2).bind(r.3).bind(r.4).bind(r.5).bind(r.6).bind(r.7).bind(r.8).bind(r.9).bind(r.10).bind(r.11).bind(r.12).bind(r.13).bind(r.14).bind(i as i64 + 10)
            .execute(&db).await.unwrap();
    }
    for q in ["DELETE FROM chats WHERE id = 'gone'", "DELETE FROM zones WHERE id = 'zgone'", "DELETE FROM projects WHERE id = 'pgone'"] {
        sqlx::query(q).execute(&db).await.unwrap();
    }
    for (chat, ended) in [("cut", false), ("fine", true)] {
        crate::events::record(&db, chat, Some(chat), None, "turn_start", "", None).await;
        if ended {
            crate::events::record(&db, chat, Some(chat), None, "turn_end", "", None).await;
        }
    }
    db
}
/// What /api/schedules answers, as text. Before the move the same words read the table itself.
async fn told(db: &SqlitePool) -> String {
    let rows: Vec<ScheduledRun> = schedule::list(db).await.unwrap().into_iter().map(ScheduledRun::presented).collect();
    serde_json::to_string_pretty(&rows).unwrap()
}
async fn clock_at(db: &SqlitePool, id: &str, now: i64) -> Option<(Vec<Happened>, Vec<(Happened, String)>, Mark)> {
    clock(db, &get_row(db, id).await.unwrap().unwrap(), now, false, None, &[]).await.unwrap()
}
/// The clock ticks at `now`: which of them start a run.
async fn tick_at(db: &SqlitePool, now: i64) -> Vec<String> {
    let rows: Vec<Row> = sqlx::query_as(&format!("SELECT {COLS} FROM triggers WHERE enabled = 1 AND kind = 'schedule' ORDER BY id")).fetch_all(db).await.unwrap();
    let mut out = vec![];
    for t in rows {
        if let Some((what, skipped, mark)) = clock(db, &t, now, false, None, &[]).await.unwrap() {
            let (_, start) = record(db, &t, what, skipped, mark, false, false).await.unwrap();
            assert_eq!(start.len(), 1, "one run, however many times passed: {}", t.id);
            out.push(t.id);
        }
    }
    out
}
fn input(id: &str) -> ScheduleInput {
    ScheduleInput { id: Some(id.into()), name: "n".into(), prompt: "p".into(), repeat: Some("interval".into()), interval_minutes: Some(5), ..Default::default() }
}

#[tokio::test]
async fn every_shape_of_schedule_reads_the_same_after_the_move() {
    let now = now_ts();
    let db = before(now).await;
    let old = told(&db).await;
    assert!(!old.contains("in-gone-chat") && old.contains("Its zone \\\"Old\\\" was deleted"), "the old rules held before");
    crate::db::MIGRATOR.run(&db).await.unwrap();
    // The one whose id an automation has as well is the only one that is told differently.
    assert_eq!(told(&db).await.replace("twin-schedule", "twin"), old);
    assert_eq!(get_row(&db, "twin").await.unwrap().unwrap().kind, "webhook");
    crate::db::MIGRATOR.run(&db).await.unwrap();
    assert_eq!(told(&db).await.replace("twin-schedule", "twin"), old, "starting again changes nothing");
    // The automations' own list and runs are as they were; `all` has every one.
    assert_eq!(list(&db, false).await.unwrap().iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["auto", "twin"]);
    assert_eq!(runs(&db, None, None, 50, false).await.unwrap().len(), 0);
    let all = list(&db, true).await.unwrap();
    assert_eq!(all.len(), 20);
    let far = all.iter().find(|t| t.id == "minutes").unwrap();
    assert!(far.as_schedule && far.config["waitForPlan"] == true && far.config_warnings.is_empty() && !far.carry_on && far.watch_chat_id.as_deref() == Some("watched"), "{far:?}");
    // Its last run begins its history.
    let last = runs(&db, Some("minutes"), None, 5, false).await.unwrap();
    assert_eq!((last.len(), last[0].row.status.as_str(), last[0].row.error.as_deref(), last[0].row.chat_id.as_deref()), (1, "failed", Some("no model"), Some("ran")));
    // The old rows are kept, until the schedule itself is deleted.
    let kept = || async { sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM scheduled_runs_old").fetch_one(&db).await.unwrap() };
    assert_eq!(kept().await, 18);
    assert!(schedule::delete(&db, "daily").await.unwrap());
    assert_eq!(kept().await, 17);
}

/// Every row of every table, by the columns it has now or by those given.
async fn rows_of(db: &SqlitePool, cols: Option<&Dump>) -> Dump {
    let tables: Vec<String> = sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite%' AND name NOT LIKE '%\\_fts%' ESCAPE '\\' AND name <> '_sqlx_migrations' ORDER BY name").fetch_all(db).await.unwrap();
    let mut out = Dump::new();
    for t in tables {
        let had = match cols {
            Some(d) => match d.get(t.trim_end_matches("_old")) { Some((c, _)) => c.clone(), None => continue },
            None => sqlx::query_scalar(&format!("SELECT name FROM pragma_table_info('{t}')")).fetch_all(db).await.unwrap(),
        };
        let row = had.iter().map(|c| format!("quote(\"{c}\")")).collect::<Vec<_>>().join(" || ',' || ");
        let mut rows: Vec<String> = sqlx::query_scalar(&format!("SELECT {row} FROM \"{t}\"")).fetch_all(db).await.unwrap();
        rows.sort();
        out.insert(t.trim_end_matches("_old").to_string(), (had, rows));
    }
    out
}
type Dump = std::collections::BTreeMap<String, (Vec<String>, Vec<String>)>;

#[tokio::test]
async fn an_update_from_before_both_moves_loses_no_row_of_any_table() {
    let db = before(now_ts()).await;
    for q in [
        "INSERT INTO trigger_runs (id, trigger_id, fired_at, finished_at, source, status, step, chat_id) VALUES ('r1', 'auto', 5, 6, 'a call', 'done', 1, 'ran')",
        "INSERT INTO chats (id, title, project_id, created_at, updated_at) VALUES ('filed', 'In P', 'p', 0, 0)",
        "INSERT INTO usage_daily (day, provider_id, model, requests, input_tokens) VALUES ('2026-12-01', 'x', 'm', 3, 70)",
    ] {
        sqlx::query(q).execute(&db).await.unwrap();
    }
    let was = rows_of(&db, None).await;
    crate::db::MIGRATOR.run(&db).await.unwrap();
    let is = rows_of(&db, Some(&was)).await;
    assert!(was.len() > 30 && was["scheduled_runs"].1.len() == 18 && was["triggers"].1.len() == 2, "{:?}", was.keys());
    for (table, (_, rows)) in &was {
        let now = &is[table].1;
        assert!(rows.iter().all(|r| now.contains(r)), "{table} lost a row or changed one");
        // Only these two are given any: the schedules, and the last run of each.
        assert!(now.len() == rows.len() || matches!(table.as_str(), "triggers" | "trigger_runs"), "{table}");
    }
    let put_away: i64 = sqlx::query_scalar("SELECT (SELECT COUNT(archived_at) FROM chats) + (SELECT COUNT(archived_at) FROM projects)").fetch_one(&db).await.unwrap();
    assert_eq!(put_away, 0, "nothing is archived by it");
}

#[tokio::test]
async fn no_run_is_doubled_or_missed_across_the_move() {
    let now = now_ts();
    // The clock when the new version first looks: at once, a little before (put back), a minute on, and days later.
    for late in [0, -30_000, 2 * MIN, 6 * DAY] {
        let db = before(now).await;
        // What the version before would have started at that time.
        let mut want: Vec<String> = sqlx::query_scalar("SELECT id FROM scheduled_runs WHERE enabled = 1 AND next_run_at <= ?1 ORDER BY id").bind(now + late).fetch_all(&db).await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        want.iter_mut().filter(|w| *w == "twin").for_each(|w| w.push_str("-schedule"));
        assert_eq!(tick_at(&db, now + late).await, want, "at {late}");
        assert_eq!(tick_at(&db, now + late).await, Vec::<String>::new(), "never twice, at {late}");
        // Everything else waits for the time it had.
        for (id, next) in sqlx::query_as::<_, (String, Option<i64>)>("SELECT id, next_run_at FROM scheduled_runs_old WHERE enabled = 1 AND id != 'twin'").fetch_all(&db).await.unwrap() {
            let t = get(&db, &id).await.unwrap().unwrap();
            if want.contains(&id) {
                assert!(t.next_run_at.is_none_or(|n| n > now + late), "{id}");
                assert_eq!(t.enabled, t.config["repeat"] != "once", "one that runs once is over: {id}");
            } else {
                assert_eq!(t.next_run_at, next, "{id} at {late}");
            }
        }
    }
}

#[tokio::test]
async fn a_run_the_update_cut_off_says_so_once_and_one_cut_off_since_does_too() {
    let db = before(now_ts()).await;
    crate::db::MIGRATOR.run(&db).await.unwrap();
    schedule::note_cut_off(&db).await.unwrap();
    let error = |id: &'static str| { let db = db.clone(); async move { schedule::get(&db, id).await.unwrap().unwrap().last_error } };
    assert_eq!((error("cut-first").await.as_deref(), error("cut-again").await.as_deref(), error("went-fine").await), (Some(CUT_OFF), Some(CUT_OFF), None));
    let first = told(&db).await;
    schedule::note_cut_off(&db).await.unwrap();
    assert_eq!(told(&db).await, first, "said once");

    // One of the new version's: into the user's chat, so nothing carries it on, whatever `carry_on` says.
    let t = get_row(&db, "minutes-due").await.unwrap().unwrap();
    let (_, start) = record(&db, &t, vec![("s".into(), json!({}))], vec![], Mark::None, false, false).await.unwrap();
    claim(&db, &start[0], false).await.unwrap();
    sqlx::query("INSERT INTO chat_usage (chat_id, reported_cost_micros, updated_at) VALUES ('c', 900, 0)").execute(&db).await.unwrap();
    sqlx::query("UPDATE trigger_runs SET steps_log = json_set(steps_log, '$[0].chatId', 'c', '$[0].costBefore', 700), chat_id = 'c' WHERE id = ?1").bind(&start[0]).execute(&db).await.unwrap();
    let p = restart::pick_up(&db, &run_row(&db, &start[0]).await.unwrap()).await.unwrap();
    assert!(p.on.is_empty() && !p.asks);
    claim(&db, &start[0], false).await.unwrap();
    let run = run_row(&db, &start[0]).await.unwrap();
    assert_eq!((run.status.as_str(), run.error.as_deref(), run.cost_micros), ("failed", Some(CUT_OFF), 200), "only what it spent itself");
    // And as a schedule, which doesn't carry on.
    let (_, start) = record(&db, &t, vec![("s".into(), json!({}))], vec![], Mark::None, false, false).await.unwrap();
    claim(&db, &start[0], false).await.unwrap();
    close_cut_off(&db, &run_row(&db, &start[0]).await.unwrap(), true).await.unwrap();
    assert_eq!(error("minutes-due").await.as_deref(), Some(CUT_OFF));
}

#[tokio::test]
async fn a_schedule_waits_for_the_plan_and_says_what_it_skipped() {
    let db = db().await;
    let now = now_ts();
    schedule::upsert(&db, ScheduleInput { run_at: Some(now - 1), ..input("s") }).await.unwrap();
    let notice = || async { schedule::get(&db, "s").await.unwrap().unwrap().notice };
    let row = || async { get_row(&db, "s").await.unwrap().unwrap() };
    assert!(row().await.waits_for_plan(now) && !row().await.waits_for_plan(now - 2), "asked for once it is due");
    assert!(clock(&db, &row().await, now, false, Some("Waiting: the plan"), &[]).await.unwrap().is_none());
    assert_eq!((notice().await.as_deref(), get(&db, "s").await.unwrap().unwrap().next_run_at), (Some("Waiting: the plan"), Some(now - 1)), "still due");
    // It says why it came late, whether by a minute or by days.
    for later in [now, now + 60 * MIN] {
        let source = clock(&db, &row().await, later, false, None, &[]).await.unwrap().unwrap().0[0].0.clone();
        assert!(source.contains("the plan's limit") && !source.contains("closed"), "{source}");
        sqlx::query("UPDATE triggers SET notice = 'Waiting: the plan' WHERE id = 's'").execute(&db).await.unwrap();
    }
    // An automation's clock doesn't wait unless it is told to.
    let a = |c: Value| TriggerInput { kind: "schedule".into(), prompt: "p".into(), config: Some(c), ..Default::default() };
    let t = upsert(&db, a(json!({ "repeat": "interval", "intervalMinutes": 5, "runAt": now + MIN }))).await.unwrap();
    assert_eq!(t.next_run_at, Some(now + MIN), "an interval may start at a time");
    let told = get_row(&db, &t.id).await.unwrap().unwrap();
    assert!(!told.waits_for_plan(now + MIN));
    assert!(clock(&db, &told, now + MIN, false, Some("Waiting: the plan"), &[]).await.unwrap().is_some());
    // Going still: skipped, with a notice, and the next time that goes ahead clears it.
    let (what, _, mark) = clock(&db, &row().await, now, true, None, &[]).await.unwrap().unwrap();
    assert!(what.is_empty() && notice().await.unwrap().ends_with("the previous run was still going."));
    let day = chrono::TimeZone::timestamp_millis_opt(&Local, now).unwrap().format("on %a %-d %b").to_string();
    assert!(notice().await.unwrap().contains(&day), "it can stand there for days: {day}");
    record(&db, &row().await, vec![], vec![], mark, false, false).await.unwrap();
    assert!(clock_at(&db, "s", now + 6 * MIN).await.is_some());
    assert_eq!(notice().await, None);
    // Never over a deleted zone's.
    sqlx::query("UPDATE triggers SET notice = 'Its zone \"z\" was deleted, so it runs on the default zone.' WHERE id = 's'").execute(&db).await.unwrap();
    clock_at(&db, "s", now + 6 * MIN).await;
    assert!(notice().await.unwrap().starts_with("Its zone"));
}

#[tokio::test]
async fn a_clock_follows_the_time_zone_and_leaves_a_far_start_alone() {
    let db = db().await;
    let now = now_ts();
    schedule::upsert(&db, ScheduleInput { repeat: Some("daily".into()), time_of_day: Some("09:00".into()), ..input("d") }).await.unwrap();
    schedule::upsert(&db, ScheduleInput { run_at: Some(now + 9 * DAY), ..input("far") }).await.unwrap();
    let right = schedule::get(&db, "d").await.unwrap().unwrap().next_run_at;
    schedule::set_clock(&db, "d", right.map(|r| r + 5 * 3_600_000)).await.unwrap();
    assert!(clock_at(&db, "d", now).await.is_none() && clock_at(&db, "far", now).await.is_none());
    assert_eq!(schedule::get(&db, "d").await.unwrap().unwrap().next_run_at, right);
    assert_eq!(schedule::get(&db, "far").await.unwrap().unwrap().next_run_at, Some(now + 9 * DAY));
}

#[tokio::test]
async fn an_automation_runs_once_and_into_a_chat() {
    let db = db().await;
    let now = now_ts();
    let once = |at: i64, on: Option<bool>| TriggerInput { kind: "schedule".into(), prompt: "p".into(), config: Some(json!({ "repeat": "once", "runAt": at })), enabled: on, chat_id: Some("c".into()), ..Default::default() };
    assert!(upsert(&db, once(now - 10 * MIN, None)).await.unwrap_err().to_string().contains("already passed"));
    let off = upsert(&db, once(now - 10 * MIN, Some(false))).await.unwrap();
    assert!(set_enabled(&db, &off.id, true).await.unwrap_err().to_string().contains("already passed"));
    assert!(upsert(&db, TriggerInput { config: Some(json!({ "repeat": "once" })), ..once(0, None) }).await.is_err());
    let t = upsert(&db, once(now + MIN, None)).await.unwrap();
    assert_eq!((t.next_run_at, t.chat_id.as_deref()), (Some(now + MIN), Some("c")));
    assert!(tick_at(&db, now).await.is_empty());
    assert_eq!(tick_at(&db, now + MIN).await, [t.id.clone()]);
    let after = get(&db, &t.id).await.unwrap().unwrap();
    assert_eq!((after.enabled, after.next_run_at), (false, None));
    // An app that doesn't know the field leaves it; empty takes it out.
    let edit = |chat: Option<&str>| TriggerInput { id: Some(t.id.clone()), chat_id: chat.map(String::from), ..once(now + MIN, None) };
    assert_eq!(upsert(&db, edit(None)).await.unwrap().chat_id.as_deref(), Some("c"));
    assert_eq!(upsert(&db, edit(Some(""))).await.unwrap().chat_id, None);
    assert!(upsert(&db, edit(Some("nope"))).await.unwrap_err().to_string().contains("no chat nope"));
    // Its chat is deleted: an automation is switched off and says why, a schedule goes, as it always did.
    upsert(&db, TriggerInput { enabled: Some(true), ..edit(Some("c")) }).await.unwrap();
    schedule::upsert(&db, ScheduleInput { target: Some("chat".into()), chat_id: Some("c".into()), ..input("s") }).await.unwrap();
    sqlx::query("DELETE FROM chats WHERE id = 'c'").execute(&db).await.unwrap();
    let t = get(&db, &t.id).await.unwrap().unwrap();
    assert!(!t.enabled && t.notice.unwrap().contains("was deleted"));
    assert!(schedule::get(&db, "s").await.unwrap().is_none());
}

#[tokio::test]
async fn one_started_from_outside_never_goes_into_a_chat() {
    let db = db().await;
    let of = |kind: &str, chat: Option<&str>| TriggerInput { kind: kind.into(), prompt: "p".into(), unfinished: true, chat_id: chat.map(String::from), ..Default::default() };
    for kind in KINDS {
        let may = matches!(*kind, "schedule" | "folder");
        let made = upsert(&db, of(kind, Some("c"))).await;
        assert_eq!(made.is_ok(), may, "{kind}");
        assert_eq!(cannot_run(&db, kind, Some("c"), None).await.unwrap().is_none(), may, "{kind}, saved before");
        assert_eq!(cannot_run(&db, kind, None, Some("deleted")).await.unwrap(), Some(ZONE_GONE));
        if let Err(e) = made {
            assert!(e.to_string().contains(NEW_CHAT_ONLY), "{e}");
        }
        assert!(upsert(&db, TriggerInput { watch_chat_id: Some("c".into()), ..of(kind, None) }).await.unwrap().watch_chat_id.is_some());
    }
    // One that has a chat never becomes of such a kind, its chat named or left out; nor does one of such a kind get one.
    let clock = upsert(&db, of("schedule", Some("c"))).await.unwrap().id;
    let hook = upsert(&db, of("webhook", None)).await.unwrap().id;
    for (id, chat) in [(&clock, None), (&clock, Some("c")), (&hook, Some("c"))] {
        let e = upsert(&db, TriggerInput { id: Some(id.clone()), ..of("webhook", chat) }).await.unwrap_err().to_string();
        assert!(e.contains(NEW_CHAT_ONLY), "{e}");
    }
}

#[tokio::test]
async fn the_schedules_routes_touch_only_schedules_and_only_what_they_show() {
    let db = db().await;
    let auto = upsert(&db, TriggerInput { id: Some("a".into()), kind: "schedule".into(), prompt: "keep".into(), config: Some(json!({ "repeat": "interval", "intervalMinutes": 5 })), ..Default::default() }).await.unwrap();
    assert!(auto.id == "a" && !auto.as_schedule);
    assert!(matches!(schedule::upsert(&db, input("a")).await, Err(AppError::Conflict(_))));
    assert!(!schedule::delete(&db, "a").await.unwrap() && schedule::get(&db, "a").await.unwrap().is_none());
    assert_eq!(get(&db, "a").await.unwrap().unwrap().prompt, "keep");
    // Given a step and a cap as an automation, then changed by an app that knows neither.
    let s = schedule::upsert(&db, input("s")).await.unwrap();
    let steps = Some(vec![json!({ "type": "approval" })]);
    let as_auto = TriggerInput { id: Some("s".into()), kind: "schedule".into(), prompt: "p".into(), config: Some(json!({ "repeat": "interval", "intervalMinutes": 5, "waitForPlan": false })), steps, daily_cap_usd: Some(2.0), ..Default::default() };
    assert!(upsert(&db, as_auto).await.unwrap().as_schedule);
    schedule::upsert(&db, ScheduleInput { interval_minutes: None, repeat: Some("daily".into()), time_of_day: Some("08:00".into()), ..input("s") }).await.unwrap();
    let t = get(&db, "s").await.unwrap().unwrap();
    assert_eq!((t.steps.len(), t.daily_cap_usd, t.created_at), (1, Some(2.0), s.created_at));
    assert_eq!(t.config, json!({ "repeat": "daily", "timeOfDay": "08:00", "waitForPlan": false }));
}

// T297: an edit or a pause that lands between the clock reading a row and writing its mark.
#[tokio::test]
async fn an_edit_as_the_clock_fires_is_not_lost() {
    let db = db().await;
    let mk = |id: Option<String>, minutes: i64| TriggerInput { id, kind: "schedule".into(), prompt: "p".into(), config: Some(json!({ "repeat": "interval", "intervalMinutes": minutes })), ..Default::default() };
    let id = upsert(&db, mk(None, 5)).await.unwrap().id;
    let later = now_ts() + 3_600_000;
    let t = get_row(&db, &id).await.unwrap().unwrap();
    let (what, skipped, mark) = clock(&db, &t, later, false, None, &[]).await.unwrap().unwrap();
    upsert(&db, mk(Some(id.clone()), 600)).await.unwrap();
    let edited = get_row(&db, &id).await.unwrap().unwrap().state()["nextRunAt"].clone();
    let (ids, _) = record(&db, &get_row(&db, &id).await.unwrap().unwrap(), what, skipped, mark, false, false).await.unwrap();
    assert!(ids.is_empty(), "a run of the clock the edit replaced");
    assert_eq!(get_row(&db, &id).await.unwrap().unwrap().state()["nextRunAt"], edited, "the edit's clock stands");
}
