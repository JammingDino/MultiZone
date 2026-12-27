//! An update loses nothing: databases of older versions through every migration since, the way back, and what a delete
//! takes with it.
use super::*;
use serde_json::json;
use std::collections::BTreeMap;

/// The newest migration of 0.23.11, the last version people have.
const LAST_RELEASE: i64 = 460;

fn up_to(version: i64) -> Migrator {
    Migrator { migrations: MIGRATOR.migrations.iter().filter(|m| m.version <= version).cloned().collect::<Vec<_>>().into(), ..Migrator::DEFAULT }
}
async fn memory() -> SqlitePool {
    let db = SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
    sqlx::query("PRAGMA foreign_keys = ON").execute(&db).await.unwrap();
    db
}
async fn count(db: &SqlitePool, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(db).await.unwrap()
}

/// A bit of everything a user of 0.23.11 may have.
const ROWS: &str = r##"
INSERT INTO providers (id, name, base_url, api_key, created_at) VALUES ('pr', 'Mine', 'http://localhost:1/v1', 'k', 1);
INSERT INTO zones (id, name, provider_id, model, created_at, updated_at) VALUES ('z', 'Base', 'pr', 'm', 1, 1), ('z2', 'Night', 'pr', 'm', 1, 1);
INSERT INTO projects (id, name, directory, created_at, updated_at) VALUES ('p', 'Pump', '/tmp/pump', 1, 1), ('p2', 'Other', NULL, 1, 1);
INSERT INTO tags (id, name, created_at, updated_at) VALUES ('tag', 'Work', 1, 1);
INSERT INTO chats (id, title, zone_id, project_id, created_at, updated_at) VALUES ('c', 'Seals', 'z', 'p', 1, 20), ('loose', 'Quick one', NULL, NULL, 2, 30);
INSERT INTO chats (id, title, parent_chat_id, created_at, updated_at) VALUES ('branch', 'Seals (branch)', 'c', 3, 3);
INSERT INTO chats (id, title, lock_kind, lock_hash, lock_public, lock_secret, sealed_title, created_at, updated_at) VALUES ('locked', 'Locked chat', 'chat', 'h', 'pub', 'sec', 'mzenc:v1:AAAA', 4, 4);
INSERT INTO messages (id, chat_id, role, content, created_at) VALUES
  ('m1', 'c', 'user', '[{"type":"text","text":"why does the gasket weep"}]', 10), ('m2', 'c', 'assistant', '[{"type":"text","text":"It is worn."}]', 11),
  ('m3', 'branch', 'user', '[{"type":"text","text":"and otherwise?"}]', 12), ('m4', 'locked', 'user', 'mzenc:v1:BBBB', 13);
INSERT INTO chat_tags (chat_id, tag_id) VALUES ('c', 'tag');
INSERT INTO memories (id, scope, scope_id, origin_chat_id, content, created_at, updated_at) VALUES ('mem', 'global', NULL, 'c', 'likes tea', 1, 1), ('memc', 'chat', 'c', 'c', 'the pump is old', 1, 1);
INSERT INTO plans (id, chat_id, title, steps, created_at, updated_at) VALUES ('plan', 'c', 'Fix it', '[{"title":"Open","status":"pending"}]', 1, 1);
INSERT INTO context_pins (id, chat_id, note, created_at) VALUES ('note', 'c', 'keep this', 1);
INSERT INTO session_events (id, chat_id, kind, label, created_at) VALUES ('ev', 'c', 'turn_start', '', 1);
INSERT INTO chat_usage (chat_id, requests, input_tokens, output_tokens, updated_at) VALUES ('c', 3, 900, 80, 1);
INSERT INTO usage_daily (day, provider_id, zone_id, model, requests, input_tokens) VALUES ('2026-12-01', 'pr', 'z', 'm', 3, 900);
INSERT INTO boards (id, title, project_id, items, pages, created_at, updated_at) VALUES
  ('b', 'Workshop', 'p', '[{"t":"stroke","c":"ink","w":2,"p":[1,2,0.5,3,4,0.5]},{"t":"chat","chat":"c","x":1,"y":1,"w":300,"h":200},{"t":"text","id":"nb-0","nb":"nb","pg":"nb-summary","x":0,"y":0,"s":"Meeting","c":"ink","size":30}]',
   '[{"id":"p1","name":""},{"id":"nb-summary","name":"Summary"},{"id":"nb-transcript","name":"Transcript"}]', 1, 40),
  ('b2', 'Empty', NULL, '[]', '[]', 1, 1);
INSERT INTO board_versions (id, board_id, created_at, label, items) VALUES ('v', 'b', 1, 'before', '[]');
INSERT INTO board_blobs (board_id, hash, data) VALUES ('b', 'abc', 'data:image/png;base64,AA');
INSERT INTO board_audio (board_id, mime, ms, src, created_at) VALUES ('b', 'audio/webm', 5, 'data:audio/webm;base64,AA', 1);
INSERT INTO notebooks (id, board_id, title, status, has_audio, segments, speakers, summary, entries, created_at, updated_at) VALUES
  ('nb', 'b', 'Meeting', 'ready', 1, '[{"start":0,"end":900,"speaker":0,"text":"The seals leak."}]', '{"0":"Ana"}', '{"summary":"Seals."}', '[]', 1, 1);
INSERT INTO notebook_photos (id, notebook_id, src) VALUES ('ph', 'nb', 'data:image/png;base64,AA');
INSERT INTO reminders (id, title, due_at, board_id, notebook_id, created_at, updated_at) VALUES ('r', 'Order seals', 99, 'b', 'nb', 1, 1), ('r2', 'Tea', 99, NULL, NULL, 1, 1);
INSERT INTO reminders_fired (reminder_id, fired_at) VALUES ('r', 5);
INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, lead_zone_id, lead_chat_id, board_id, status, created_at, updated_at) VALUES ('g', 'New seals', 'd', '/tmp/pump', 'main', 'goal/g', 'z', 'loose', 'b', 'done', 1, 1);
INSERT INTO goal_items (id, goal_id, position, title, created_at, updated_at) VALUES ('gi', 'g', 0, 'Measure', 1, 1);
INSERT INTO goal_cards (id, goal_id, item_id, kind, title, rating, created_at) VALUES ('gc', 'g', 'gi', 'result', 'Done', 8, 1);
INSERT INTO triggers (id, name, kind, zone_id, project_id, prompt, config, steps, enabled, created_at, updated_at) VALUES ('auto', 'On file', 'webhook', 'z2', 'p', 'read it', '{"public":false}', '[]', 1, 1, 1);
INSERT INTO trigger_runs (id, trigger_id, fired_at, finished_at, source, status, step, chat_id) VALUES ('run', 'auto', 5, 6, 'a call', 'done', 1, 'loose');
INSERT INTO scheduled_runs (id, name, prompt, target, chat_id, zone_id, repeat, interval_minutes, next_run_at, enabled, created_at, updated_at) VALUES
  ('s-chat', 'Into it', 'go', 'chat', 'c', NULL, 'interval', 30, 99, 1, 1, 1), ('s-new', 'Fresh', 'go', 'new_chat', NULL, 'z2', 'daily', NULL, 99, 0, 1, 1);
INSERT INTO asks_first (chat_id, lasts) VALUES ('loose', 1);
INSERT INTO settings (key, value) VALUES ('app_settings', '{"theme":"dark","somethingNew":[1,2]}');
"##;

async fn at_last_release() -> SqlitePool {
    let db = memory().await;
    up_to(LAST_RELEASE).run(&db).await.unwrap();
    sqlx::raw_sql(ROWS).execute(&db).await.unwrap();
    db
}

type Dump = BTreeMap<String, (Vec<String>, Vec<String>)>;
/// Every row of every table: by the columns `was` had, or by all.
async fn dump(db: &SqlitePool, was: Option<&Dump>) -> Dump {
    let tables: Vec<String> = sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite%' AND name NOT LIKE '%\\_fts\\_%' ESCAPE '\\' AND name NOT LIKE '\\_sqlx%' ESCAPE '\\'").fetch_all(db).await.unwrap();
    let mut out = Dump::new();
    for t in tables {
        let name = t.trim_end_matches("_old").to_string();
        let cols: Vec<String> = match was {
            Some(d) => match d.get(&name) { Some((c, _)) => c.clone(), None => continue },
            None => sqlx::query_scalar("SELECT name FROM pragma_table_info(?1)").bind(&t).fetch_all(db).await.unwrap(),
        };
        let row = cols.iter().map(|c| format!("quote(\"{c}\")")).collect::<Vec<_>>().join(" || ',' || ");
        let mut rows: Vec<String> = sqlx::query_scalar(&format!("SELECT {row} FROM \"{t}\"")).fetch_all(db).await.unwrap();
        rows.sort();
        out.insert(name, (cols, rows));
    }
    out
}

#[tokio::test]
async fn everything_of_the_last_release_comes_through_unchanged() {
    let db = at_last_release().await;
    let was = dump(&db, None).await;
    let filled = was.values().filter(|(_, r)| !r.is_empty()).count();
    assert!(filled > 28, "{filled} tables have rows");
    MIGRATOR.run(&db).await.unwrap();
    let is = dump(&db, Some(&was)).await;
    for (t, (_, rows)) in &was {
        let now = &is[t].1;
        // The two schedules are automations now; the rest is as it was, the change log too (nothing is synced again for it).
        assert!(rows.iter().all(|r| now.contains(r)) && now.len() == rows.len() + if t == "triggers" { 2 } else { 0 }, "{t}: {rows:?}\nis now {now:?}");
    }
    assert_eq!(count(&db, "SELECT (SELECT COUNT(*) FROM pins) + (SELECT COUNT(archived_at) + COUNT(edited_at) FROM chats) + (SELECT COUNT(archived_at) FROM projects) + (SELECT SUM(carded) FROM notebooks) + (SELECT COUNT(drawn_at) FROM boards)").await, 0);
    let places: Vec<(String, i64)> = crate::commands::boards::list(&db, None).await.unwrap().into_iter().map(|b| (b.id, b.drawn_at)).collect();
    assert_eq!(places, [("b".to_string(), 40), ("b2".to_string(), 1)], "each board where it was");
    assert_eq!(count(&db, "SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH 'gasket'").await, 1);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM scheduled_runs").await, 2);
    let broken: Vec<String> = sqlx::query_scalar("SELECT \"table\" FROM pragma_foreign_key_check").fetch_all(&db).await.unwrap();
    assert!(broken.is_empty(), "{broken:?}");
    // Its notebook gets its card, and what is drawn on the board stays.
    let out = crate::notebook::card_in(&db, "nb", &json!({ "once": true })).await.unwrap();
    assert_eq!(out["item"]["keep"]["title"], "Meeting");
    let items = crate::commands::boards::get(&db, "b").await.unwrap().items.unwrap();
    assert_eq!(items.as_array().unwrap().iter().map(|i| i["t"].as_str().unwrap()).collect::<Vec<_>>(), ["stroke", "chat", "text", "notebook"]);
}

/// From the first version there was, and from some between.
#[tokio::test]
async fn a_much_older_database_comes_through_too() {
    for start in [1, 5, 28, 48, 89, 120, 300] {
        let db = memory().await;
        up_to(start).run(&db).await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO providers (id, name, base_url, api_key, created_at) VALUES ('pr', 'Mine', 'http://localhost:1/v1', 'k', 1);
             INSERT INTO zones (id, name, provider_id, model, system_prompt, temperature, created_at, updated_at) VALUES ('z', 'Base', 'pr', 'm', 'Be brief.', 0.3, 1, 1);
             INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES ('c', 'Seals', 'z', 1, 2);
             INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m1', 'c', 'user', '[{\"type\":\"text\",\"text\":\"why does the gasket weep\"}]', 10), ('m2', 'c', 'assistant', 'plain words', 11);
             INSERT INTO attachments (id, message_id, chat_id, file_name, file_type, storage_path, created_at) VALUES ('a', 'm1', 'c', 'a.txt', 'text', '/tmp/a.txt', 1);
             INSERT INTO settings (key, value) VALUES ('mine', 'kept')",
        )
        .execute(&db)
        .await
        .unwrap();
        if start >= 48 {
            sqlx::query("INSERT INTO scheduled_runs (id, name, prompt, target, chat_id, repeat, interval_minutes, next_run_at, enabled, created_at, updated_at) VALUES ('s', 'S', 'go', 'chat', 'c', 'interval', 30, 99, 1, 1, 1)").execute(&db).await.unwrap();
        }
        let was = dump(&db, None).await;
        MIGRATOR.run(&db).await.unwrap_or_else(|e| panic!("from {start}: {e}"));
        let is = dump(&db, Some(&was)).await;
        for t in ["providers", "chats", "messages", "attachments", "settings"] {
            assert_eq!(is[t].1, was[t].1, "{t}, from {start}");
        }
        assert_eq!(count(&db, "SELECT COUNT(*) FROM zones WHERE name = 'Base' AND system_prompt = 'Be brief.' AND provider_id = 'pr'").await, 1, "from {start}");
        if start < 28 {
            assert_eq!(count(&db, "SELECT COUNT(*) FROM zones WHERE temperature_override = 0.3").await, 1, "from {start}");
        }
        assert_eq!(count(&db, "SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH 'gasket'").await, 1, "from {start}");
        assert_eq!(count(&db, "SELECT COUNT(*) FROM scheduled_runs WHERE chat_id = 'c' AND next_run_at = 99 AND enabled = 1").await, i64::from(start >= 48), "from {start}");
    }
}

/// The version before refuses what this one has opened, and the copy from before the update opens in it, with everything.
#[tokio::test]
async fn the_way_back_has_everything_from_before_the_update() {
    let dir = tempfile::tempdir().unwrap();
    let (file, copy) = (dir.path().join("multizone.db"), dir.path().join("multizone.db-before-upgrade"));
    let open = |f: &Path| SqlitePoolOptions::new().max_connections(1).connect_with(SqliteConnectOptions::new().filename(f).create_if_missing(true).journal_mode(sqlx::sqlite::SqliteJournalMode::Wal));
    let db = open(&file).await.unwrap();
    up_to(LAST_RELEASE).run(&db).await.unwrap();
    sqlx::raw_sql(ROWS).execute(&db).await.unwrap();
    let was = dump(&db, None).await;
    db.close().await;

    init(dir.path()).await.unwrap().close().await;
    let db = open(&file).await.unwrap();
    assert!(count(&db, "SELECT MAX(version) FROM _sqlx_migrations").await > LAST_RELEASE);
    assert!(up_to(LAST_RELEASE).run(&db).await.is_err(), "an older app never writes in it");
    db.close().await;

    for f in ["multizone.db", "multizone.db-wal", "multizone.db-shm"] {
        let _ = std::fs::remove_file(dir.path().join(f));
    }
    std::fs::rename(&copy, &file).unwrap();
    let db = open(&file).await.unwrap();
    up_to(LAST_RELEASE).run(&db).await.unwrap();
    assert_eq!(dump(&db, None).await, was);
    db.close().await;
    init(dir.path()).await.unwrap().close().await; // and forward again
    assert!(copy.exists());
}

/// What each delete takes with it, and leaves.
#[tokio::test]
async fn a_delete_takes_what_is_its_own_and_nothing_else() {
    let filled = || async {
        let db = at_last_release().await;
        MIGRATOR.run(&db).await.unwrap();
        for (kind, id) in [("chat", "c"), ("chat", "loose"), ("board", "b")] {
            crate::pins::set(&db, kind, id, true).await.unwrap();
        }
        crate::archive::set_chat(&db, "loose", true).await.unwrap();
        crate::notebook::card_in(&db, "nb", &json!({ "once": true })).await.unwrap();
        sqlx::query("INSERT INTO usage_daily_chat (day, chat_id, provider_id, model, input_tokens) VALUES (date('now', 'localtime'), 'c', 'pr', 'm', 50)").execute(&db).await.unwrap();
        db
    };
    // What each table has fewer of, and which rows of the rest changed.
    let lost = |was: &Dump, is: &Dump| was.iter().filter(|(t, (_, r))| *t != "sync_log" && is[*t].1.len() < r.len()).map(|(t, (_, r))| format!("{t} {}", r.len() - is[t].1.len())).collect::<Vec<_>>();

    // A board: its notebooks, their to-dos and its pin; the chats on it stay, and its goal.
    let db = filled().await;
    let was = dump(&db, None).await;
    crate::commands::boards::delete(&db, "b").await.unwrap();
    let is = dump(&db, Some(&was)).await;
    // The card moved a version aside: two of them.
    assert_eq!(lost(&was, &is), ["board_audio 1", "board_blobs 1", "board_versions 2", "boards 1", "notebook_photos 1", "notebooks 1", "pins 1", "reminders 1", "reminders_fired 1"]);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM goals WHERE board_id IS NULL").await, 1);

    // A chat: its own memory, its schedule and its pin; its branch and what it cost stay.
    let db = filled().await;
    let was = dump(&db, None).await;
    sqlx::query("DELETE FROM chats WHERE id = 'c'").execute(&db).await.unwrap();
    crate::commands::chats::after_delete(&db, "c").await;
    let is = dump(&db, Some(&was)).await;
    assert_eq!(lost(&was, &is), ["chat_tags 1", "chats 1", "context_pins 1", "memories 1", "messages 2", "messages_fts 2", "pins 1", "plans 1", "scheduled_runs 1", "session_events 1", "triggers 1"]);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM chats WHERE id = 'branch' AND parent_chat_id IS NULL").await, 1);
    let cost = crate::usage_history::by_project(&db, Some(1)).await.unwrap();
    assert_eq!((cost["projects"][0]["projectId"].clone(), cost["projects"][0]["tokens"].clone()), (json!(null), json!(50)), "still counted, in no project");

    // A project (its chats kept): nothing but its row; an archived chat stays archived.
    let db = filled().await;
    let was = dump(&db, None).await;
    crate::commands::projects::remove_row(&db, "p").await.unwrap();
    assert_eq!(lost(&was, &dump(&db, Some(&was)).await), ["projects 1"]);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM chats WHERE archived_at IS NOT NULL").await, 1);
    assert_eq!(count(&db, "SELECT (SELECT COUNT(project_id) FROM chats) + (SELECT COUNT(project_id) FROM boards) + (SELECT COUNT(project_id) FROM triggers)").await, 0);

    // A zone: its row; the schedule on it says so.
    let db = filled().await;
    let was = dump(&db, None).await;
    crate::commands::zones::delete_zone_in(&db, "z2").await.unwrap();
    assert_eq!(lost(&was, &dump(&db, Some(&was)).await), ["zones 1"]);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM scheduled_runs WHERE id = 's-new' AND zone_id IS NULL AND notice LIKE '%Night%'").await, 1);

    // A goal: its steps and results; its chat and its board stay.
    let db = filled().await;
    let was = dump(&db, None).await;
    sqlx::query("DELETE FROM goals WHERE id = 'g'").execute(&db).await.unwrap();
    assert_eq!(lost(&was, &dump(&db, Some(&was)).await), ["goal_cards 1", "goal_items 1", "goals 1"]);
}

/// Every index, trigger and table there is but the messages', as SQLite keeps them.
async fn schema(db: &SqlitePool) -> Vec<(String, String, Option<String>)> {
    sqlx::query_as("SELECT type, name, sql FROM sqlite_master WHERE name != 'messages' ORDER BY type, name").fetch_all(db).await.unwrap()
}
async fn check(db: &SqlitePool) {
    assert_eq!(sqlx::query_scalar::<_, String>("PRAGMA integrity_check").fetch_all(db).await.unwrap(), ["ok"]);
    let broken: Vec<String> = sqlx::query_scalar("SELECT \"table\" FROM pragma_foreign_key_check").fetch_all(db).await.unwrap();
    assert!(broken.is_empty(), "{broken:?}");
}

/// Migration 800, on a file as the app has it: several connections open, foreign keys on.
#[tokio::test]
async fn a_side_answer_keeps_its_zone_when_the_zone_is_deleted() {
    const BEFORE: i64 = 799;
    const SQL: &str = "SELECT sql FROM sqlite_master WHERE name = 'messages'";
    for (start, crlf) in [(0, false), (1, false), (6, true), (7, false), (300, true), (LAST_RELEASE, false), (BEFORE, true)] {
        let dir = tempfile::tempdir().unwrap();
        let open = || SqliteConnectOptions::new().filename(dir.path().join("multizone.db")).create_if_missing(true).foreign_keys(true).journal_mode(sqlx::sqlite::SqliteJournalMode::Wal);
        let db = SqlitePoolOptions::new().max_connections(3).connect_with(open()).await.unwrap();
        // A database whose first migrations ran on a computer that ends its lines the other way.
        let mut first = up_to(start);
        if crlf {
            for m in first.migrations.to_mut() {
                m.sql = m.sql.replace("\r\n", "\n").replace('\n', "\r\n").into();
                m.checksum = sha384(&m.sql).into();
            }
        }
        first.run(&db).await.unwrap();
        if start > 0 {
            assert_eq!(sqlx::query_scalar::<_, String>(SQL).fetch_one(&db).await.unwrap().contains("\r\n"), crlf);
        }
        repair_line_ending_checksums(&db).await.unwrap();
        up_to(BEFORE).run(&db).await.unwrap();
        sqlx::raw_sql(
            r#"INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('main', 'Main', 'm', 1, 1), ('side', 'Side', 'm', 1, 1);
             INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES ('c', 'Seals', 'main', 1, 2);
             INSERT INTO messages (id, chat_id, role, content, zone_id, consult_id, created_at) VALUES
               ('q', 'c', 'user', '[{"type":"text","text":"why does the gasket weep"}]', NULL, NULL, 10),
               ('own', 'c', 'assistant', '[{"type":"text","text":"a worn spring"}]', NULL, NULL, 11),
               ('beside', 'c', 'assistant', '[{"type":"text","text":"a tired flange"}]', 'side', NULL, 12),
               ('asked', 'c', 'assistant', '[{"type":"text","text":"a loose bolt"}]', 'side', 'main.k', 13);"#,
        )
        .execute(&db)
        .await
        .unwrap();
        // Two more connections, which have read the schema as it was.
        let mut others = (db.acquire().await.unwrap(), db.acquire().await.unwrap());
        for c in [&mut others.0, &mut others.1] {
            sqlx::query("SELECT zone_id FROM messages").fetch_all(&mut **c).await.unwrap();
        }
        let (was, text, others_were) = (dump(&db, None).await, sqlx::query_scalar::<_, String>(SQL).fetch_one(&db).await.unwrap(), schema(&db).await);

        up_to(800).run(&db).await.unwrap_or_else(|e| panic!("from {start}: {e}"));
        assert_eq!(dump(&db, None).await, was, "from {start}");
        assert_eq!(schema(&db).await, others_were, "every index and trigger, from {start}");
        let now: String = sqlx::query_scalar(SQL).fetch_one(&db).await.unwrap();
        assert_eq!(now, text.replace(" REFERENCES zones(id) ON DELETE SET NULL", ""));
        assert_eq!(now.len() + " REFERENCES zones(id) ON DELETE SET NULL".len(), text.len());
        let keys: Vec<String> = sqlx::query_scalar("SELECT \"table\" FROM pragma_foreign_key_list('messages')").fetch_all(&db).await.unwrap();
        assert_eq!(keys, ["chats"]);
        check(&db).await;

        // Each of the others knows too: the delete on one, the writes on the other.
        sqlx::query("DELETE FROM zones WHERE id = 'side'").execute(&mut *others.0).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, zone_id, created_at) VALUES ('late', 'c', 'assistant', '[{\"type\":\"text\",\"text\":\"a late gasket\"}]', 'side', 14)").execute(&mut *others.1).await.unwrap();
        assert!(sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('no', 'no chat', 'user', '[]', 1)").execute(&mut *others.1).await.is_err());
        drop(others);
        let ids = |sql: &'static str| sqlx::query_scalar::<_, String>(sql).fetch_all(&db);
        assert_eq!(ids("SELECT id FROM messages WHERE zone_id IS NULL ORDER BY created_at").await.unwrap(), ["q", "own"], "the chat's own is what it was");
        assert_eq!(ids("SELECT id FROM messages WHERE zone_id = 'side' ORDER BY created_at").await.unwrap(), ["beside", "asked", "late"]);

        // The search index goes on following.
        let found = |w: &'static str| sqlx::query_scalar::<_, String>("SELECT m.id FROM messages_fts f JOIN messages m ON m.rowid = f.rowid WHERE messages_fts MATCH ?1 ORDER BY m.created_at").bind(w).fetch_all(&db);
        assert_eq!(found("gasket").await.unwrap(), ["q", "late"]);
        sqlx::query("UPDATE messages SET content = '[{\"type\":\"text\",\"text\":\"a new washer\"}]' WHERE id = 'late'").execute(&db).await.unwrap();
        assert_eq!((found("gasket").await.unwrap(), found("washer").await.unwrap()), (vec!["q".to_string()], vec!["late".to_string()]));
        sqlx::query("DELETE FROM messages WHERE id = 'late'").execute(&db).await.unwrap();
        assert!(found("washer").await.unwrap().is_empty());
        MIGRATOR.run(&db).await.unwrap();
        sqlx::query("DELETE FROM chats WHERE id = 'c'").execute(&db).await.unwrap();
        assert_eq!((count(&db, "SELECT COUNT(*) FROM messages").await, count(&db, "SELECT COUNT(*) FROM messages_fts").await), (0, 0), "a chat still takes its messages with it");
        check(&db).await;
    }
}

/// Text that is not what every version wrote: the upgrade stops, and the database is as it was.
#[tokio::test]
async fn an_unknown_messages_table_is_left_alone() {
    let db = memory().await;
    up_to(799).run(&db).await.unwrap();
    sqlx::raw_sql("PRAGMA writable_schema = ON; UPDATE sqlite_schema SET sql = replace(sql, 'REFERENCES zones(id)', 'REFERENCES  zones(id)') WHERE name = 'messages'; PRAGMA writable_schema = RESET").execute(&db).await.unwrap();
    let all = || async { sqlx::query_scalar::<_, String>("SELECT group_concat(name || COALESCE(sql, '')) FROM sqlite_master").fetch_one(&db).await.unwrap() };
    let was = all().await;
    let said = up_to(800).run(&db).await.unwrap_err().to_string();
    assert!(said.contains("CHECK constraint failed"), "{said}");
    assert_eq!(all().await, was);
    assert_eq!(count(&db, "SELECT MAX(version) FROM _sqlx_migrations").await, 790);
    // The schema can't be written by hand after it either.
    assert!(sqlx::query("UPDATE sqlite_schema SET sql = sql").execute(&db).await.is_err());
    check(&db).await;
}
