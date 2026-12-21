//! The answer being written, kept as it grows. It used to live only in memory until its last word, so a crash or a quit
//! lost all of it, however long it had been going. Now it is saved every [`EVERY`] beside the chat; what is still there
//! when the app quits or starts becomes the chat's last message, and Resume carries on from it.
//!
//! Only for a turn somebody watches: an unattended one (an automation, a goal, a sub-agent) is run again from its last
//! finished step after a close, and its answer is read as a whole.

use crate::commands::now_ts;
use crate::error::AppResult;
use crate::llm::types::ContentPart;
use sqlx::SqlitePool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const EVERY: Duration = Duration::from_secs(2);

/// What was said so far: the answer and its thinking.
pub type Said = Arc<Mutex<(String, String)>>;

pub struct Answer {
    pub message_id: String,
    pub chat_id: String,
    pub turn_id: String,
    pub zone_id: Option<String>,
    pub active_zone_id: Option<String>,
}

/// Saves `said` every [`EVERY`] until dropped.
pub struct Keeper(tokio::task::JoinHandle<()>);

impl Drop for Keeper {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub fn keep(db: &SqlitePool, answer: Answer, said: Said) -> Keeper {
    let db = db.clone();
    Keeper(tokio::spawn(async move {
        let mut saved = 0;
        loop {
            tokio::time::sleep(EVERY).await;
            crate::util::children::hold_if_quitting().await;
            let (content, reasoning) = said.lock().unwrap().clone();
            if content.len() + reasoning.len() == saved {
                continue;
            }
            match save(&db, &answer, &content, &reasoning).await {
                Ok(()) => saved = content.len() + reasoning.len(),
                Err(e) => tracing::debug!("the answer so far was not saved: {e}"),
            }
        }
    }))
}

async fn save(db: &SqlitePool, a: &Answer, content: &str, reasoning: &str) -> AppResult<()> {
    // Never after the message itself: a save already on its way when the answer ended would bring back an old copy.
    sqlx::query(
        "INSERT INTO partial_answers (message_id, chat_id, turn_id, zone_id, active_zone_id, content, reasoning, at)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8 WHERE NOT EXISTS (SELECT 1 FROM messages WHERE id = ?1)
         ON CONFLICT(message_id) DO UPDATE SET content = ?6, reasoning = ?7, at = ?8",
    )
    .bind(&a.message_id)
    .bind(&a.chat_id)
    .bind(&a.turn_id)
    .bind(&a.zone_id)
    .bind(&a.active_zone_id)
    .bind(content)
    .bind(reasoning)
    .bind(now_ts())
    .execute(db)
    .await?;
    Ok(())
}

/// The answer ended, however it did: its message (if it said anything) is saved.
pub async fn done(db: &SqlitePool, message_id: &str) {
    if let Err(e) = sqlx::query("DELETE FROM partial_answers WHERE message_id = ?1").bind(message_id).execute(db).await {
        tracing::warn!("the answer so far was not cleared: {e}");
    }
}

/// Every answer still here was cut off: make each its chat's message, and note it on the turn, which `resume` offers to
/// carry on. At start, and on the way out (before locked chats are sealed, or it would stay readable on disk).
pub async fn recover(db: &SqlitePool) -> AppResult<()> {
    let rows: Vec<(String, String, String, Option<String>, Option<String>, String, String, i64)> =
        sqlx::query_as("SELECT message_id, chat_id, turn_id, zone_id, active_zone_id, content, reasoning, at FROM partial_answers").fetch_all(db).await?;
    for (id, chat, turn, zone, active, content, reasoning, at) in rows {
        let parts = if content.is_empty() { vec![] } else { vec![ContentPart::Text { text: content }] };
        let mut tx = db.begin().await?;
        let added = sqlx::query(
            "INSERT OR IGNORE INTO messages (id, chat_id, role, content, reasoning, zone_id, active_zone_id, created_at)
             VALUES (?1, ?2, 'assistant', ?3, ?4, ?5, ?6, ?7)",
        )
        .bind(&id)
        .bind(&chat)
        .bind(serde_json::to_string(&parts)?)
        .bind(Some(reasoning).filter(|r| !r.is_empty()))
        .bind(&zone)
        .bind(active)
        .bind(at)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        sqlx::query("DELETE FROM partial_answers WHERE message_id = ?1").bind(&id).execute(&mut *tx).await?;
        tx.commit().await?;
        if added > 0 {
            crate::events::record(db, &chat, Some(&turn), zone.as_deref(), super::resume::CUT_OFF, "MultiZone closed part-way through this answer", None).await;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_answer_a_crash_cut_off_is_kept_and_can_be_resumed() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('q', 'c', 'user', '[]', 1)").execute(&db).await.unwrap();
        crate::events::record(&db, "c", Some("t1"), None, "turn_start", "x", None).await;
        let answer = || Answer { message_id: "a".into(), chat_id: "c".into(), turn_id: "t1".into(), zone_id: None, active_zone_id: None };
        save(&db, &answer(), "Half", "").await.unwrap();
        save(&db, &answer(), "Half an answer", "hm").await.unwrap();

        recover(&db).await.unwrap();
        let (content, reasoning): (String, String) = sqlx::query_as("SELECT content, reasoning FROM messages WHERE id = 'a'").fetch_one(&db).await.unwrap();
        assert!(content.contains("Half an answer") && reasoning == "hm");
        assert_eq!(super::super::resume::interrupted_turn(&db, "c").await.unwrap().reason, "crash", "it is no whole answer: Resume is offered");

        // A save that lands after the message is there brings nothing back.
        save(&db, &answer(), "Half", "").await.unwrap();
        recover(&db).await.unwrap();
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM messages").fetch_one(&db).await.unwrap(), 2);
        // Carried on: not offered again.
        crate::events::record(&db, "c", Some("t1"), None, "resumed", "x", None).await;
        assert!(super::super::resume::interrupted_turn(&db, "c").await.is_none());
    }
}
