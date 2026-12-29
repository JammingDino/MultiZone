//! A watch (mail, GitHub, a calendar) that stops working: who hears of it, and how often. And a run that waits for the locked chat it adds to.
use super::*;

const MIN: i64 = 60_000;

/// Two watches on services on the internet, one of which is looked at: `w`.
async fn db() -> SqlitePool {
    std::env::set_var("MULTIZONE_SECRETS", "db");
    let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
    crate::db::MIGRATOR.run(&db).await.unwrap();
    for id in ["w", "other"] {
        let config = json!({ "icsUrl": format!("https://calendar.example.com/{id}.ics") });
        upsert(&db, TriggerInput { id: Some(id.into()), name: id.into(), kind: "calendar".into(), prompt: "p".into(), config: Some(config), ..Default::default() }).await.unwrap();
    }
    db
}
/// `w` failed so at `now`: is the owner told? Written down as `poll` does.
async fn fails(db: &SqlitePool, e: &str, now: i64) -> bool {
    let t = get_row(db, "w").await.unwrap().unwrap();
    let e = AppError::Other(e.into());
    sqlx::query("UPDATE triggers SET last_error = ?1, state = json_set(state, '$.failingSince', COALESCE(json_extract(state, '$.failingSince'), ?2)) WHERE id = 'w'").bind(e.to_string()).bind(now).execute(db).await.unwrap();
    outage(db, &t, &e, now).await.is_some()
}
async fn works(db: &SqlitePool, id: &str, at: i64) {
    sqlx::query("UPDATE triggers SET last_error = NULL, state = json_set(state, '$.lastPollAt', ?2, '$.failingSince', NULL) WHERE id = ?1").bind(id).bind(at).execute(db).await.unwrap();
    works_again(db, id).await.unwrap();
}
async fn lines(db: &SqlitePool) -> Vec<(String, String)> {
    sqlx::query_as("SELECT status, error FROM trigger_runs WHERE trigger_id = 'w' ORDER BY fired_at").fetch_all(db).await.unwrap()
}

#[tokio::test]
async fn a_watch_that_is_refused_is_told_of_once_an_outage() {
    let db = db().await;
    let now = now_ts();
    assert!(!fails(&db, "GitHub said 401 Unauthorized for o/r", now).await, "a minute later it is often over");
    assert!(fails(&db, "GitHub said 401 Unauthorized for o/r", now + MIN).await);
    for n in 2..50 {
        assert!(!fails(&db, if n % 2 == 0 { "GitHub said 503 for o/r" } else { "No GitHub token stored for this trigger." }, now + n * 5 * MIN).await, "{n}");
    }
    let [(status, error)] = &lines(&db).await[..] else { panic!() };
    assert_eq!((status.as_str(), error.as_str()), ("failed", "GitHub said 401 Unauthorized for o/r"));
    // Listed as a failed run is, but no run: it can't be tried again, and takes no place in the hour.
    let run = runs(&db, Some("w"), None, 5, true).await.unwrap().remove(0);
    assert!(run.event["leftOut"] == 0 && last_hour(&db, "w").await.unwrap() == 0);
    // It works again, and the next outage is another.
    works(&db, "w", now + 300 * MIN).await;
    let [(status, error)] = &lines(&db).await[..] else { panic!() };
    assert!(status == "skipped" && error.starts_with("GitHub said 401 Unauthorized for o/r. It has worked again since "), "{error}");
    assert!(!fails(&db, "GitHub said 401", now + 305 * MIN).await && fails(&db, "GitHub said 401", now + 306 * MIN).await);
    assert_eq!(lines(&db).await.len(), 2);
}

#[tokio::test]
async fn a_computer_that_is_offline_is_no_outage() {
    let db = db().await;
    let (now, e) = (now_ts(), "couldn't reach mail.example.com:993: failed to lookup address");
    for n in 0..600 {
        assert!(!fails(&db, e, now + n * 5 * MIN).await, "two days without a network: {n}");
    }
    // The network is back, for the other one at least: once is enough, and it says so once.
    let back = now + 3000 * MIN;
    works(&db, "other", back).await;
    assert!(fails(&db, e, back + MIN).await && !fails(&db, e, back + 6 * MIN).await);
    // The other's service is on this network: that says nothing of the internet.
    works(&db, "w", back + 10 * MIN).await;
    sqlx::query("UPDATE triggers SET config = json_object('icsUrl', 'http://192.168.1.9/a.ics') WHERE id = 'other'").execute(&db).await.unwrap();
    assert!(!fails(&db, e, back + 20 * MIN).await);
    works(&db, "other", back + 40 * MIN).await;
    assert!(!fails(&db, e, back + 41 * MIN).await);
    // A model on the internet that answered does.
    sqlx::raw_sql("INSERT INTO providers (id, name, base_url, created_at) VALUES ('p', 'P', 'https://api.example.com/v1', 0);
        INSERT INTO zones (id, name, provider_id, model, created_at, updated_at) VALUES ('z', 'Z', 'p', 'm', 0, 0);
        INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES ('c', 'c', 'z', 0, 0);").execute(&db).await.unwrap();
    sqlx::query("INSERT INTO chat_usage (chat_id, updated_at) VALUES ('c', ?1)").bind((back + 44 * MIN) / 1000).execute(&db).await.unwrap();
    assert!(fails(&db, e, back + 46 * MIN).await);
}

/// The words each watch has for a network that isn't there, a server that says nothing, and one that breaks off.
#[tokio::test]
async fn what_fails_on_the_way_is_known_from_a_refusal() {
    use crate::error::bad_net::{behind, ends, Net};
    let http = reqwest::Client::new();
    for at in ["http://127.0.0.1:9".to_string(), behind(Net::Hotel).await, behind(Net::Cut).await] {
        let e = ends(ics::poll(&http, &json!({ "icsUrl": format!("{at}/a.ics") }), &json!({}), now_ts())).await.err().unwrap();
        assert!(on_the_way(&e), "{e}");
    }
    let cfg = |port: u16| serde_json::from_value::<imap::ImapConfig>(json!({ "host": "127.0.0.1", "port": port, "username": "u", "tls": false })).unwrap();
    let silent = behind(Net::Silent).await.rsplit_once(':').unwrap().1.parse().unwrap();
    for port in [9, silent] {
        let e = ends(imap::poll(&cfg(port), "secret", None, 10)).await.err().unwrap();
        assert!(on_the_way(&e), "{e}");
    }
    assert!(on_the_way(&AppError::Http(http.get("http://127.0.0.1:9").send().await.unwrap_err())));
    for said in ["GitHub said 401 Unauthorized for o/r: Bad credentials", "GitHub said 502 Bad Gateway for o/r", "No app password stored for this trigger.", "Google refused to refresh the sign-in: invalid_grant"] {
        assert!(!on_the_way(&AppError::Other(said.into())), "{said}");
    }
}

/// Paths, runs and chats that end together at the limit: one of them says so.
#[tokio::test]
async fn it_is_paused_once() {
    let db = db().await;
    assert!(paused(&db, "w", "Paused: reached its limit").await && !paused(&db, "w", "Paused: reached its limit").await);
    set_enabled(&db, "w", true).await.unwrap();
    assert!(paused(&db, "w", "Paused: reached its limit").await, "on again, and at it again");
}

/// A schedule that adds to a locked chat: one run waits for it, whatever times pass, and goes on once.
#[tokio::test]
async fn a_run_for_a_locked_chat_waits_until_that_is_open() {
    use crate::chat_lock::{tests_support::open_session, KIND_CHAT};
    let db = db().await;
    sqlx::query("INSERT INTO chats (id, title, lock_kind, created_at, updated_at) VALUES ('watch-shut', 'x', ?1, 0, 0), ('watch-free', 'x', NULL, 0, 0)").bind(KIND_CHAT).execute(&db).await.unwrap();
    assert!(results::chat_holder(&db, "watch-free").await.is_some() && results::chat_holder(&db, "watch-shut").await.is_none());
    let input = TriggerInput { kind: "schedule".into(), prompt: "p".into(), chat_id: Some("watch-shut".into()), config: Some(json!({ "repeat": "interval", "intervalMinutes": 1 })), ..Default::default() };
    let t = upsert(&db, input).await.unwrap();
    let row = get_row(&db, &t.id).await.unwrap().unwrap();
    let (ids, _) = record(&db, &row, vec![("its time".into(), json!({}))], vec![], Mark::None, false, false).await.unwrap();
    let run = ids[0].clone();
    assert_eq!(claim(&db, &run, false).await.unwrap().1, vec![0]);
    assert!(!waits_for_its_chat(&db, &row).await);
    wait_for_chat(&db, &run, "watch-shut").await.unwrap();
    results::park(&run, Some(0));
    // Its text is that chat's now, and it is what unlocking wakes.
    assert!(waits_for_its_chat(&db, &row).await && results::hold_run(&db, &run).await.unwrap().is_none());
    assert!(results::ensure_run_unlocked(&db, &run).await.is_err());
    // Times that pass meanwhile start nothing, and are said once.
    for n in 0..3 {
        let now = now_ts() + (n + 1) * MIN;
        let (what, skipped, mark) = clock(&db, &get_row(&db, &t.id).await.unwrap().unwrap(), now, true, None, &[]).await.unwrap().unwrap();
        assert!(what.is_empty() && skipped.len() == (n == 0) as usize);
        record(&db, &row, what, skipped, mark, false, false).await.unwrap();
        sqlx::query("UPDATE triggers SET state = json_set(state, '$.nextRunAt', ?1) WHERE id = ?2").bind(now).bind(&t.id).execute(&db).await.unwrap();
    }
    let said: Vec<String> = sqlx::query_scalar("SELECT error FROM trigger_runs WHERE trigger_id = ?1 AND status = 'skipped'").bind(&t.id).fetch_all(&db).await.unwrap();
    assert_eq!(said, [STILL_LOCKED]);
    open_session("watch-shut");
    assert!(results::hold_run(&db, &run).await.unwrap().is_some() && results::chat_holder(&db, "watch-shut").await.is_some());
    assert_eq!((results::unpark(&run), results::unpark(&run)), (Some(Some(vec![0])), None), "once");
}
