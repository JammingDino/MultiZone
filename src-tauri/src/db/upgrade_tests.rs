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

/// Chats as a version before 800 left them once `gone` and `gone2` were deleted. Each other chat has one kind of row that looks like a
/// side answer of `gone` (no zone, and its time inside a turn of that zone's) and is not one, or can't be told.
const BLANKED: &str = r#"
INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('main', 'Main', 'm', 1, 1), ('keep', 'Keep', 'm', 1, 1), ('gone', 'Gone', 'm', 1, 1), ('gone2', 'Gone too', 'm', 1, 1);
INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES ('c', 'C', 'main', 1, 1), ('branch', 'B', 'main', 1, 1), ('imported', 'I', NULL, 1, 1), ('old', 'O', 'main', 1, 1),
  ('synced', 'S', 'main', 1, 1), ('cut', 'U', 'main', 1, 1), ('after', 'A', 'main', 1, 1), ('kept', 'K', 'main', 1, 1), ('twice', 'T', 'main', 1, 1), ('sealed', 'L', 'main', 1, 1), ('bare', 'E', 'main', 1, 1);
INSERT INTO imported_chats (source, external_id, chat_id, imported_at) VALUES ('chatgpt', 'x', 'imported', 1);

-- Before 012 a main answer had neither id; its clock ran ahead. So had a chat read from a file without a zone.
INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('old-q', 'old', 'user', '[]', 90), ('old-main', 'old', 'assistant', '[]', 105);

INSERT INTO messages (id, chat_id, role, content, created_at) SELECT id || '-q1', id, 'user', '[]', 100 FROM chats WHERE id NOT IN ('branch', 'bare');
INSERT INTO session_events (id, chat_id, turn_id, zone_id, kind, label, created_at) SELECT id || '-s', id, id || '-t', CASE id WHEN 'kept' THEN 'keep' ELSE 'gone' END, 'turn_start', '', 101 FROM chats WHERE id != 'branch';
INSERT INTO session_events (id, chat_id, turn_id, zone_id, kind, label, created_at) SELECT id || '-e', id, id || '-t', CASE id WHEN 'kept' THEN 'keep' ELSE 'gone' END, CASE id WHEN 'after' THEN 'turn_error' ELSE 'turn_end' END, '', 120 FROM chats WHERE id NOT IN ('branch', 'cut');

INSERT INTO messages (id, chat_id, role, content, tool_calls, tool_call_id, zone_id, active_zone_id, consult_id, created_at) VALUES
  -- Round 1: the main one with a call, `gone` with a call, `keep` too, and an ask_zone answer with its own.
  ('main1', 'c', 'assistant', '[]', '[{"id":"k1","type":"function","function":{"name":"read","arguments":"{}"}}]', NULL, NULL, 'main', NULL, 102),
  ('gone1', 'c', 'assistant', '[]', '[{"id":"k2","type":"function","function":{"name":"read","arguments":"{}"}},{"id":"k3","type":"function","function":{"name":"read","arguments":"{}"}}]', NULL, 'gone', NULL, NULL, 103),
  ('keep1', 'c', 'assistant', '[]', '[{"id":"k4","type":"function","function":{"name":"read","arguments":"{}"}}]', NULL, 'keep', NULL, NULL, 103),
  ('main1-r', 'c', 'tool', '[]', NULL, 'k1', NULL, NULL, NULL, 104),
  ('gone1-r2', 'c', 'tool', '[]', NULL, 'k2', 'gone', NULL, NULL, 104),
  ('gone1-r3', 'c', 'tool', '[]', NULL, 'k3', 'gone', NULL, NULL, 105),
  ('keep1-r', 'c', 'tool', '[]', NULL, 'k4', 'keep', NULL, NULL, 105),
  ('asked1', 'c', 'assistant', '[]', '[{"id":"k5","type":"function","function":{"name":"read","arguments":"{}"}}]', NULL, 'gone2', NULL, 'main.k', 106),
  ('asked1-r', 'c', 'tool', '[]', NULL, 'k5', 'gone2', NULL, 'main.k', 107),
  ('asked2', 'c', 'assistant', '[]', NULL, NULL, 'gone2', NULL, 'main.k', 108),
  ('asked-unlogged', 'c', 'assistant', '[]', NULL, NULL, 'gone2', NULL, 'main.unlogged', 108),
  ('added', 'c', 'user', '[]', NULL, NULL, NULL, NULL, NULL, 109),
  ('main2', 'c', 'assistant', '[]', NULL, NULL, NULL, 'main', NULL, 110),
  ('note', 'c', 'system', '[]', NULL, NULL, NULL, NULL, NULL, 110),
  ('gone2', 'c', 'assistant', '[]', NULL, NULL, 'gone', NULL, NULL, 111),
  ('keep2', 'c', 'assistant', '[]', NULL, NULL, 'keep', NULL, NULL, 112),
  -- Round 2: both deleted zones at once.
  ('c-q2', 'c', 'user', '[]', NULL, NULL, NULL, NULL, NULL, 200),
  ('both-gone', 'c', 'assistant', '[]', NULL, NULL, 'gone', NULL, NULL, 210),
  ('main3', 'c', 'assistant', '[]', NULL, NULL, NULL, 'main', NULL, 215),
  ('both-gone2', 'c', 'assistant', '[]', NULL, NULL, 'gone2', NULL, NULL, 220),
  -- A copy has no log of its own; the consult's id says enough.
  ('branch-q1', 'branch', 'user', '[]', NULL, NULL, NULL, NULL, NULL, 100),
  ('branch-gone', 'branch', 'assistant', '[]', NULL, NULL, 'gone', NULL, NULL, 111),
  ('branch-asked', 'branch', 'assistant', '[]', NULL, NULL, 'gone2', NULL, 'main.k', 108),
  -- Read from an export of a chat without a zone.
  ('imported-main', 'imported', 'assistant', '[]', NULL, NULL, NULL, NULL, NULL, 105),
  -- A turn a crash cut off, with no end in the log.
  ('cut-gone', 'cut', 'assistant', '[]', NULL, NULL, 'gone', NULL, NULL, 105),
  -- After the turn failed, and just inside it.
  ('after-in', 'after', 'assistant', '[]', NULL, NULL, 'gone', NULL, NULL, 120),
  ('after-out', 'after', 'assistant', '[]', NULL, NULL, 'gone', NULL, NULL, 121),
  -- Only a zone that is still here was answering.
  ('kept-one', 'kept', 'assistant', '[]', NULL, NULL, NULL, NULL, NULL, 105),
  -- A provider that numbers its calls: whose result is whose can't be told.
  ('twice-main', 'twice', 'assistant', '[]', '[{"id":"call_0","type":"function","function":{"name":"read","arguments":"{}"}}]', NULL, NULL, 'main', NULL, 102),
  ('twice-gone', 'twice', 'assistant', '[]', '[{"id":"call_0","type":"function","function":{"name":"read","arguments":"{}"}}]', NULL, 'gone', NULL, NULL, 103),
  ('twice-r1', 'twice', 'tool', '[]', NULL, 'call_0', NULL, NULL, NULL, 104),
  ('twice-r2', 'twice', 'tool', '[]', NULL, 'call_0', 'gone', NULL, NULL, 105),
  ('twice-end', 'twice', 'assistant', '[]', NULL, NULL, 'gone', NULL, NULL, 110),
  -- A locked chat.
  ('sealed-gone', 'sealed', 'assistant', 'mzenc:v1:AA', 'mzenc:v1:BB', NULL, 'gone', NULL, NULL, 103),
  ('sealed-r', 'sealed', 'tool', 'mzenc:v1:AA', NULL, 'k9', 'gone', NULL, NULL, 104),
  ('sealed-end', 'sealed', 'assistant', 'mzenc:v1:AA', NULL, NULL, 'gone', NULL, NULL, 110),
  -- Its question was deleted.
  ('bare-gone', 'bare', 'assistant', '[]', NULL, NULL, 'gone', NULL, NULL, 105);
INSERT INTO session_events (id, chat_id, turn_id, zone_id, kind, label, created_at) VALUES
  ('m-s', 'c', 'c-m', NULL, 'turn_start', '', 101), ('m-e', 'c', 'c-m', NULL, 'turn_end', '', 112),
  ('k-s', 'c', 'c-k', 'keep', 'turn_start', '', 101), ('k-e', 'c', 'c-k', 'keep', 'turn_end', '', 113),
  ('a-s', 'c', 'c-a', 'gone2~main.k', 'turn_start', '', 105), ('a-e', 'c', 'c-a', 'gone2~main.k', 'turn_end', '', 109),
  ('b1-s', 'c', 'c-b1', 'gone', 'turn_start', '', 201), ('b2-s', 'c', 'c-b2', 'gone2', 'turn_start', '', 201),
  ('b1-e', 'c', 'c-b1', 'gone', 'turn_end', '', 211), ('b2-e', 'c', 'c-b2', 'gone2', 'cancelled', '', 221);

-- Two deleted zones at once, with several steps each; then stopped together; then one that a crash left without an ending.
INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES ('two', 'W', 'main', 1, 1);
INSERT INTO messages (id, chat_id, role, content, tool_calls, tool_call_id, zone_id, created_at) VALUES
  ('two-q1', 'two', 'user', '[]', NULL, NULL, NULL, 100),
  ('two-b1', 'two', 'assistant', '[]', '[{"id":"t1","type":"function","function":{"name":"read","arguments":"{}"}}]', NULL, 'gone2', 110),
  ('two-a1', 'two', 'assistant', '[]', '[{"id":"t2","type":"function","function":{"name":"smart_search","arguments":"{}"}}]', NULL, 'gone', 120),
  ('two-a1-r', 'two', 'tool', '[]', NULL, 't2', 'gone', 151),
  ('two-b1-r', 'two', 'tool', '[]', NULL, 't1', 'gone2', 161),
  ('two-b2', 'two', 'assistant', '[]', '[{"id":"t3","type":"function","function":{"name":"read","arguments":"{}"}}]', NULL, 'gone2', 170),
  ('two-a2', 'two', 'assistant', '[]', '[{"id":"t4","type":"function","function":{"name":"read","arguments":"{}"}}]', NULL, 'gone', 180),
  ('two-a2-r', 'two', 'tool', '[]', NULL, 't4', 'gone', 191),
  ('two-b2-r', 'two', 'tool', '[]', NULL, 't3', 'gone2', 201),
  ('two-a3', 'two', 'assistant', '[]', '[{"id":"t5","type":"function","function":{"name":"bash","arguments":"{}"}}]', NULL, 'gone', 290),
  ('two-b3', 'two', 'assistant', '[]', NULL, NULL, 'gone2', 300),
  ('two-a3-r', 'two', 'tool', '[]', NULL, 't5', 'gone', 401),
  ('two-a4', 'two', 'assistant', '[]', NULL, NULL, 'gone', 500),
  ('two-q2', 'two', 'user', '[]', NULL, NULL, NULL, 600),
  ('two-ah', 'two', 'assistant', '[]', NULL, NULL, 'gone', 700),
  ('two-bh', 'two', 'assistant', '[]', NULL, NULL, 'gone2', 701),
  ('two-q3', 'two', 'user', '[]', NULL, NULL, NULL, 800),
  ('two-bc', 'two', 'assistant', '[]', '[{"id":"t6","type":"function","function":{"name":"read","arguments":"{}"}}]', NULL, 'gone2', 810),
  ('two-bc-r', 'two', 'tool', '[]', NULL, 't6', 'gone2', 821),
  ('two-al', 'two', 'assistant', '[]', NULL, NULL, 'gone', 830);
INSERT INTO session_events (id, chat_id, turn_id, zone_id, kind, label, detail, created_at) VALUES
  ('two-e1', 'two', 'a1', 'gone', 'turn_start', '', NULL, 101),
  ('two-e2', 'two', 'b1', 'gone2', 'turn_start', '', NULL, 101),
  ('two-e3', 'two', 'a1', 'gone', 'tool_call', '', '{"tool":"smart_search"}', 150),
  ('two-e4', 'two', 'b1', 'gone2', 'tool_call', '', '{"tool":"read"}', 160),
  ('two-e5', 'two', 'a1', 'gone', 'tool_error', '', '{"tool":"read"}', 190),
  ('two-e6', 'two', 'b1', 'gone2', 'tool_call', '', '{"tool":"read"}', 200),
  ('two-e7', 'two', 'b1', 'gone2', 'turn_end', '', NULL, 302),
  ('two-e8', 'two', 'a1', 'gone', 'denial', '', '{"tool":"bash"}', 400),
  ('two-e9', 'two', 'a1', 'gone', 'turn_end', '', NULL, 503),
  ('two-e10', 'two', 'a2', 'gone', 'turn_start', '', NULL, 601),
  ('two-e11', 'two', 'b2', 'gone2', 'turn_start', '', NULL, 601),
  ('two-e12', 'two', 'a2', 'gone', 'cancelled', '', NULL, 702),
  ('two-e13', 'two', 'b2', 'gone2', 'cancelled', '', NULL, 703),
  ('two-e14', 'two', 'a3', 'gone', 'turn_start', '', NULL, 801),
  ('two-e15', 'two', 'b3', 'gone2', 'turn_start', '', NULL, 801),
  ('two-e16', 'two', 'b3', 'gone2', 'tool_call', '', '{"tool":"read"}', 820),
  ('two-e17', 'two', 'a3', 'gone', 'turn_end', '', NULL, 832);

-- Two deleted zones again, in a chat with calls and a log line that can't be read: left as it is.
INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES ('odd', 'O', 'main', 1, 1);
INSERT INTO messages (id, chat_id, role, content, tool_calls, tool_call_id, zone_id, created_at) VALUES
  ('odd-q', 'odd', 'user', '[]', NULL, NULL, NULL, 100),
  ('odd-a', 'odd', 'assistant', '[]', '["x", 5, null, {"id":"o1","type":"function","function":{"name":"read","arguments":"{}"}}, {"id":"o2","function":"read"}]', NULL, 'gone', 110),
  ('odd-b', 'odd', 'assistant', '[]', '"x"', NULL, 'gone2', 111),
  ('odd-a-r', 'odd', 'tool', '[]', NULL, 'o1', 'gone', 151);
INSERT INTO session_events (id, chat_id, turn_id, zone_id, kind, label, detail, created_at) VALUES
  ('odd-e1', 'odd', 'oa', 'gone', 'turn_start', '', NULL, 101), ('odd-e2', 'odd', 'ob', 'gone2', 'turn_start', '', NULL, 101),
  ('odd-e3', 'odd', 'oa', 'gone', 'tool_call', '', 'not JSON', 149), ('odd-e4', 'odd', 'ob', 'gone2', 'tool_call', '', '{"tool":', 150),
  ('odd-e5', 'odd', 'oa', 'gone', 'turn_end', '', NULL, 160), ('odd-e6', 'odd', 'ob', 'gone2', 'turn_end', '', NULL, 161);

UPDATE sync_meta SET origin = 'phone1';
INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('synced-main', 'synced', 'assistant', '[]', 105);
UPDATE sync_meta SET origin = NULL;
"#;

/// The side answers of `BLANKED` that are certain, and whose (`two-ah` and `two-bh`: one each, in the order they came).
const CERTAIN: [(&str, &str); 28] = [
    ("after-in", "gone"), ("asked1", "gone2"), ("asked1-r", "gone2"), ("asked2", "gone2"), ("both-gone", "gone"), ("both-gone2", "gone2"),
    ("branch-asked", "gone2"), ("gone1", "gone"), ("gone1-r2", "gone"), ("gone1-r3", "gone"), ("gone2", "gone"),
    ("two-a1", "gone"), ("two-a1-r", "gone"), ("two-a2", "gone"), ("two-a2-r", "gone"), ("two-a3", "gone"), ("two-a3-r", "gone"),
    ("two-a4", "gone"), ("two-ah", "gone"), ("two-al", "gone"), ("two-b1", "gone2"), ("two-b1-r", "gone2"), ("two-b2", "gone2"),
    ("two-b2-r", "gone2"), ("two-b3", "gone2"), ("two-bc", "gone2"), ("two-bc-r", "gone2"), ("two-bh", "gone2"),
];

async fn blanked(db: &SqlitePool) {
    sqlx::raw_sql(BLANKED).execute(db).await.unwrap();
    // What the key did before 800.
    sqlx::raw_sql("UPDATE messages SET zone_id = NULL WHERE zone_id LIKE 'gone%'; DELETE FROM zones WHERE id LIKE 'gone%'").execute(db).await.unwrap();
}

/// Every message as it is, but for its zone, which is apart.
async fn messages(db: &SqlitePool) -> BTreeMap<String, (Option<String>, String)> {
    let rows: Vec<(String, Option<String>, String)> = sqlx::query_as(
        "SELECT id, zone_id, json_array(rowid, chat_id, role, content, tool_calls, tool_call_id, reasoning, active_zone_id, edited, created_at, consult_id, agents_asked, author, author_id, author_icon) FROM messages",
    )
    .fetch_all(db)
    .await
    .unwrap();
    rows.into_iter().map(|(id, zone, rest)| (id, (zone, rest))).collect()
}

/// Migration 801: what was certainly a side answer is one again, and nothing else is touched.
#[tokio::test]
async fn old_side_answers_of_a_deleted_zone_go_back_where_they_were() {
    for start in [0, 300, LAST_RELEASE, 799, 800] {
        let db = memory().await;
        up_to(start).run(&db).await.unwrap();
        if start == 0 {
            up_to(799).run(&db).await.unwrap(); // a new library has nothing to blank: filled before the last step
        }
        blanked(&db).await;
        up_to(800).run(&db).await.unwrap();
        let (was, all, shape) = (messages(&db).await, dump(&db, None).await, schema(&db).await);
        let head = count(&db, "SELECT MAX(seq) FROM sync_log").await;

        up_to(801).run(&db).await.unwrap_or_else(|e| panic!("from {start}: {e}"));
        let is = messages(&db).await;
        assert_eq!(is.len(), was.len());
        for (id, (zone, rest)) in &was {
            let certain = CERTAIN.iter().find(|(c, _)| c == id).map(|(_, z)| z.to_string());
            assert_eq!(is[id].0, certain.or(zone.clone()), "{id}, from {start}");
            assert_eq!(&is[id].1, rest, "{id}, from {start}");
        }
        // Nothing else changed, and each goes to the other device as this one's own.
        let now = dump(&db, None).await;
        assert!(now.keys().eq(all.keys()) && now.iter().all(|(t, r)| t == "messages" || t == "sync_log" || *r == all[t]), "from {start}");
        assert_eq!(schema(&db).await, shape, "from {start}");
        let sent: Vec<String> = sqlx::query_scalar("SELECT row_id FROM sync_log WHERE seq > ?1 AND tbl = 'messages' AND origin IS NULL ORDER BY row_id").bind(head).fetch_all(&db).await.unwrap();
        assert_eq!(sent, CERTAIN.map(|(id, _)| id));
        assert_eq!(count(&db, "SELECT COUNT(*) FROM sync_log").await, all["sync_log"].1.len() as i64);
        check(&db).await;
        MIGRATOR.run(&db).await.unwrap();
        assert_eq!(messages(&db).await, is, "once");
    }
}

/// With every zone still here, or no log at all, 801 writes nothing.
#[tokio::test]
async fn a_library_with_no_deleted_zone_is_as_it_was() {
    let here = memory().await;
    up_to(800).run(&here).await.unwrap();
    sqlx::raw_sql(BLANKED).execute(&here).await.unwrap();
    let unlogged = memory().await;
    up_to(800).run(&unlogged).await.unwrap();
    blanked(&unlogged).await;
    sqlx::query("DELETE FROM session_events").execute(&unlogged).await.unwrap();
    let full = at_last_release().await;
    up_to(800).run(&full).await.unwrap();
    for db in [here, unlogged, full] {
        let was = (dump(&db, None).await, messages(&db).await, schema(&db).await);
        up_to(801).run(&db).await.unwrap();
        assert!((dump(&db, None).await, messages(&db).await, schema(&db).await) == was);
    }
}

/// Killed after any of its statements: the next start finds the library as it was before, and does all of it.
#[tokio::test]
async fn a_repair_cut_off_part_way_leaves_nothing_behind() {
    let sql = MIGRATOR.iter().find(|m| m.version == 801).unwrap().sql.to_string();
    let statements: Vec<&str> = sql.split_inclusive(";\n").collect();
    assert!(statements.len() > 18, "{}", statements.len());
    let dir = tempfile::tempdir().unwrap();
    let open = |f: &str| SqlitePoolOptions::new().max_connections(1).connect_with(SqliteConnectOptions::new().filename(dir.path().join(f)).create_if_missing(true).foreign_keys(true).journal_mode(sqlx::sqlite::SqliteJournalMode::Wal));
    let db = open("a.db").await.unwrap();
    up_to(800).run(&db).await.unwrap();
    blanked(&db).await;
    let was = (messages(&db).await, schema(&db).await);
    // Every page goes to the file at once, as in a library too big for memory.
    sqlx::raw_sql("PRAGMA cache_size = 1; PRAGMA cache_spill = 1").execute(&db).await.unwrap();
    for n in 1..=statements.len() {
        let mut tx = db.begin_with(crate::db::WRITE).await.unwrap();
        for s in &statements[..n] {
            sqlx::raw_sql(s).execute(&mut *tx).await.unwrap();
        }
        for end in ["", "-wal"] {
            std::fs::copy(dir.path().join(format!("a.db{end}")), dir.path().join(format!("b.db{end}"))).unwrap();
        }
        let _ = std::fs::remove_file(dir.path().join("b.db-shm"));
        tx.rollback().await.unwrap();
        let b = open("b.db").await.unwrap();
        assert!((messages(&b).await, schema(&b).await) == was, "after {n}");
        up_to(801).run(&b).await.unwrap();
        let is = messages(&b).await;
        assert!(CERTAIN.iter().all(|(id, zone)| is[*id].0.as_deref() == Some(zone)), "after {n}");
        b.close().await;
    }
}

/// A library that already has a locked chat: the update rewrites its search indexes, and the rest stays findable.
#[tokio::test]
async fn an_update_leaves_locked_chats_out_of_the_search_index_whole() {
    let db = memory().await;
    up_to(801).run(&db).await.unwrap();
    sqlx::raw_sql(
        r#"INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0), ('d', 't', 0, 0);
           INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m', 'c', 'user', '[{"type":"text","text":"qzvxkernel"}]', 0),
             ('n', 'd', 'user', '[{"type":"text","text":"delivery"}]', 0);
           DELETE FROM messages WHERE id = 'm';
           UPDATE chats SET lock_kind = 'app' WHERE id = 'c';"#,
    )
    .execute(&db)
    .await
    .unwrap();
    let held = "SELECT COUNT(*) FROM messages_fts_data WHERE instr(block, CAST('qzvxkernel' AS BLOB))";
    assert!(count(&db, held).await > 0);
    MIGRATOR.run(&db).await.unwrap();
    assert_eq!(count(&db, held).await, 0);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH 'delivery'").await, 1);
}

/// 805 prices each part of a chat at its own model. What is at work under a limit then goes on from the sum it had: it
/// doesn't stop for the update, nor get more to spend.
#[tokio::test]
async fn what_is_at_work_keeps_its_sum_when_costs_are_counted_by_model() {
    let db = memory().await;
    up_to(804).run(&db).await.unwrap();
    // Each chat used 1M tokens at $10 and 1M at $1. `up` is on the cheap one now, so it counted as $2; `down` on the dear one: $20.
    sqlx::raw_sql(
        r#"INSERT INTO settings (key, value) VALUES ('app_settings', '{"modelPrices":{"dear":{"input":10,"output":10},"cheap":{"input":1,"output":1}}}');
        INSERT INTO providers (id, name, base_url, created_at) VALUES ('p', 'P', 'https://a.example.com', 1);
        INSERT INTO zones (id, name, provider_id, model, created_at, updated_at) VALUES ('dear', 'D', 'p', 'dear', 1, 1), ('cheap', 'C', 'p', 'cheap', 1, 1);
        INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES ('up', 'u', 'cheap', 1, 1), ('down', 'd', 'dear', 1, 1), ('own', 'o', 'cheap', 1, 1), ('there', 't', 'cheap', 1, 1);
        INSERT INTO chat_usage (chat_id, input_tokens, output_tokens, updated_at) SELECT id, 2000000, 0, 1 FROM chats;
        INSERT INTO usage_daily_chat (day, chat_id, provider_id, model, input_tokens) SELECT '2026-12-25', c.id, 'p', z.id, 1000000 FROM chats c, zones z;
        INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, lead_chat_id, status, cap_usd, uncounted_micros, created_at, updated_at) VALUES
          ('g-up', 'u', 'd', '/f', 'main', 'b', 'up', 'running', 2.5, 0, 1, 1), ('g-down', 'd', 'd', '/f', 'main', 'b', 'down', 'running', 20, 1000000, 1, 1),
          ('g-old', 'o', 'd', '/f', 'main', 'b', 'up', 'running', 2.5, NULL, 1, 1);
        INSERT INTO triggers (id, name, kind, prompt, config, steps, enabled, daily_cap_micros, created_at, updated_at) VALUES ('t', 'T', 'webhook', 'p', '{}', '[]', 1, 3600000, 1, 1);
        INSERT INTO trigger_runs (id, trigger_id, fired_at, source, status, step, chat_id, steps_log) VALUES
          ('r', 't', unixepoch() * 1000, 's', 'running', 0, 'own', '[{"type":"run","status":"running","chatId":"own"},{"type":"run","status":"running","chatId":"there","costBefore":500000},{"type":"run","status":"done","chatId":"up","costMicros":7}]');"#,
    )
    .execute(&db)
    .await
    .unwrap();
    MIGRATOR.run(&db).await.unwrap();
    for _ in 0..2 {
        crate::usage_history::keep_sums(&db).await.unwrap();
    }
    let spent = |id: &'static str| { let db = db.clone(); async move { crate::goals::spend(&db, &crate::goals::get(&db, id).await.unwrap()).await.micros } };
    assert_eq!((spent("g-up").await, spent("g-down").await, spent("g-old").await), (2_000_000, 19_000_000, 0));
    let log: String = sqlx::query_scalar("SELECT steps_log FROM trigger_runs").fetch_one(&db).await.unwrap();
    let log: serde_json::Value = serde_json::from_str(&log).unwrap();
    assert_eq!((&log[0]["charged"], &log[0]["costBefore"], &log[1]["costBefore"], &log[1]["charged"]), (&json!(9_000_000), &json!(null), &json!(9_500_000), &json!(null)));
    assert!(log[2].get("charged").is_none(), "that one is over");
    assert_eq!(crate::triggers::step_over_cap(&db, "own").await, None, "$2 and $1.50 of $3.60");
    assert_eq!(count(&db, "SELECT COUNT(*) FROM settings WHERE key = 'costs_by_model'").await, 0);
    // What they use from here counts, at its own price.
    for chat in ["up", "down", "own"] {
        let used = crate::llm::types::Usage { prompt_tokens: 200_000, ..Default::default() };
        crate::llm::tokens::record_request(&db, chat, "p", "cheap", &Default::default(), Some(&used)).await;
    }
    assert_eq!((spent("g-up").await, spent("g-down").await), (2_200_000, 19_200_000));
    assert!(crate::triggers::step_over_cap(&db, "own").await.is_some());
}

/// What automations spent on the day of the update still counts towards their daily limit after it, and no other day's does.
#[tokio::test]
async fn what_automations_spent_today_is_kept_by_the_day_ledger() {
    let db = memory().await;
    up_to(807).run(&db).await.unwrap();
    // Midday, so that none of it falls on another day while this runs.
    let today = "strftime('%s', 'now', 'localtime', 'start of day', '+12 hours', 'utc') * 1000";
    sqlx::raw_sql(&format!(
        r#"INSERT INTO triggers (id, name, kind, prompt, config, steps, enabled, daily_cap_micros, made_by, created_at, updated_at) VALUES
          ('t', 'T', 'webhook', 'p', '{{}}', '[]', 1, 9000000, NULL, 1, 1), ('s', 'S', 'schedule', 'p', '{{}}', '[]', 1, NULL, 't', 1, 1), ('n', 'N', 'webhook', 'p', '{{}}', '[]', 1, NULL, NULL, 1, 1);
        INSERT INTO trigger_runs (id, trigger_id, fired_at, source, status, cost_micros, steps_log) VALUES
          ('a', 't', {today}, 's', 'done', 100, '[]'), ('b', 't', {today}, 's', 'failed', 20, 'not json'),
          ('old', 't', {today} - 3 * 86400000, 's', 'done', 7000, json_array(json_object('status', 'done', 'attempts', json_array(json_object('costMicros', 4000, 'at', {today} - 3 * 86400000), json_object('costMicros', 3000, 'at', {today}))))),
          ('s1', 's', {today}, 's', 'done', 500, '[]'), ('n1', 'n', {today} - 86400000, 's', 'done', 900, '[]');"#
    ))
    .execute(&db)
    .await
    .unwrap();
    MIGRATOR.run(&db).await.unwrap();
    let today = |id: &'static str| { let db = db.clone(); async move { sqlx::query_scalar::<_, i64>("SELECT COALESCE(SUM(micros), 0) FROM trigger_spend_daily WHERE trigger_id = ?1 AND day = date('now', 'localtime')").bind(id).fetch_one(&db).await.unwrap() } };
    assert_eq!((today("t").await, today("s").await, today("n").await), (3120, 500, 0));
    // From here on the database keeps it: a run that goes on, and a schedule that is deleted.
    sqlx::query("UPDATE trigger_runs SET cost_micros = cost_micros + 11 WHERE id = 'old'").execute(&db).await.unwrap();
    sqlx::query("DELETE FROM triggers WHERE id = 's'").execute(&db).await.unwrap();
    assert_eq!(today("t").await, 3631);
}

/// A migration that fails is an app that doesn't open: nothing a run's row may hold stops this one, and the good rows still count.
#[tokio::test]
async fn odd_runs_do_not_stop_the_day_ledgers_update() {
    let db = memory().await;
    up_to(807).run(&db).await.unwrap();
    let today = "strftime('%s', 'now', 'localtime', 'start of day', '+12 hours', 'utc') * 1000";
    let earlier = format!("{today} - 3 * 86400000");
    sqlx::raw_sql(&format!(
        r#"PRAGMA foreign_keys = OFF;
        INSERT INTO triggers (id, name, kind, prompt, config, steps, enabled, created_at, updated_at) VALUES ('t', 'T', 'webhook', 'p', '{{}}', '[]', 1, 1, 1);
        INSERT INTO trigger_runs (id, trigger_id, fired_at, source, status, cost_micros, steps_log) VALUES
          ('orphan', 'gone', {today}, 's', 'done', 100, '[]'),
          ('orphan2', 'gone', {earlier}, 's', 'done', 100, json_array(json_object('status', 'done', 'attempts', json_array(json_object('costMicros', 5, 'at', {today}))))),
          ('object', 't', {earlier}, 's', 'done', 1, '{{"status": "done", "attempts": "x", "a": ["y"], "b": {{"status": "done", "attempts": {{"c": "z"}}}}}}'),
          ('mixed', 't', {earlier}, 's', 'done', 1, '["text", 3, null, {{"attempts": "x"}}, {{"attempts": ["y", {{"at": "soon", "costMicros": "z"}}]}}, {{"status": "done", "attempts": "x"}}, {{"status": "done", "attempts": ["y", 4, null, {{"at": "soon", "costMicros": "z"}}]}}]'),
          ('odd cost', 't', {earlier}, 's', 'done', 1, json_array(json_object('status', 'done', 'attempts', json_array(json_object('costMicros', 'z', 'at', {today}), json_object('costMicros', json('{{"n": 1}}'), 'at', {today}), json_object('at', {today}))))),
          ('broken', 't', {earlier}, 's', 'done', 1, '[{{"status": "done", '),
          ('sealed', 't', {earlier}, 's', 'done', 1, 'mzenc:v1:abc'),
          ('odd time', 't', 'soon', 's', 'done', 1, '[]'),
          ('good', 't', {today}, 's', 'done', 200, '["text"]'),
          ('good, tried again', 't', {earlier}, 's', 'done', 7, json_array('text', json_object('status', 'done', 'attempts', json_array('y', json_object('costMicros', 30, 'at', {today})))));
        PRAGMA foreign_keys = ON;"#
    ))
    .execute(&db)
    .await
    .unwrap();
    MIGRATOR.run(&db).await.unwrap();
    let kept: Vec<(String, i64)> = sqlx::query_as("SELECT trigger_id, micros FROM trigger_spend_daily").fetch_all(&db).await.unwrap();
    assert_eq!(kept, [("t".to_string(), 230)]);
    // Nor does such a row stop what is written later.
    sqlx::query("UPDATE trigger_runs SET cost_micros = cost_micros + 1").execute(&db).await.unwrap();
    assert_eq!(count(&db, "SELECT SUM(micros) FROM trigger_spend_daily").await, 230 + 8);
}
