//! Deleting, made stricter: both search indexes (messages; the second brain's) are written anew in the background, in short
//! steps. Triggers note that it is due, so no way of deleting can forget to. The note stays in the database until the work is
//! done, so a quit or a crash only puts it off to the next start.

use super::WRITE;
use sqlx::SqlitePool;
use std::time::{Duration, Instant};

/// The settings row that says when it is due (ms). Empty: nothing to do. `working`: under way, or cut off. `1`: never done here.
const DUE: &str = "search_words_due";
/// Long enough for the second brain's own pass to follow, and for more deletes to share the work.
pub const SOON: i64 = 60_000;
/// For what changes all day long: a board being drawn on, a file being edited.
pub const DAILY: i64 = 24 * 60 * 60 * 1000;
const INDEXES: [&str; 2] = ["messages_fts", "kb_chunks_fts"];
/// Index pages written at a time: about 13 ms of the write lock on an M4, 30 at most.
const STEP: i64 = 100;

/// One at a time: a step of [`clear`], the word index's move (`knowledge::drop_words_copy`), and compacting the database, which
/// can hold the write lock for longer than the others wait for it.
pub static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn note_sql(wait: i64) -> String {
    format!("UPDATE settings SET value = unixepoch() * 1000 + {wait} WHERE key = '{DUE}' AND CAST(value AS INTEGER) NOT BETWEEN 1 AND unixepoch() * 1000 + {wait}")
}

/// Words were taken out of a search index: write it anew within `wait` ms, or sooner if that was noted already.
pub async fn note(db: &mut sqlx::SqliteConnection, wait: i64) -> Result<(), sqlx::Error> {
    sqlx::query(&note_sql(wait)).execute(db).await.map(|_| ())
}

/// At every start, and not a migration: an older version of the app must still open the database.
pub async fn install(db: &SqlitePool) -> Result<(), sqlx::Error> {
    let note = note_sql(SOON);
    sqlx::raw_sql(&format!(
        "INSERT OR IGNORE INTO settings (key, value) VALUES ('{DUE}', '1');
         CREATE TRIGGER IF NOT EXISTS words_due_message_deleted AFTER DELETE ON messages BEGIN {note}; END;
         CREATE TRIGGER IF NOT EXISTS words_due_message_changed AFTER UPDATE OF content ON messages
           WHEN old.content <> new.content AND json_valid(old.content) AND json_valid(new.content) BEGIN {note}; END;
         CREATE TRIGGER IF NOT EXISTS words_due_document_deleted AFTER DELETE ON kb_documents BEGIN {note}; END;"
    ))
    .execute(db)
    .await
    .map(|_| ())
}

/// Writes the indexes anew if that is due by `by`, and says how long the work itself took. `end`: quitting, without breaks, and
/// what is not done by then goes on at the next start.
pub async fn clear(db: &SqlitePool, by: i64, end: Option<Instant>) -> Result<Option<Duration>, sqlx::Error> {
    let due: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?1").bind(DUE).fetch_optional(db).await?;
    let Some(due) = due.filter(|d| !d.is_empty() && !d.parse::<i64>().is_ok_and(|t| t > by)) else { return Ok(None) };
    if due == "1" {
        // SQLite leaves an index that is in one part already as it is: give it a second one.
        let mut tx = db.begin_with(WRITE).await?;
        sqlx::query("INSERT INTO messages_fts(rowid, body) VALUES (-1, 'x')").execute(&mut *tx).await?;
        sqlx::query("DELETE FROM messages_fts WHERE rowid = -1").execute(&mut *tx).await?;
        tx.commit().await?;
    }
    sqlx::query("UPDATE settings SET value = 'working' WHERE key = ?1").bind(DUE).execute(db).await?;
    let mut worked = Duration::ZERO;
    for index in INDEXES {
        // Below zero: first put every part of the index into one merge. Then go on with that one.
        let mut pages = -STEP;
        loop {
            if end.is_some_and(|e| Instant::now() > e) {
                return Ok(Some(worked));
            }
            let one = ONE.lock().await;
            let began = Instant::now();
            let mut tx = db.begin_with(WRITE).await?;
            let changes = "SELECT total_changes()";
            let before: i64 = sqlx::query_scalar(changes).fetch_one(&mut *tx).await?;
            sqlx::query(&format!("INSERT INTO {index}({index}, rank) VALUES ('merge', ?1)")).bind(pages).execute(&mut *tx).await?;
            let after: i64 = sqlx::query_scalar(changes).fetch_one(&mut *tx).await?;
            tx.commit().await?;
            worked += began.elapsed();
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
    }
    // Not if it was noted again meanwhile: this round may have missed that delete.
    sqlx::query("UPDATE settings SET value = '' WHERE key = ?1 AND value = 'working'").bind(DUE).execute(db).await?;
    super::empty_log(db).await;
    Ok(Some(worked))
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

    async fn due(db: &SqlitePool) -> String {
        sqlx::query_scalar("SELECT value FROM settings WHERE key = ?1").bind(DUE).fetch_one(db).await.unwrap()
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
        assert_eq!((due(&db).await.as_str(), clear(&db, now_ts() + DAILY, None).await.unwrap()), ("", None), "then only when something went");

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
        let daily = due(&{ drop(c); db.clone() }).await;
        assert!(daily.parse::<i64>().unwrap() > now_ts() + DAILY / 2);
        sqlx::query("DELETE FROM messages WHERE id = 'm2'").execute(&db).await.unwrap();
        let soon = due(&db).await;
        assert!(soon.parse::<i64>().unwrap() <= now_ts() + SOON);
        note(&mut *db.acquire().await.unwrap(), DAILY).await.unwrap();
        assert_eq!(due(&db).await, soon);
    }

    #[tokio::test]
    async fn work_cut_off_goes_on_later() {
        let db = library().await;
        install(&db).await.unwrap();
        clear(&db, now_ts(), None).await.unwrap();
        sqlx::query("DELETE FROM chats WHERE id = 'c'").execute(&db).await.unwrap();
        clear(&db, now_ts() + SOON, Some(Instant::now() - Duration::from_millis(1))).await.unwrap();
        assert_eq!(due(&db).await, "working");
        assert!(held(&db, "qzvxone").await > 0);
        install(&db).await.unwrap(); // the next start
        clear(&db, now_ts(), None).await.unwrap();
        assert_eq!((due(&db).await.as_str(), held(&db, "qzvxone").await), ("", 0));

        // Deleted while the work was under way: noted anew, and not taken for done.
        sqlx::query("UPDATE settings SET value = 'working' WHERE key = ?1").bind(DUE).execute(&db).await.unwrap();
        sqlx::query("DELETE FROM messages WHERE id = 'm2'").execute(&db).await.unwrap();
        assert!(due(&db).await.parse::<i64>().is_ok());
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

    #[test]
    fn the_work_takes_little_of_the_time() {
        assert_eq!([0, 2, 60].map(|s| rest(Duration::from_secs(s)).as_secs()), [30, 2000, 3600]);
    }
}
