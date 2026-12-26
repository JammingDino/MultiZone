//! Secrets that must not sit in the database as plain text: an IMAP app
//! password, a Google refresh token (docs/TRIGGERS.md, docs/GOOGLE.md §4).
//!
//! On macOS they go to the login keychain, one generic password per key under
//! the service "MultiZone" (with the profile's name for a test profile that asks
//! for the keychain). Elsewhere (the phone, Linux, Windows), with
//! `MULTIZONE_SECRETS=db`, and in a test profile (`MULTIZONE_PROFILE`) without
//! `MULTIZONE_SECRETS=keychain`, they go to the `secrets` table. shortcut: the
//! table is plain text like provider keys; seal it with the phone-keystore
//! approach when that lands.
//!
//! [`get`] answers `Ok(None)` only for a secret that is not there. One that is
//! there and could not be read is an error, in words for the user.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use crate::error::{AppError, AppResult};
use sqlx::SqlitePool;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// How long a read waits for macOS, whose question may stand on a screen nobody looks at.
#[cfg_attr(test, allow(dead_code))]
const LIMIT: Duration = Duration::from_secs(10);

const REFUSED: &str = "macOS didn't let MultiZone read this from the keychain. It is still saved there. Open Settings → Secrets, press Ask again and choose Always Allow.";
const WAITING: &str = "macOS is asking whether MultiZone may read its keychain, and nobody has answered yet. Choose Always Allow in that window, on the computer MultiZone runs on, then try again.";
const FAILED: &str = "The keychain couldn't be read just now (it may be locked). What is saved there is still there. Try again in a moment.";
const IN_THE_KEYCHAIN: &str = "This is still saved in the Mac's keychain, which a test profile no longer uses by itself. Start it with MULTIZONE_SECRETS=keychain to use it, or save it here again.";

/// What the keychain said about one item.
pub enum Read {
    Value(String),
    Missing,
    /// Someone said no, or closed the question.
    Refused,
    /// No answer, and nobody was asked.
    Failed,
}

pub trait Source: Send + Sync {
    fn read(&self, key: &str) -> Read;
    fn write(&self, key: &str, value: &str) -> Result<(), String>;
    fn delete(&self, key: &str);
}

#[derive(Default)]
struct State {
    /// Read or saved since the app started. macOS asks again at every read after a plain "Allow".
    known: HashMap<String, String>,
    /// Not asked about again until the user says so ([`ask_again`]) or saves a new value.
    refused: BTreeSet<String>,
    /// A question outlived its reader and is still on the screen: no second one beside it.
    open: bool,
    /// Counts saves and deletes: a value read across one is old.
    changes: u64,
}

pub struct Keychain {
    source: Box<dyn Source>,
    limit: Duration,
    /// One question at a time.
    turn: tokio::sync::Mutex<()>,
    state: Mutex<State>,
}

fn unread(why: &str) -> AppError {
    AppError::Other(why.into())
}

impl Keychain {
    pub fn new(source: Box<dyn Source>, limit: Duration) -> Arc<Self> {
        Arc::new(Keychain { source, limit, turn: Default::default(), state: Default::default() })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The answer that needs no question.
    fn settled(&self, key: &str) -> Option<AppResult<Option<String>>> {
        let s = self.state();
        match s.known.get(key) {
            Some(v) => Some(Ok(Some(v.clone()))),
            None if s.refused.contains(key) => Some(Err(unread(REFUSED))),
            None if s.open => Some(Err(unread(WAITING))),
            None => None,
        }
    }

    async fn read(self: &Arc<Self>, key: &str) -> AppResult<Option<String>> {
        if let Some(r) = self.settled(key) {
            return r;
        }
        // On a task of its own: a caller that gives up must not make room for a second question.
        let (me, key) = (self.clone(), key.to_string());
        tokio::spawn(async move { me.ask(key).await }).await.map_err(|e| AppError::Other(e.to_string()))?
    }

    async fn ask(self: Arc<Self>, key: String) -> AppResult<Option<String>> {
        let _turn = self.turn.lock().await;
        if let Some(r) = self.settled(&key) {
            return r;
        }
        let changes = self.state().changes;
        let (tx, mut rx) = tokio::sync::oneshot::channel();
        let (me, k) = (self.clone(), key.clone());
        // A plain thread: the app can quit while macOS still waits for an answer.
        std::thread::spawn(move || {
            let got = me.source.read(&k);
            let mut s = me.state();
            // Too late: the value goes nowhere (a newer one may be saved by now), only the question is over.
            if let Err(late) = tx.send(got) {
                s.open = false;
                if matches!(late, Read::Refused) {
                    s.refused.insert(k);
                }
            }
        });
        let got = match tokio::time::timeout(self.limit, &mut rx).await {
            Ok(got) => got.ok(),
            Err(_) => {
                let mut s = self.state();
                // Under the lock the thread answers under: it came just now, or it comes too late.
                match rx.try_recv() {
                    Ok(got) => Some(got),
                    Err(_) => {
                        s.open = true;
                        rx.close();
                        return Err(unread(WAITING));
                    }
                }
            }
        };
        let mut s = self.state();
        match got {
            Some(Read::Value(v)) => {
                if s.changes == changes {
                    s.known.insert(key, v.clone());
                }
                Ok(Some(v))
            }
            Some(Read::Missing) => Ok(None),
            Some(Read::Refused) => {
                s.refused.insert(key);
                Err(unread(REFUSED))
            }
            Some(Read::Failed) | None => Err(unread(FAILED)),
        }
    }

    async fn write(self: &Arc<Self>, key: &str, value: &str) -> AppResult<()> {
        let (me, k, v) = (self.clone(), key.to_string(), value.to_string());
        tokio::task::spawn_blocking(move || {
            me.source.write(&k, &v).map_err(|e| AppError::Other(format!("couldn't save to the keychain: {e}")))?;
            let mut s = me.state();
            s.changes += 1;
            s.refused.remove(&k);
            s.known.insert(k, v);
            Ok(())
        })
        .await
        .map_err(|e| AppError::Other(e.to_string()))?
    }

    async fn delete(self: &Arc<Self>, key: &str) {
        let (me, k) = (self.clone(), key.to_string());
        let _ = tokio::task::spawn_blocking(move || {
            me.source.delete(&k);
            let mut s = me.state();
            s.changes += 1;
            s.refused.remove(&k);
            s.known.remove(&k);
        })
        .await;
    }
}

/// What the keychain's error means. Only an answer of no is kept until the user asks again: anything else (locked, busy,
/// not running) may read well the next time.
#[cfg(any(target_os = "macos", test))]
fn unreadable(code: i32) -> Read {
    match code {
        -25300 => Read::Missing, // errSecItemNotFound
        // errSecUserCanceled, errSecAuthFailed, errSecNoAccessForItem, errSecMissingEntitlement
        -128 | -25293 | -25243 | -34018 => Read::Refused,
        _ => Read::Failed,
    }
}

#[cfg(all(target_os = "macos", not(test)))]
struct Login;

#[cfg(all(target_os = "macos", not(test)))]
impl Login {
    fn service() -> String {
        match crate::util::profile() {
            Some(p) => format!("MultiZone ({p})"),
            None => "MultiZone".into(),
        }
    }
}

#[cfg(all(target_os = "macos", not(test)))]
impl Source for Login {
    fn read(&self, key: &str) -> Read {
        match security_framework::passwords::get_generic_password(&Self::service(), key) {
            Ok(b) => Read::Value(String::from_utf8_lossy(&b).into_owned()),
            Err(e) => {
                let why = unreadable(e.code());
                if !matches!(why, Read::Missing) {
                    tracing::warn!("the keychain didn't give {key}: {}", e.code());
                }
                why
            }
        }
    }
    fn write(&self, key: &str, value: &str) -> Result<(), String> {
        security_framework::passwords::set_generic_password(&Self::service(), key, value.as_bytes()).map_err(|e| e.to_string())
    }
    fn delete(&self, key: &str) {
        let _ = security_framework::passwords::delete_generic_password(&Self::service(), key);
    }
}

/// `MULTIZONE_SECRETS` decides; without it only the app itself uses the keychain, never a test profile.
fn wanted(setting: Option<&str>, profile: bool) -> bool {
    match setting {
        Some("db") => false,
        Some("keychain") => true,
        _ => !profile,
    }
}

#[cfg(all(target_os = "macos", not(test)))]
fn keychain() -> Option<Arc<Keychain>> {
    static K: std::sync::LazyLock<Option<Arc<Keychain>>> = std::sync::LazyLock::new(|| {
        wanted(std::env::var("MULTIZONE_SECRETS").ok().as_deref(), crate::util::profile().is_some()).then(|| Keychain::new(Box::new(Login), LIMIT))
    });
    K.clone()
}

#[cfg(all(not(target_os = "macos"), not(test)))]
fn keychain() -> Option<Arc<Keychain>> {
    None
}

/// Tests never reach the real one: they get what they put here, or the table.
#[cfg(test)]
fn keychain() -> Option<Arc<Keychain>> {
    fake::CURRENT.with_borrow(|k| k.clone())
}

async fn row(db: &SqlitePool, key: &str) -> AppResult<Option<String>> {
    Ok(sqlx::query_scalar("SELECT value FROM secrets WHERE key = ?1").bind(key).fetch_optional(db).await?)
}

pub async fn set(db: &SqlitePool, key: &str, value: &str) -> AppResult<()> {
    if let Some(k) = keychain() {
        return k.write(key, value).await;
    }
    sqlx::query("INSERT INTO secrets (key, value, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at")
        .bind(key)
        .bind(value)
        .bind(crate::commands::now_ts())
        .execute(db)
        .await?;
    Ok(())
}

/// `None`: there is no such secret. An error: there may well be, and it couldn't be read, so nothing may
/// be deleted, ended or written over for want of it.
pub async fn get(db: &SqlitePool, key: &str) -> AppResult<Option<String>> {
    if let Some(k) = keychain() {
        // A profile that kept its secrets in the table before it was told to use the keychain.
        return match k.read(key).await? {
            None => row(db, key).await,
            v => Ok(v),
        };
    }
    let v = row(db, key).await?;
    if v.is_none() && cfg!(target_os = "macos") && recorded(db, key).await {
        return Err(unread(IN_THE_KEYCHAIN));
    }
    Ok(v)
}

pub async fn delete(db: &SqlitePool, key: &str) -> AppResult<()> {
    if let Some(k) = keychain() {
        k.delete(key).await;
    }
    sqlx::query("DELETE FROM secrets WHERE key = ?1").bind(key).execute(db).await?;
    Ok(())
}

/// Does the rest of the database say this secret was saved? Then a table without it is not where it is.
async fn recorded(db: &SqlitePool, key: &str) -> bool {
    let has = |sql: &'static str, id: String| async move { sqlx::query_scalar::<_, i64>(sql).bind(id).fetch_optional(db).await.ok().flatten().is_some() };
    if let Some(name) = key.strip_prefix("user_secret:") {
        crate::secrets::names(db).await.map_or(true, |all| all.iter().any(|n| n == name))
    } else if let Some(board) = key.strip_prefix("joined-board:") {
        has("SELECT 1 FROM joined_boards WHERE board_id = ?1 AND ended_at IS NULL", board.into()).await
    } else if let Some(id) = key.strip_prefix("trigger:").and_then(|k| k.strip_suffix(":imap")) {
        // One that is on, or has looked before, had its password.
        has("SELECT 1 FROM triggers WHERE id = ?1 AND (enabled = 1 OR json_extract(state, '$.lastPollAt') IS NOT NULL)", id.into()).await
    } else {
        crate::google::signed_in(db, key).await
    }
}

/// Is this one known to be unreadable for now? Never asks.
pub fn is_unread(key: &str) -> bool {
    keychain().is_some_and(|k| matches!(k.settled(key), Some(Err(_))))
}

#[derive(Debug, PartialEq, serde::Serialize)]
pub struct Status {
    /// How many saved secrets macOS refused.
    pub refused: usize,
    /// macOS's question is on the screen, unanswered.
    pub waiting: bool,
}

pub fn status() -> Status {
    keychain().map_or(Status { refused: 0, waiting: false }, |k| {
        let s = k.state();
        Status { refused: s.refused.len(), waiting: s.open }
    })
}

/// The user's "Ask again": macOS asks once more for each secret it refused, up to the first that stays shut.
pub async fn ask_again() -> Status {
    if let Some(k) = keychain() {
        let keys: Vec<String> = k.state().refused.iter().cloned().collect();
        for key in keys {
            k.state().refused.remove(&key);
            if k.read(&key).await.is_err() {
                // No answer yet: it is not forgotten, and once the window is answered the next read is free to go.
                break;
            }
        }
    }
    status()
}

#[cfg(test)]
pub mod fake {
    use super::*;

    thread_local! {
        /// A test's own keychain: `#[tokio::test]` stays on one thread, so others never see it.
        pub static CURRENT: std::cell::RefCell<Option<Arc<Keychain>>> = const { std::cell::RefCell::new(None) };
    }

    /// What it does when asked.
    #[derive(Clone, Copy, PartialEq)]
    pub enum Mood {
        Opens,
        Refuses,
        Fails,
        /// Answers only once told to open or refuse.
        Hangs,
    }

    pub struct Fake {
        pub items: Mutex<HashMap<String, String>>,
        pub mood: Mutex<Mood>,
        pub asked: Mutex<Vec<String>>,
    }

    struct Shared(Arc<Fake>);

    impl Source for Shared {
        fn read(&self, key: &str) -> Read {
            let Some(v) = self.0.items.lock().unwrap().get(key).cloned() else { return Read::Missing };
            self.0.asked.lock().unwrap().push(key.into());
            // A test that fails before it answers would otherwise keep its runtime, and the whole run, from ending.
            let until = std::time::Instant::now() + Duration::from_secs(60);
            loop {
                let mood = *self.0.mood.lock().unwrap();
                match mood {
                    Mood::Opens => return Read::Value(v),
                    Mood::Refuses => return Read::Refused,
                    Mood::Fails => return Read::Failed,
                    Mood::Hangs => {
                        assert!(std::time::Instant::now() < until, "a test left the keychain hanging for a minute");
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
            }
        }
        fn write(&self, key: &str, value: &str) -> Result<(), String> {
            self.0.items.lock().unwrap().insert(key.into(), value.into());
            Ok(())
        }
        fn delete(&self, key: &str) {
            self.0.items.lock().unwrap().remove(key);
        }
    }

    impl Fake {
        pub fn mood(&self, m: Mood) {
            *self.mood.lock().unwrap() = m;
        }
        pub fn asked(&self) -> usize {
            self.asked.lock().unwrap().len()
        }
        pub fn holds(&self, key: &str) -> Option<String> {
            self.items.lock().unwrap().get(key).cloned()
        }
    }

    /// This test's keychain from here on, as the app finds it at a start: what is in it, and nothing read yet.
    pub fn keychain(mood: Mood, items: &[(&str, &str)]) -> Arc<Fake> {
        let f = Arc::new(Fake {
            items: Mutex::new(items.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()),
            mood: Mutex::new(mood),
            asked: Default::default(),
        });
        CURRENT.set(Some(Keychain::new(Box::new(Shared(f.clone())), Duration::from_millis(60))));
        f
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{keychain as fake, Mood};
    use super::*;

    async fn db() -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        db
    }

    #[test]
    fn only_a_no_counts_as_refused() {
        assert!(matches!(unreadable(-25300), Read::Missing));
        for code in [-128, -25293, -25243, -34018] {
            assert!(matches!(unreadable(code), Read::Refused), "{code}");
        }
        // Locked with nobody to ask, not available, no such keychain, a parameter, an I/O error, the service gone.
        for code in [-25308, -25291, -25294, -50, -36, -67585, -26276] {
            assert!(matches!(unreadable(code), Read::Failed), "{code}");
        }
    }

    async fn why(db: &SqlitePool, key: &str) -> String {
        get(db, key).await.unwrap_err().to_string()
    }

    /// The question's thread has ended.
    async fn answered() {
        let waiting = async { while status().waiting { tokio::time::sleep(Duration::from_millis(5)).await } };
        tokio::time::timeout(Duration::from_secs(60), waiting).await.expect("the question's thread never ended");
    }

    #[tokio::test]
    async fn the_database_fallback_round_trips() {
        let db = db().await;
        assert_eq!(get(&db, "k").await.unwrap(), None);
        set(&db, "k", "one").await.unwrap();
        set(&db, "k", "two").await.unwrap();
        assert_eq!(get(&db, "k").await.unwrap().as_deref(), Some("two"));
        delete(&db, "k").await.unwrap();
        assert_eq!(get(&db, "k").await.unwrap(), None);
    }

    #[test]
    fn a_test_profile_stays_off_the_keychain_unless_told() {
        assert!(wanted(None, false) && wanted(Some("keychain"), true) && wanted(Some(""), false));
        assert!(!wanted(None, true) && !wanted(Some("db"), false) && !wanted(Some("db"), true));
    }

    #[tokio::test]
    async fn refused_is_not_missing_and_is_not_asked_again_by_itself() {
        let db = db().await;
        let f = fake(Mood::Refuses, &[("k", "v"), ("other", "w")]);
        assert_eq!(get(&db, "nothing").await.unwrap(), None, "not there is still not there");
        for _ in 0..3 {
            assert_eq!(why(&db, "k").await, REFUSED);
        }
        assert_eq!(f.asked(), 1, "one question, however often it is wanted");
        assert!(is_unread("k") && !is_unread("nothing"));
        assert_eq!(why(&db, "other").await, REFUSED);
        assert_eq!(status(), Status { refused: 2, waiting: false });
        // Still no: the first one is asked about, the rest wait.
        assert_eq!(ask_again().await, Status { refused: 2, waiting: false });
        assert_eq!(f.asked(), 3);
        f.mood(Mood::Opens);
        assert_eq!(ask_again().await, Status { refused: 0, waiting: false });
        assert_eq!(get(&db, "k").await.unwrap().as_deref(), Some("v"));
        assert_eq!(f.asked(), 5, "read once, then known");
        // A new value is the user's answer too.
        f.mood(Mood::Refuses);
        let f = fake(Mood::Refuses, &[("k", "v")]);
        assert!(get(&db, "k").await.is_err());
        set(&db, "k", "new").await.unwrap();
        assert_eq!((get(&db, "k").await.unwrap().as_deref(), f.asked()), (Some("new"), 1));
        delete(&db, "k").await.unwrap();
        assert_eq!(get(&db, "k").await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_failure_nobody_was_asked_about_is_tried_again() {
        let db = db().await;
        let f = fake(Mood::Fails, &[("k", "v")]);
        assert_eq!(why(&db, "k").await, FAILED);
        f.mood(Mood::Opens);
        assert_eq!(get(&db, "k").await.unwrap().as_deref(), Some("v"));
    }

    #[tokio::test]
    async fn an_unanswered_question_ends_the_wait_and_stays_the_only_one() {
        let db = db().await;
        let f = fake(Mood::Hangs, &[("k", "old"), ("other", "w")]);
        let (a, b, c) = tokio::join!(get(&db, "k"), get(&db, "k"), get(&db, "other"));
        assert!(a.is_err() && b.is_err() && c.is_err());
        assert_eq!(why(&db, "k").await, WAITING);
        assert_eq!((f.asked(), status().waiting), (1, true), "one window, whoever wants what");
        assert!(ask_again().await.waiting && f.asked() == 1);
        // A new value is saved while the window is open; the old one then comes too late.
        set(&db, "k", "new").await.unwrap();
        f.mood(Mood::Opens);
        answered().await;
        assert_eq!(get(&db, "k").await.unwrap().as_deref(), Some("new"));
        assert_eq!(f.holds("k").as_deref(), Some("new"), "the late answer was written nowhere");
        assert_eq!(get(&db, "other").await.unwrap().as_deref(), Some("w"), "answered: the next may ask");
    }

    #[tokio::test]
    async fn a_late_no_is_a_no() {
        let db = db().await;
        let f = fake(Mood::Hangs, &[("k", "v")]);
        assert!(get(&db, "k").await.is_err());
        f.mood(Mood::Refuses);
        answered().await;
        assert_eq!(why(&db, "k").await, REFUSED);
        assert_eq!(f.asked(), 1);
    }

    #[tokio::test]
    async fn a_reader_that_gives_up_leaves_no_room_for_a_second_question() {
        let db = db().await;
        let f = fake(Mood::Hangs, &[("k", "v")]);
        assert!(tokio::time::timeout(Duration::from_millis(5), get(&db, "k")).await.is_err());
        assert_eq!(why(&db, "k").await, WAITING);
        assert_eq!(f.asked(), 1);
        f.mood(Mood::Opens);
        answered().await;
    }

    /// A test profile that kept its secrets in the keychain, started without being told to use it.
    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn what_a_profile_left_in_the_keychain_is_not_called_missing() {
        let db = db().await;
        let sql = "INSERT INTO settings (key, value) VALUES ('user_secrets', '[\"TOKEN\"]'), ('google_connection', '{\"connectedAt\": 1}');
                   INSERT INTO boards (id, title, created_at, updated_at) VALUES ('b', 'B', 0, 0), ('over', 'B', 0, 0);
                   INSERT INTO joined_boards (board_id, host, guest_id, name, created_at, ended_at) VALUES ('b', 'h', 'g', 'n', 0, NULL), ('over', 'h', 'g', 'n', 0, 5);
                   INSERT INTO triggers (id, name, kind, prompt, config, enabled, created_at, updated_at) VALUES ('t', 'T', 'imap', '', '{}', 1, 0, 0), ('new', 'T', 'imap', '', '{}', 0, 0, 0)";
        sqlx::raw_sql(sql).execute(&db).await.unwrap();
        for key in ["user_secret:TOKEN", "joined-board:b", "trigger:t:imap", "google:refresh"] {
            assert_eq!(why(&db, key).await, IN_THE_KEYCHAIN, "{key}");
        }
        for key in ["user_secret:OTHER", "joined-board:over", "trigger:new:imap", "trigger:none:imap"] {
            assert_eq!(get(&db, key).await.unwrap(), None, "{key}");
        }
        set(&db, "user_secret:TOKEN", "typed again").await.unwrap();
        assert_eq!(get(&db, "user_secret:TOKEN").await.unwrap().as_deref(), Some("typed again"));
        // Told to use the keychain, it finds both what is there and what it saved in the table meanwhile.
        fake(Mood::Opens, &[("trigger:t:imap", "pw")]);
        assert_eq!(get(&db, "trigger:t:imap").await.unwrap().as_deref(), Some("pw"));
        assert_eq!(get(&db, "user_secret:TOKEN").await.unwrap().as_deref(), Some("typed again"));
    }
}
