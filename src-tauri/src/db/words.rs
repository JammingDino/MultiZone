//! Deleting, made stricter: both search indexes (messages; the second brain's) are written anew in the background, in short
//! steps. Triggers note which one is due, so no way of deleting can forget to. The note stays in the database until the work is
//! done, so a quit or a crash only puts it off to the next start.

use super::WRITE;
use sqlx::SqlitePool;
use std::time::{Duration, Instant};

/// With an index's name, the settings row that says when it is due (ms). Empty: nothing to do. `working`: under way, or cut
/// off. `1`: never done here.
const DUE: &str = "search_words_due_";
/// Long enough for the second brain's own pass to follow, and for more deletes to share the work.
pub const SOON: i64 = 60_000;
/// For what changes all day long: a board being drawn on, a file being edited.
pub const DAILY: i64 = 24 * 60 * 60 * 1000;
const MESSAGES: &str = "messages_fts";
const PASSAGES: &str = "kb_chunks_fts";
const INDEXES: [&str; 2] = [MESSAGES, PASSAGES];
/// Index pages written at a time: about 13 ms of the write lock on an M4, 30 at most.
const STEP: i64 = 100;

/// One at a time: a step of [`clear`], the word index's move (`knowledge::drop_words_copy`), and compacting the database, which
/// can hold the write lock for longer than the others wait for it.
pub static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn note_sql(index: &str, wait: i64) -> String {
    format!("UPDATE settings SET value = unixepoch() * 1000 + {wait} WHERE key = '{DUE}{index}' AND CAST(value AS INTEGER) NOT BETWEEN 1 AND unixepoch() * 1000 + {wait}")
}

/// Passages went, but not their document: write their index anew within `wait` ms, or sooner if that was noted already.
pub async fn note(db: &mut sqlx::SqliteConnection, wait: i64) -> Result<(), sqlx::Error> {
    sqlx::query(&note_sql(PASSAGES, wait)).execute(db).await.map(|_| ())
}

/// At every start, and not a migration: an older version of the app must still open the database.
pub async fn install(db: &SqlitePool) -> Result<(), sqlx::Error> {
    let (messages, passages) = (note_sql(MESSAGES, SOON), note_sql(PASSAGES, SOON));
    // Test builds before 0.23.16 had one note for both, `search_words_due`: whatever it said, both are then done once more.
    sqlx::raw_sql(&format!(
        "INSERT INTO settings (key, value) VALUES ('{DUE}{MESSAGES}', '1'), ('{DUE}{PASSAGES}', '1')
           ON CONFLICT(key) DO UPDATE SET value = '1' WHERE EXISTS (SELECT 1 FROM settings WHERE key = 'search_words_due');
         DROP TRIGGER IF EXISTS words_due_message_deleted;
         DROP TRIGGER IF EXISTS words_due_message_changed;
         DROP TRIGGER IF EXISTS words_due_document_deleted;
         CREATE TRIGGER IF NOT EXISTS messages_fts_due_deleted AFTER DELETE ON messages BEGIN {messages}; END;
         CREATE TRIGGER IF NOT EXISTS messages_fts_due_changed AFTER UPDATE OF content ON messages
           WHEN old.content <> new.content AND json_valid(old.content) AND json_valid(new.content) BEGIN {messages}; END;
         CREATE TRIGGER IF NOT EXISTS kb_chunks_fts_due_deleted AFTER DELETE ON kb_documents BEGIN {passages}; END;
         DELETE FROM settings WHERE key = 'search_words_due';"
    ))
    .execute(db)
    .await
    .map(|_| ())
}

/// Writes each index anew that is due by `by`, and says how long the work itself took. `end`: quitting, without breaks, and
/// what is not done by then goes on at the next start.
pub async fn clear(db: &SqlitePool, by: i64, end: Option<Instant>) -> Result<Option<Duration>, sqlx::Error> {
    let mut worked = None;
    for index in INDEXES {
        let key = format!("{DUE}{index}");
        let due: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?1").bind(&key).fetch_optional(db).await?;
        let Some(due) = due.filter(|d| !d.is_empty() && !d.parse::<i64>().is_ok_and(|t| t > by)) else { continue };
        if due == "1" && index == MESSAGES {
            // SQLite leaves an index that is in one part already as it is: give it a second one.
            let mut tx = db.begin_with(WRITE).await?;
            sqlx::query("INSERT INTO messages_fts(rowid, body) VALUES (-1, 'x')").execute(&mut *tx).await?;
            sqlx::query("DELETE FROM messages_fts WHERE rowid = -1").execute(&mut *tx).await?;
            tx.commit().await?;
        }
        sqlx::query("UPDATE settings SET value = 'working' WHERE key = ?1").bind(&key).execute(db).await?;
        let worked = worked.get_or_insert(Duration::ZERO);
        // Below zero: first put every part of the index into one merge. Then go on with that one.
        let mut pages = -STEP;
        loop {
            if end.is_some_and(|e| Instant::now() > e) {
                return Ok(Some(*worked));
            }
            let one = ONE.lock().await;
            let began = Instant::now();
            let mut tx = db.begin_with(WRITE).await?;
            let changes = "SELECT total_changes()";
            let before: i64 = sqlx::query_scalar(changes).fetch_one(&mut *tx).await?;
            sqlx::query(&format!("INSERT INTO {index}({index}, rank) VALUES ('merge', ?1)")).bind(pages).execute(&mut *tx).await?;
            let after: i64 = sqlx::query_scalar(changes).fetch_one(&mut *tx).await?;
            tx.commit().await?;
            *worked += began.elapsed();
            drop(one);
            // SQLite's own sign that nothing is left to merge.
            if after - before < 2 {
                break;
            }
            pages = STEP;
            if end.is_none() {
                // Whoever waits to write has its turn.
                tokio::time::sleep((began.elapsed() * 4).max(Duration::from_millis(100))).await;
            }
        }
        // Not if it was noted again meanwhile: this round may have missed that delete.
        sqlx::query("UPDATE settings SET value = '' WHERE key = ?1 AND value = 'working'").bind(&key).execute(db).await?;
        super::empty_log(db).await;
    }
    Ok(worked)
}

/// The work takes at most a thousandth of the time, however much is deleted, and a delete waits an hour at most.
fn rest(worked: Duration) -> Duration {
    (worked * 1000).clamp(Duration::from_secs(30), Duration::from_secs(3600))
}

pub fn start(db: SqlitePool) {
    tauri::async_runtime::spawn(async move {
        let mut wait = rest(Duration::ZERO);
        loop {
            tokio::time::sleep(wait).await;
            wait = match clear(&db, crate::commands::now_ts(), None).await {
                Ok(worked) => rest(worked.unwrap_or_default()),
                Err(sqlx::Error::PoolClosed) => return, // quitting
                Err(e) => {
                    tracing::warn!("the search indexes could not be written anew: {e}");
                    Duration::from_secs(600)
                }
            };
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::now_ts;

    async fn library() -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::raw_sql("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0), ('d', 't', 0, 0); INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p', 'p', 0, 0);").execute(&db).await.unwrap();
        for (id, chat, text) in [("m1", "c", "qzvxone shared"), ("m2", "d", "qzvxtwo shared"), ("m3", "d", "delivery shared")] {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, ?2, 'user', ?3, 0)")
                .bind(id).bind(chat).bind(serde_json::json!([{ "type": "text", "text": text }]).to_string()).execute(&db).await.unwrap();
        }
        for (doc, text) in [("f1", "qzvxthree shared"), ("f2", "qzvxfour shared"), ("f3", "delivery shared")] {
            sqlx::query("INSERT INTO kb_documents (id, project_id, path, title, hash, chunk_count, status, indexed_at) VALUES (?1, 'p', ?1, 't', 'h', 1, 'indexed', 0)").bind(doc).execute(&db).await.unwrap();
            sqlx::query("INSERT INTO kb_chunks (id, project_id, document_id, ordinal, text, embedding, created_at) VALUES (?1, 'p', ?1, 0, ?2, x'', 0)").bind(doc).bind(text).execute(&db).await.unwrap();
        }
        db
    }

    async fn due(db: &SqlitePool, index: &str) -> String {
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'search_words_due_' || ?1").bind(index).fetch_one(db).await.unwrap()
    }

    /// The indexes' own rows that hold `word`, whole or (it starts like the one before it) from its fifth letter.
    async fn held(db: &SqlitePool, word: &str) -> i64 {
        let mut n = 0;
        for index in INDEXES {
            sqlx::query(&format!("INSERT INTO {index}({index}, rank) VALUES ('integrity-check', 1)")).execute(db).await.unwrap();
            for (part, of) in [("data", "block"), ("idx", "term")] {
                n += sqlx::query_scalar::<_, i64>(&format!("SELECT COUNT(*) FROM {index}_{part} WHERE instr(CAST({of} AS BLOB), CAST(?1 AS BLOB))")).bind(&word[4..]).fetch_one(db).await.unwrap();
            }
        }
        n
    }

    async fn found(db: &SqlitePool, word: &str) -> i64 {
        sqlx::query_scalar("SELECT (SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH ?1) + (SELECT COUNT(*) FROM kb_chunks_fts WHERE kb_chunks_fts MATCH ?1)").bind(word).fetch_one(db).await.unwrap()
    }

    #[tokio::test]
    async fn what_is_deleted_leaves_the_search_indexes_whole() {
        let db = library().await;
        install(&db).await.unwrap();
        assert!(clear(&db, now_ts(), None).await.unwrap().is_some(), "once in every library");
        for index in INDEXES {
            assert_eq!(due(&db, index).await, "");
        }
        assert_eq!(clear(&db, now_ts() + DAILY, None).await.unwrap(), None, "then only when something went");

        for (word, gone) in [
            ("qzvxone", "DELETE FROM chats WHERE id = 'c'"),
            ("qzvxtwo", r#"UPDATE messages SET content = '[{"type":"text","text":"another shared"}]' WHERE id = 'm2'"#),
            ("qzvxthree", "DELETE FROM kb_documents WHERE id = 'f1'"),
        ] {
            sqlx::query(gone).execute(&db).await.unwrap();
            assert!(held(&db, word).await > 0);
            assert_eq!(clear(&db, now_ts(), None).await.unwrap(), None, "a minute for others to join");
            assert!(clear(&db, now_ts() + SOON, None).await.unwrap().is_some());
            assert_eq!(held(&db, word).await, 0, "{word}");
        }
        assert!(crate::knowledge::leave_out(&db, "f2").await.unwrap());
        clear(&db, now_ts() + SOON, None).await.unwrap();
        assert_eq!((held(&db, "qzvxfour").await, found(&db, "shared").await, found(&db, "delivery").await), (0, 3, 2));

        // Once a day will do, unless something is deleted meanwhile; and a later note never puts off an earlier one.
        let mut c = db.acquire().await.unwrap();
        note(&mut c, DAILY).await.unwrap();
        drop(c);
        assert!(due(&db, PASSAGES).await.parse::<i64>().unwrap() > now_ts() + DAILY / 2);
        sqlx::query("DELETE FROM kb_documents WHERE id = 'f3'").execute(&db).await.unwrap();
        let soon = due(&db, PASSAGES).await;
        assert!(soon.parse::<i64>().unwrap() <= now_ts() + SOON);
        note(&mut *db.acquire().await.unwrap(), DAILY).await.unwrap();
        assert_eq!((due(&db, PASSAGES).await, due(&db, MESSAGES).await), (soon, String::new()));
    }

    #[tokio::test]
    async fn work_cut_off_goes_on_later() {
        let db = library().await;
        install(&db).await.unwrap();
        clear(&db, now_ts(), None).await.unwrap();
        sqlx::raw_sql("DELETE FROM chats WHERE id = 'c'; DELETE FROM kb_documents WHERE id = 'f1';").execute(&db).await.unwrap();
        clear(&db, now_ts() + SOON, Some(Instant::now() - Duration::from_millis(1))).await.unwrap();
        assert_eq!(due(&db, MESSAGES).await, "working");
        assert!(due(&db, PASSAGES).await.parse::<i64>().is_ok(), "its turn had not come");
        assert!(held(&db, "qzvxone").await > 0 && held(&db, "qzvxthree").await > 0);
        install(&db).await.unwrap(); // the next start
        clear(&db, now_ts() + SOON, None).await.unwrap();
        assert_eq!((due(&db, MESSAGES).await, due(&db, PASSAGES).await), Default::default());
        assert_eq!((held(&db, "qzvxone").await, held(&db, "qzvxthree").await), (0, 0));

        // Deleted while the work was under way: noted anew, and not taken for done.
        sqlx::query("UPDATE settings SET value = 'working' WHERE key LIKE 'search_words_due_%'").execute(&db).await.unwrap();
        sqlx::raw_sql("DELETE FROM messages WHERE id = 'm2'; DELETE FROM kb_documents WHERE id = 'f2';").execute(&db).await.unwrap();
        assert!(due(&db, MESSAGES).await.parse::<i64>().is_ok() && due(&db, PASSAGES).await.parse::<i64>().is_ok());
    }

    #[tokio::test]
    async fn an_index_in_one_part_is_written_anew_too() {
        let db = library().await;
        for q in ["INSERT INTO messages_fts(messages_fts) VALUES ('optimize')", "INSERT INTO messages_fts(messages_fts, rank) VALUES ('secure-delete', 1)", "DELETE FROM chats WHERE id = 'c'", "INSERT INTO messages_fts(messages_fts, rank) VALUES ('secure-delete', 0)"] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        let parts = || sqlx::query_scalar::<_, i64>("SELECT DISTINCT segid FROM messages_fts_idx").fetch_all(&db);
        let was = parts().await.unwrap();
        install(&db).await.unwrap();
        clear(&db, now_ts(), None).await.unwrap();
        let is = parts().await.unwrap();
        assert_eq!((was.len(), is.len(), was != is, held(&db, "qzvxone").await, found(&db, "shared").await), (1, 1, true, 0, 5));
    }

    /// In how many parts an index is: written anew it is one, and a passage or message added since is another.
    async fn parts(db: &SqlitePool, index: &str) -> usize {
        sqlx::query(&format!("SELECT DISTINCT segid FROM {index}_idx")).fetch_all(db).await.unwrap().len()
    }

    #[tokio::test]
    async fn an_index_that_lost_nothing_is_left_as_it_is() {
        let db = library().await;
        install(&db).await.unwrap();
        clear(&db, now_ts(), None).await.unwrap();
        let add = || async {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (hex(randomblob(8)), 'd', 'user', '[{\"type\":\"text\",\"text\":\"more\"}]', 0)").execute(&db).await.unwrap();
            sqlx::query("INSERT INTO kb_chunks (id, project_id, document_id, ordinal, text, embedding, created_at) VALUES (hex(randomblob(8)), 'p', 'f3', 1, 'more', x'', 0)").execute(&db).await.unwrap();
        };
        add().await;
        sqlx::query(r#"UPDATE messages SET content = '[{"type":"text","text":"another shared"}]' WHERE id = 'm2'"#).execute(&db).await.unwrap();
        clear(&db, now_ts() + SOON, None).await.unwrap();
        assert_eq!((parts(&db, "messages_fts").await, parts(&db, "kb_chunks_fts").await > 1), (1, true));
        add().await;
        sqlx::query("DELETE FROM kb_documents WHERE id = 'f1'").execute(&db).await.unwrap();
        clear(&db, now_ts() + SOON, None).await.unwrap();
        assert_eq!((parts(&db, "messages_fts").await > 1, parts(&db, "kb_chunks_fts").await), (true, 1));
        assert_eq!((held(&db, "qzvxtwo").await, held(&db, "qzvxthree").await), (0, 0));
    }

    /// Test builds had one note for both indexes.
    #[tokio::test]
    async fn a_library_from_a_test_build_goes_on() {
        let old = "UPDATE settings SET value = unixepoch() * 1000 + 60000 WHERE key = 'search_words_due' AND CAST(value AS INTEGER) NOT BETWEEN 1 AND unixepoch() * 1000 + 60000";
        for was in ["", "1", "working", "1766700000000"] {
            let db = library().await;
            sqlx::raw_sql(&format!(
                "INSERT INTO settings (key, value) VALUES ('search_words_due', '{was}');
                 CREATE TRIGGER words_due_message_deleted AFTER DELETE ON messages BEGIN {old}; END;
                 CREATE TRIGGER words_due_message_changed AFTER UPDATE OF content ON messages
                   WHEN old.content <> new.content AND json_valid(old.content) AND json_valid(new.content) BEGIN {old}; END;
                 CREATE TRIGGER words_due_document_deleted AFTER DELETE ON kb_documents BEGIN {old}; END;
                 DELETE FROM chats WHERE id = 'c'; DELETE FROM kb_documents WHERE id = 'f1';"
            )).execute(&db).await.unwrap();
            for _ in 0..2 {
                install(&db).await.unwrap(); // and at the next start
            }
            let left: Vec<String> = sqlx::query_scalar("SELECT key FROM settings WHERE key LIKE 'search_words_due%' ORDER BY key").fetch_all(&db).await.unwrap();
            assert_eq!(left, ["search_words_due_kb_chunks_fts", "search_words_due_messages_fts"]);
            let triggers: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' AND sql LIKE '%''search_words_due''%'").fetch_one(&db).await.unwrap();
            assert_eq!(triggers, 0);
            clear(&db, now_ts() + SOON, None).await.unwrap();
            assert_eq!((held(&db, "qzvxone").await, held(&db, "qzvxthree").await), (0, 0), "{was}");
            sqlx::query("DELETE FROM chats WHERE id = 'd'").execute(&db).await.unwrap();
            assert_eq!((due(&db, "messages_fts").await.is_empty(), due(&db, "kb_chunks_fts").await.as_str()), (false, ""));
            clear(&db, now_ts() + SOON, None).await.unwrap();
            assert_eq!((held(&db, "qzvxtwo").await, found(&db, "shared").await), (0, 2));
        }
    }

    #[test]
    fn the_work_takes_little_of_the_time() {
        assert_eq!([0, 2, 60].map(|s| rest(Duration::from_secs(s)).as_secs()), [30, 2000, 3600]);
    }
}
