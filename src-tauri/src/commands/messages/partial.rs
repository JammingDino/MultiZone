//! The answer being written, kept as it grows. It used to live only in memory until its last word, so a crash or a quit
//! lost all of it, however long it had been going. Now it is saved every [`EVERY`] beside the chat; what is still there
//! when the app quits or starts becomes the chat's last message, and Resume carries on from it.
//!
//! Only for a turn somebody watches: an unattended one (an automation, a goal, a sub-agent) is run again from its last
//! finished step after a close, and its answer is read as a whole.

use crate::commands::{message_time, now_ts};
use crate::error::AppResult;
use crate::llm::types::ContentPart;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(2);

/// What was said so far: the answer and its thinking.
pub type Said = Arc<Mutex<(String, String)>>;

/// How long a lane's turn has run, for a page that joins it part-way: ages, not clock times, since a phone's clock may differ.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Timing {
    pub zone_id: Option<String>,
    /// Since the turn's first word, and how long that word took.
    pub age_ms: u64,
    pub wait_ms: u64,
    /// The part of `age_ms` in which nothing was being written: tools, approvals, reading.
    pub idle_ms: u64,
    pub chars: usize,
}

pub struct Clock {
    began: Instant,
    first: Option<Instant>,
    /// Writing time of the finished steps, and the step's own first and latest word.
    written: Duration,
    step: Option<(Instant, Instant)>,
    chars: usize,
}

/// Each for as long as its turn holds it, like [`LIVE`].
static CLOCKS: LazyLock<Mutex<HashMap<(String, Option<String>), Weak<Mutex<Clock>>>>> = LazyLock::new(Default::default);

impl Clock {
    fn at(began: Instant) -> Clock {
        Clock { began, first: None, written: Duration::ZERO, step: None, chars: 0 }
    }

    pub fn step_began(&mut self) {
        if let Some((from, to)) = self.step.take() {
            self.written += to - from;
        }
    }

    pub fn heard(&mut self, delta: &str, now: Instant) {
        self.first.get_or_insert(now);
        self.step.get_or_insert((now, now)).1 = now;
        self.chars += delta.encode_utf16().count();
    }

    fn timing(&self, zone_id: Option<String>, now: Instant) -> Option<Timing> {
        let first = self.first?;
        let age = now - first;
        let written = self.written + self.step.map_or(Duration::ZERO, |(from, to)| to - from);
        let ms = |d: Duration| d.as_millis() as u64;
        Some(Timing { zone_id, age_ms: ms(age), wait_ms: ms(first - self.began), idle_ms: ms(age.saturating_sub(written)), chars: self.chars })
    }
}

pub fn turn_began(chat_id: &str, lane: Option<&str>) -> Arc<Mutex<Clock>> {
    let clock = Arc::new(Mutex::new(Clock::at(Instant::now())));
    let mut clocks = CLOCKS.lock().unwrap();
    clocks.retain(|_, c| c.strong_count() > 0);
    clocks.insert((chat_id.to_string(), lane.map(str::to_string)), Arc::downgrade(&clock));
    clock
}

/// The zones beside the chat's own whose turns run now, also before their first word (when they have no timing yet).
pub fn lanes(chat_id: &str) -> Vec<String> {
    let clocks = CLOCKS.lock().unwrap();
    clocks.iter().filter(|((chat, _), c)| chat == chat_id && c.strong_count() > 0).filter_map(|((_, lane), _)| lane.clone()).collect()
}

pub fn timings(chat_id: &str) -> Vec<Timing> {
    let now = Instant::now();
    let clocks = CLOCKS.lock().unwrap();
    let mine = clocks.iter().filter(|((chat, _), _)| chat == chat_id);
    mine.filter_map(|((_, lane), c)| c.upgrade()?.lock().unwrap().timing(lane.clone(), now)).collect()
}

/// The answers being written now, by chat and lane (the zone beside the chat's own), each for as long as its stream holds it.
static LIVE: LazyLock<Mutex<HashMap<(String, Option<String>), (String, Weak<Mutex<(String, String)>>)>>> = LazyLock::new(Default::default);

/// An answer as far as it is written, for a page that opened part-way through it or lost the stream for a while.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Writing {
    pub zone_id: Option<String>,
    pub message_id: String,
    pub content: String,
    pub reasoning: String,
}

pub fn began(chat_id: &str, lane: Option<&str>, message_id: &str, said: &Said) {
    let mut live = LIVE.lock().unwrap();
    live.retain(|_, (_, said)| said.strong_count() > 0);
    live.insert((chat_id.to_string(), lane.map(str::to_string)), (message_id.to_string(), Arc::downgrade(said)));
}

pub fn writing(chat_id: &str) -> Vec<Writing> {
    let live = LIVE.lock().unwrap();
    let mine = live.iter().filter(|((chat, _), _)| chat == chat_id);
    mine.filter_map(|((_, lane), (id, said))| {
        let (content, reasoning) = said.upgrade()?.lock().unwrap().clone();
        Some(Writing { zone_id: lane.clone(), message_id: id.clone(), content, reasoning })
    })
    .collect()
}

/// Adds `delta` and says where it begins, counted as the page counts its text (UTF-16).
pub fn say(all: &mut String, len: &mut usize, delta: &str) -> usize {
    all.push_str(delta);
    let at = *len;
    *len += delta.encode_utf16().count();
    at
}

pub struct Answer {
    pub message_id: String,
    pub chat_id: String,
    pub turn_id: String,
    pub zone_id: Option<String>,
    pub active_zone_id: Option<String>,
}

/// The answers a [`Keeper`] saves, for the last save of all ([`save_now`]).
static KEPT: Mutex<Vec<(Arc<Answer>, Weak<Mutex<(String, String)>>)>> = Mutex::new(Vec::new());

/// What was said since each answer's last save. For quitting, when no more is coming.
pub async fn save_now(db: &SqlitePool) {
    let all = std::mem::take(&mut *KEPT.lock().unwrap());
    for (answer, said) in all {
        let Some((content, reasoning)) = said.upgrade().map(|s| s.lock().unwrap().clone()) else { continue };
        if content.is_empty() && reasoning.is_empty() {
            continue;
        }
        if let Err(e) = save(db, &answer, &content, &reasoning).await {
            tracing::warn!("the last words of an answer were not saved: {e}");
        }
    }
}

/// Saves `said` every [`EVERY`] until dropped.
pub struct Keeper(tokio::task::JoinHandle<()>);

impl Drop for Keeper {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub fn keep(db: &SqlitePool, answer: Answer, said: Said) -> Keeper {
    let (db, answer) = (db.clone(), Arc::new(answer));
    {
        let mut kept = KEPT.lock().unwrap();
        kept.retain(|(_, said)| said.strong_count() > 0);
        kept.push((answer.clone(), Arc::downgrade(&said)));
    }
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
    .bind(message_time(db, &a.chat_id, now_ts()).await?) // where its message goes, if it comes to that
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

type Row = (String, String, String, Option<String>, Option<String>, String, String, i64);

/// Every answer still here was cut off: make each its chat's message, and note it on the turn, which `resume` offers to
/// carry on. At start, and on the way out (before locked chats are sealed, or it would stay readable on disk). Each by
/// itself: one that can't be put back holds up no other.
pub async fn recover(db: &SqlitePool) -> AppResult<()> {
    let rows: Vec<Row> = sqlx::query_as("SELECT message_id, chat_id, turn_id, zone_id, active_zone_id, content, reasoning, at FROM partial_answers").fetch_all(db).await?;
    for row in rows {
        let id = row.0.clone();
        if let Err(e) = put_back(db, row).await {
            // A full or busy disk may be better at the next start; a row the database refuses never is.
            let refused = matches!(&e, crate::error::AppError::Db(sqlx::Error::Database(d)) if !matches!(d.kind(), sqlx::error::ErrorKind::Other));
            tracing::warn!("an answer cut off by a close was not put back{}: {e}", if refused { ", and is dropped" } else { "" });
            if refused {
                done(db, &id).await;
            }
        }
    }
    crate::checkpoints::link_cut_off(db, None).await;
    Ok(())
}

/// Its last save failed or its turn broke, and the chat went on: the zone answered again, or the exchange was deleted.
async fn is_old(db: &SqlitePool, (_, chat, turn, zone, _, _, _, at): &Row) -> AppResult<bool> {
    // `at` is a message's time. Where those run ahead of the log's, what was logged after the turn began is what came since.
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM session_events WHERE chat_id = ?1
            AND (created_at >= ?2 OR rowid > (SELECT rowid FROM session_events WHERE chat_id = ?1 AND turn_id = ?3 AND kind = 'turn_start'
                    AND json_valid(detail) AND json_extract(detail, '$.afterMessageAt') IS NOT NULL))
            AND (kind = 'messages_removed' OR (kind = 'turn_start' AND turn_id != ?3 AND zone_id IS ?4)))",
    )
    .bind(chat)
    .bind(at)
    .bind(turn)
    .bind(zone)
    .fetch_one(db)
    .await?)
}

/// A stopped turn that was left before it could save its answer: what is kept of it becomes the message.
pub async fn keep_stopped(db: &SqlitePool, turn_id: &str) -> AppResult<()> {
    let rows: Vec<Row> = sqlx::query_as("SELECT message_id, chat_id, turn_id, zone_id, active_zone_id, content, reasoning, at FROM partial_answers WHERE turn_id = ?1").bind(turn_id).fetch_all(db).await?;
    for row in rows {
        insert(db, &row).await?;
    }
    Ok(())
}

async fn put_back(db: &SqlitePool, row: Row) -> AppResult<()> {
    if is_old(db, &row).await? {
        done(db, &row.0).await;
        return Ok(());
    }
    if insert(db, &row).await? {
        crate::events::record(db, &row.1, Some(&row.2), row.3.as_deref(), super::resume::CUT_OFF, "MultiZone closed part-way through this answer", None).await;
    }
    Ok(())
}

/// The message in and the kept copy out, both or neither. False: the message was there already.
async fn insert(db: &SqlitePool, (id, chat, _, zone, active, content, reasoning, at): &Row) -> AppResult<bool> {
    let parts = if content.is_empty() { vec![] } else { vec![ContentPart::Text { text: content.clone() }] };
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let added = sqlx::query(
        "INSERT OR IGNORE INTO messages (id, chat_id, role, content, reasoning, zone_id, active_zone_id, created_at)
         VALUES (?1, ?2, 'assistant', ?3, ?4, ?5, ?6, ?7)",
    )
    .bind(id)
    .bind(chat)
    .bind(serde_json::to_string(&parts)?)
    .bind(Some(reasoning).filter(|r| !r.is_empty()))
    .bind(zone)
    .bind(active)
    .bind(at)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    sqlx::query("DELETE FROM partial_answers WHERE message_id = ?1").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(added > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_can_be_read_while_it_is_written_and_only_then() {
        let (said, mut len) = (Said::default(), 0);
        began("live-chat", None, "m1", &said);
        assert_eq!(say(&mut said.lock().unwrap().0, &mut len, "Tea \u{1F375} "), 0);
        assert_eq!(say(&mut said.lock().unwrap().0, &mut len, "first"), 7, "an emoji is two, as the page counts");
        assert_eq!(writing("live-chat"), [Writing { zone_id: None, message_id: "m1".into(), content: "Tea \u{1F375} first".into(), reasoning: String::new() }]);
        assert!(writing("another").is_empty());
        drop(said);
        assert!(writing("live-chat").is_empty(), "ended: its message says it");
    }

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

    #[tokio::test]
    async fn quitting_keeps_the_words_since_the_last_save() {
        let db = db().await;
        let said = Said::default();
        let _keeper = keep(&db, half("a", "t1", None), said.clone());
        said.lock().unwrap().0.push_str("The very last words");
        save_now(&db).await;
        recover(&db).await.unwrap();
        let kept: String = sqlx::query_scalar("SELECT content FROM messages WHERE id = 'a'").fetch_one(&db).await.unwrap();
        assert!(kept.contains("The very last words"));
    }

    #[tokio::test]
    async fn a_cut_off_answer_goes_under_its_question_when_the_clock_is_behind() {
        let db = db().await;
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('q', 'c', 'user', '[]', ?1)").bind(now_ts() + 600_000).execute(&db).await.unwrap();
        save(&db, &half("a", "t1", None), "Half", "").await.unwrap();
        recover(&db).await.unwrap();
        let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM messages ORDER BY created_at").fetch_all(&db).await.unwrap();
        assert_eq!(ids, ["q", "a"]);
    }

    async fn db() -> SqlitePool {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 't', 0, 0)").execute(&db).await.unwrap();
        db
    }

    fn half(id: &str, turn: &str, zone: Option<&str>) -> Answer {
        Answer { message_id: id.into(), chat_id: "c".into(), turn_id: turn.into(), zone_id: zone.map(String::from), active_zone_id: None }
    }

    /// As for a stopped answer: what the cut-off one changed can be undone from it, and from no other.
    #[tokio::test]
    async fn the_changes_of_an_answer_a_crash_cut_off_can_be_undone_from_it() {
        let db = db().await;
        let mut at = 0;
        let mut next = || { at += 10; at };
        let start = "INSERT INTO session_events (id, chat_id, turn_id, zone_id, kind, label, created_at) VALUES (?1, 'c', ?1, ?2, 'turn_start', '', ?3)";
        let step = "INSERT INTO messages (id, chat_id, role, content, zone_id, created_at) VALUES (?1, 'c', 'assistant', 'mzenc:v1:locked since', ?2, ?3)";
        // Nothing kept of `none`; `mid` was cut off in a call, `half` in the words after one; `side` is the zone beside it.
        for (sql, id, lane) in [(start, "none", None), (start, "mid", None), (step, "mid-1", None), (start, "half", None), (start, "side", Some("z")), (step, "half-1", None)] {
            sqlx::query(sql).bind(id).bind(lane).bind(next()).execute(&db).await.unwrap();
        }
        for (id, lane) in [("half", None), ("side", Some("z"))] {
            save(&db, &half(&format!("{id}-2"), id, lane), "Half", "").await.unwrap();
        }
        for turn in ["none", "mid", "half", "side", "review-1"] {
            sqlx::query("INSERT INTO checkpoints (id, chat_id, turn_id, zone_id, created_at, label) VALUES (?1, 'c', ?1, 'any', 0, 'write')").bind(turn).execute(&db).await.unwrap();
        }
        recover(&db).await.unwrap();
        let linked: Vec<(String, Option<String>)> = sqlx::query_as("SELECT id, message_id FROM checkpoints ORDER BY rowid").fetch_all(&db).await.unwrap();
        let linked: Vec<_> = linked.iter().map(|(t, m)| (t.as_str(), m.as_deref())).collect();
        assert_eq!(linked, [("none", None), ("mid", Some("mid-1")), ("half", Some("half-1")), ("side", Some("side-2")), ("review-1", None)]);
    }

    async fn count(db: &SqlitePool, table: &str) -> i64 {
        sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {table}")).fetch_one(db).await.unwrap()
    }

    #[tokio::test]
    async fn a_stopped_answer_of_a_deleted_zone_is_still_kept() {
        let db = db().await;
        save(&db, &half("a", "t1", Some("deleted zone")), "Half", "").await.unwrap();
        keep_stopped(&db, "t1").await.unwrap();
        let zone: Option<String> = sqlx::query_scalar("SELECT zone_id FROM messages WHERE id = 'a'").fetch_one(&db).await.unwrap();
        assert_eq!(zone.as_deref(), Some("deleted zone"), "still an answer beside the chat's own");
    }

    #[tokio::test]
    async fn one_answer_that_cannot_go_back_as_it_was_holds_up_no_other() {
        let db = db().await;
        save(&db, &half("a", "t1", Some("deleted zone")), "Panel half", "").await.unwrap();
        save(&db, &half("b", "t2", None), "The other half", "").await.unwrap();
        recover(&db).await.unwrap();
        let kept: Vec<(String, Option<String>)> = sqlx::query_as("SELECT content, zone_id FROM messages ORDER BY id").fetch_all(&db).await.unwrap();
        assert_eq!(kept.len(), 2, "{kept:?}");
        assert!(kept[0].0.contains("Panel half") && kept[0].1.as_deref() == Some("deleted zone"), "its zone is gone; its words are not, nor whose they were");
        assert_eq!(count(&db, "partial_answers").await, 0, "nothing stays readable outside the chat");
    }

    #[tokio::test]
    async fn a_stopped_turn_that_was_left_keeps_what_it_had_said() {
        let db = db().await;
        save(&db, &half("a", "t1", None), "Said so far", "").await.unwrap();
        save(&db, &half("b", "t2", None), "Another turn's", "").await.unwrap();
        keep_stopped(&db, "t1").await.unwrap();
        let kept: Vec<String> = sqlx::query_scalar("SELECT content FROM messages").fetch_all(&db).await.unwrap();
        assert!(kept.len() == 1 && kept[0].contains("Said so far"), "{kept:?}");
        assert_eq!(count(&db, "partial_answers").await, 1);
    }

    /// The last save of an answer failed (a full disk), or the turn broke: its half stays behind, and the chat goes on.
    #[tokio::test]
    async fn an_old_half_does_not_come_back_once_the_chat_went_on() {
        let db = db().await;
        crate::events::record(&db, "c", Some("t1"), None, "turn_start", "x", None).await;
        save(&db, &half("a", "t1", None), "Old half", "").await.unwrap();
        crate::events::record(&db, "c", Some("p1"), Some("z"), "turn_start", "another zone's turn, beside it", None).await;
        crate::events::record(&db, "c", Some("t2"), None, "turn_start", "x", None).await;
        recover(&db).await.unwrap();
        assert_eq!((count(&db, "messages").await, count(&db, "partial_answers").await), (0, 0), "answered again since");

        save(&db, &half("b", "t2", None), "Removed half", "").await.unwrap();
        crate::events::record(&db, "c", None, None, "messages_removed", "x", None).await;
        recover(&db).await.unwrap();
        assert_eq!((count(&db, "messages").await, count(&db, "partial_answers").await), (0, 0), "the exchange was deleted");

        tokio::time::sleep(Duration::from_millis(3)).await;
        crate::events::record(&db, "c", Some("t3"), None, "turn_start", "x", None).await;
        save(&db, &half("d", "t3", None), "Live half", "").await.unwrap();
        crate::events::record(&db, "c", Some("p2"), Some("z"), "turn_start", "another zone's turn, beside it", None).await;
        recover(&db).await.unwrap();
        assert_eq!(count(&db, "messages").await, 1, "the last turn's half is kept");
    }

    #[test]
    fn a_turns_timing_is_an_age_and_leaves_out_what_was_not_writing() {
        let t0 = Instant::now();
        let at = |s| t0 + Duration::from_secs(s);
        let mut c = Clock::at(t0);
        assert_eq!(c.timing(None, at(1)), None, "no word yet");
        c.heard("abcd", at(2));
        c.heard("ef", at(6));
        c.step_began(); // ten seconds of tools
        c.heard("gh", at(16));
        c.heard("ij", at(17));
        assert_eq!(c.timing(None, at(20)), Some(Timing { zone_id: None, age_ms: 18_000, wait_ms: 2000, idle_ms: 13_000, chars: 10 }));

        let turn = turn_began("clock-chat", Some("z"));
        turn.lock().unwrap().heard("abc", Instant::now());
        assert_eq!(timings("clock-chat").iter().map(|t| (t.zone_id.as_deref(), t.chars)).collect::<Vec<_>>(), [(Some("z"), 3)]);
        drop(turn);
        assert_eq!(timings("clock-chat"), [], "an ended turn has none");
    }

    /// The chat's last message has an ordinary time, or one an hour ahead (a device with a wrong clock wrote it).
    #[tokio::test]
    async fn an_old_half_stays_away_whatever_the_time_of_the_last_message() {
        for ahead in [0, 3_600_000] {
            let db = db().await;
            let wait = || tokio::time::sleep(Duration::from_millis(3));
            let event = |turn: &'static str, lane: Option<&'static str>, kind: &'static str| {
                let db = db.clone();
                async move { crate::events::record(&db, "c", (!turn.is_empty()).then_some(turn), lane, kind, "x", None).await }
            };
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('q', 'c', 'user', '[]', ?1)").bind(now_ts() + ahead).execute(&db).await.unwrap();
            wait().await;
            event("t1", None, "turn_start").await;
            save(&db, &half("a", "t1", None), "Old half", "").await.unwrap();
            wait().await;
            event("t2", None, "turn_start").await;
            recover(&db).await.unwrap();
            assert_eq!(count(&db, "messages").await, 1, "answered again since ({ahead})");

            save(&db, &half("b", "t2", None), "Removed half", "").await.unwrap();
            wait().await;
            event("", None, "messages_removed").await;
            recover(&db).await.unwrap();
            assert_eq!((count(&db, "messages").await, count(&db, "partial_answers").await), (1, 0), "the exchange was deleted ({ahead})");

            wait().await;
            event("t3", None, "turn_start").await;
            save(&db, &half("d", "t3", None), "Live half", "").await.unwrap();
            event("p", Some("z"), "turn_start").await;
            recover(&db).await.unwrap();
            let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM messages ORDER BY created_at, rowid").fetch_all(&db).await.unwrap();
            assert_eq!(ids, ["q", "d"], "the last turn's half is kept, under its question ({ahead})");
        }
    }
}
