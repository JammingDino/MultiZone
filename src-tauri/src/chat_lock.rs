//! Chat locks (0.20.0): a chat that needs a password before it is shown.
//!
//! Two halves. Access: the window shows an unlock screen instead of the
//! transcript, and every path that would read the chat back out — the API,
//! search, export, the markdown mirror, another chat's tools, a scheduled run —
//! refuses or leaves it out while it is locked. Encryption (0.21): while nobody
//! has it open, its messages, title and files (and since 2 Dec the plans,
//! research runs and memories that quote it) are ciphertext on disk, so a
//! database viewer or a copied file shows nothing — see [`seal`] for the keys,
//! the format and when it happens.
//!
//! A lock covers the chat's branches and sub-agent chats too, by walking
//! `parent_chat_id`: a branch holds a copy of the parent's history and a
//! sub-agent's brief is often the parent's words, so locking only the one row
//! would leave the same text a click away.
//!
//! Two kinds:
//! - `chat` — its own password, hashed into `chats.lock_hash`.
//! - `app` — the one app password (`app_lock`), shared by every such chat.
//!
//! The app password also opens a `chat`-kind lock, which is the whole recovery
//! story for a forgotten per-chat password. With no app password set, a
//! forgotten one cannot be recovered from the app, and since 30 Nov the chat
//! can't be deleted without it either (`ensure_may_delete`).
//!
//! Agents may *lock* (`POST /api/chats/:id/lock`, app password only) and
//! nothing else: removing a lock and setting or changing a password are Tauri
//! commands with no route, and `app_control` refuses those paths by name
//! besides.
//!
//! An unlock belongs to whoever typed the password (0.21): the window, one
//! paired device, or one browser tab on this machine — see [`Holder`]. The
//! phone unlocking a chat opens it on the phone and nowhere else. The static
//! API token (scripts, and `app_control` in-process) holds none and cannot get
//! one: it is shared by everything on this machine that can read the setting,
//! so it is not anybody in particular. Every unlock closes again after the idle
//! time (`chatLockIdleMinutes`), when the window is hidden to the tray, when
//! the OS screen locks (the window's and this machine's browser tabs';
//! `screen_lock`), and when the app restarts.

use crate::error::{AppError, AppResult};
use crate::remote::DeviceAuth;
use crate::state::AppState;
use crate::util::clock::Moment;
use base64::Engine;
use hmac::{Hmac, Mac};
use serde::Serialize;
use serde_json::Value;
use sha2::Sha256;
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

pub mod results;
pub mod seal;

/// What no key opens reads as that to a person and to a model; the rows keep what they have.
pub fn say_unreadable(rows: &mut [crate::db::models::Message]) {
    for m in rows {
        if seal::is_sealed(&m.content) {
            m.content = serde_json::json!([{ "type": "text", "text": "*This message couldn't be decrypted.*" }]).to_string();
        }
        for v in [&mut m.reasoning, &mut m.tool_calls] {
            if v.as_deref().is_some_and(seal::is_sealed) {
                *v = None;
            }
        }
    }
}

/// PBKDF2-HMAC-SHA256 rounds — OWASP's 2023 figure. Stored in the hash, so
/// raising it later only affects new passwords. The tests' are few, so they
/// run in a debug build.
const ITERATIONS: u32 = if cfg!(test) { 1_000 } else { 600_000 };
const SCHEME: &str = "pbkdf2-sha256";

pub const KIND_CHAT: &str = "chat";
pub const KIND_APP: &str = "app";

pub const LOCKED_MESSAGE: &str =
    "this chat is locked; it opens only where its password is typed — the MultiZone window, or a paired device or browser tab for itself";

// ─── Hashing ──────────────────────────────────────────────────────────────────

/// PBKDF2 with a single 32-byte block (RFC 8018 §5.2), which is all a
/// SHA-256-sized key needs. Written out rather than pulling in the `pbkdf2`
/// crate: it is the loop below, over the `hmac` and `sha2` already in the tree.
fn derive(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 32] {
    let keyed = Hmac::<Sha256>::new_from_slice(password).expect("HMAC takes a key of any length");
    let mut mac = keyed.clone();
    mac.update(salt);
    mac.update(&1u32.to_be_bytes());
    let mut u: [u8; 32] = mac.finalize().into_bytes().into();
    let mut out = u;
    for _ in 1..iterations {
        let mut mac = keyed.clone();
        mac.update(&u);
        u = mac.finalize().into_bytes().into();
        for (o, x) in out.iter_mut().zip(u.iter()) {
            *o ^= x;
        }
    }
    out
}

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD_NO_PAD
}

fn hash_with(password: &str, iterations: u32) -> String {
    let salt: [u8; 16] = rand::random();
    let key = derive(password.as_bytes(), &salt, iterations);
    format!("{SCHEME}${iterations}${}${}", b64().encode(salt), b64().encode(key))
}

/// A salted, slow hash of `password`, self-describing:
/// `pbkdf2-sha256$<iterations>$<salt>$<key>`.
pub fn hash_password(password: &str) -> String {
    hash_with(password, ITERATIONS)
}

/// Whether `password` matches `stored`. Anything malformed is a mismatch.
pub fn verify_password(password: &str, stored: &str) -> bool {
    let mut parts = stored.split('$');
    let (Some(SCHEME), Some(iters), Some(salt), Some(key), None) =
        (parts.next(), parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let (Ok(iters), Ok(salt), Ok(key)) =
        (iters.parse::<u32>(), b64().decode(salt), b64().decode(key))
    else {
        return false;
    };
    if iters == 0 || key.len() != 32 {
        return false;
    }
    let got = derive(password.as_bytes(), &salt, iters);
    // Constant time: every byte is compared whatever the first difference.
    got.iter().zip(key.iter()).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
}

// 600k rounds is a fraction of a second of CPU: run it on the blocking pool so
// it never stalls an async worker that is streaming someone else's turn.
async fn hash_blocking(password: String) -> String {
    tokio::task::spawn_blocking(move || hash_password(&password)).await.expect("hashing panicked")
}

async fn verify_blocking(password: &str, stored: String) -> bool {
    let password = password.to_owned();
    tokio::task::spawn_blocking(move || verify_password(&password, &stored)).await.expect("hashing panicked")
}

// ─── Who holds an unlock ──────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Holder {
    /// The desktop window, over IPC.
    Window,
    /// A paired phone or tablet, by device id.
    Device(String),
    /// A browser tab on this machine (`remote::local`), by session.
    Browser(String),
    /// The static API token — scripts, and `app_control` from inside a turn.
    /// Never holds an unlock.
    Nobody,
}

impl Holder {
    /// Who an API request is, from what the auth layer recorded.
    pub fn of(auth: Option<&DeviceAuth>) -> Holder {
        match auth {
            Some(DeviceAuth::Device(d)) => Holder::Device(d.id.clone()),
            Some(DeviceAuth::LocalBrowser(session)) => Holder::Browser(session.clone()),
            _ => Holder::Nobody,
        }
    }

    fn remote(&self) -> bool {
        matches!(self, Holder::Device(_) | Holder::Browser(_))
    }
}

tokio::task_local! {
    static HOLDER: Holder;
    /// Set while a call an agent makes through `app_control` is served.
    static AGENT: bool;
}

/// Whose unlocks apply to the code running now. The API's lock layer sets it
/// for every request; anything outside a request is the window's own IPC or
/// work the window started. A task that loses the scope falls back to the
/// window, which only ever grants what the window already has, and only to
/// code that already passed a check inside the same lock (see
/// [`ensure_reachable`]).
pub fn current_holder() -> Holder {
    HOLDER.try_with(Clone::clone).unwrap_or(Holder::Window)
}

pub fn as_holder<F: Future>(holder: Holder, fut: F) -> impl Future<Output = F::Output> {
    HOLDER.scope(holder, fut)
}

pub fn as_agent<F: Future>(fut: F) -> impl Future<Output = F::Output> {
    AGENT.scope(true, fut)
}

/// Does an agent's own call to the app run this now? What it sends is then not the user's message.
pub fn by_agent() -> bool {
    AGENT.try_with(|b| *b).unwrap_or(false)
}

/// `fut`, run as whoever is running now — for a `tokio::spawn` inside a turn
/// or a request, which would otherwise start a task without the scope.
pub fn carry<F: Future>(fut: F) -> impl Future<Output = F::Output> {
    AGENT.scope(by_agent(), as_holder(current_holder(), fut))
}

// ─── Session unlocks ──────────────────────────────────────────────────────────

struct Session {
    roots: HashSet<String>,
    active: Moment,
}

/// Lock roots each holder has unlocked since the app started. In memory only,
/// so a restart locks everything again. `now` and the idle limit are passed in
/// so expiry is testable without sleeping.
#[derive(Default)]
struct Sessions {
    by: HashMap<Holder, Session>,
    /// Something ran out since the sweeper last looked: the screens it was open on aren't told by themselves.
    lapsed: bool,
}

impl Sessions {
    fn expire(&mut self, h: &Holder, now: Moment, idle: Option<Duration>) {
        if let (Some(limit), Some(s)) = (idle, self.by.get(h)) {
            if now.duration_since(s.active) >= limit {
                self.lapsed |= !s.roots.is_empty();
                self.by.remove(h);
            }
        }
    }

    fn open(&mut self, h: &Holder, root: &str, now: Moment) {
        if *h == Holder::Nobody {
            return;
        }
        let s = self.by.entry(h.clone()).or_insert_with(|| Session { roots: HashSet::new(), active: now });
        s.roots.insert(root.to_string());
        s.active = now;
    }

    fn is_open(&mut self, h: &Holder, root: &str, now: Moment, idle: Option<Duration>) -> bool {
        self.expire(h, now, idle);
        *h != Holder::Nobody && self.by.get(h).is_some_and(|s| s.roots.contains(root))
    }

    fn roots(&mut self, h: &Holder, now: Moment, idle: Option<Duration>) -> Vec<String> {
        self.expire(h, now, idle);
        self.by.get(h).map(|s| s.roots.iter().cloned().collect()).unwrap_or_default()
    }

    /// Activity keeps a holder's unlocks open — unless they have already gone.
    fn touch(&mut self, h: &Holder, now: Moment, idle: Option<Duration>) {
        self.expire(h, now, idle);
        if let Some(s) = self.by.get_mut(h) {
            s.active = now;
        }
    }

    /// Whether any holder still has `root` open — while one does, its data
    /// stays decrypted.
    fn open_anywhere(&mut self, root: &str, now: Moment, idle: Option<Duration>) -> bool {
        let holders: Vec<Holder> = self.by.keys().cloned().collect();
        holders.iter().any(|h| self.is_open(h, root, now, idle))
    }

    /// Whether anything ran out since the last call.
    fn take_lapsed(&mut self, now: Moment, idle: Option<Duration>) -> bool {
        for h in self.by.keys().cloned().collect::<Vec<_>>() {
            self.expire(&h, now, idle);
        }
        std::mem::take(&mut self.lapsed)
    }

    /// Close one lock for every holder.
    fn close_root(&mut self, root: &str) {
        for s in self.by.values_mut() {
            s.roots.remove(root);
        }
    }

    /// Close everything one holder has open. Whether it had anything.
    fn close_holder(&mut self, h: &Holder) -> bool {
        self.by.remove(h).is_some_and(|s| !s.roots.is_empty())
    }

    /// The screen locked: close what was opened at this machine — the window
    /// and its browser tabs — and leave paired devices theirs. Whether
    /// anything closed.
    fn close_at_this_machine(&mut self) -> bool {
        let mut closed = false;
        self.by.retain(|h, s| {
            let here = matches!(h, Holder::Window | Holder::Browser(_));
            closed |= here && !s.roots.is_empty();
            !here
        });
        closed
    }
}

fn sessions<T>(f: impl FnOnce(&mut Sessions) -> T) -> T {
    static S: OnceLock<Mutex<Sessions>> = OnceLock::new();
    let mut guard = S.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner());
    f(&mut guard)
}

pub fn is_unlocked_for(h: &Holder, root: &str) -> bool {
    sessions(|s| s.is_open(h, root, Moment::now(), backstop()))
}

/// Unlocked for whoever is running now — see [`current_holder`].
pub fn is_unlocked(root: &str) -> bool {
    is_unlocked_for(&current_holder(), root)
}

/// Someone who has all of `roots` open: whoever is running now, else anyone.
fn holder_of(roots: &[String]) -> Option<Holder> {
    sessions(|s| {
        let all: Vec<Holder> = std::iter::once(current_holder()).chain(s.by.keys().cloned()).collect();
        all.into_iter().find(|h| roots.iter().all(|r| s.is_open(h, r, Moment::now(), backstop())))
    })
}

/// Close `root` everywhere: locking, "Lock now" and removing a lock are about
/// the chat, not one screen.
pub fn close_everywhere(root: &str) {
    sessions(|s| s.close_root(root));
    changed();
    kick();
}

// ─── Encrypting what nobody has open ──────────────────────────────────────────

/// Held by everything that encrypts, decrypts or changes keys, so an unlock
/// never races the sweeper, and two first unlocks never make two app keys.
static CRYPT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static KICK: tokio::sync::Notify = tokio::sync::Notify::const_new();
/// The backstop for idle relocks, which close lazily: whenever a holder's idle
/// time has passed, the next sweep sees nobody has the chat open.
const SWEEP_EVERY: Duration = Duration::from_secs(60);

/// Something closed: sweep now rather than at the next minute.
fn kick() {
    KICK.notify_one();
}

/// [`seal_closed_with`] while these chats are answering.
#[cfg(test)]
pub async fn seal_closed(db: &SqlitePool, busy: &HashSet<String>) {
    seal_closed_with(db, async { busy.iter().cloned().chain(at_work()).collect() }).await;
}

/// The chats at work without an answer under way: a goal's step, an undo, a file being changed.
fn at_work() -> impl Iterator<Item = String> {
    results::held_chats().into_iter().chain(crate::checkpoints::changing())
}

/// Encrypt every lock root nobody has open, except one with a turn still
/// running in it (`busy`: chat ids), which would read back ciphertext; the
/// sweep after the turn ends gets it. `busy` is read once the lock is held, so a turn that starts
/// while the sweep waits on an unlock still holds the encrypting off.
/// Answers with the closed lock roots it could not encrypt whole, and whether a full disk was why.
async fn seal_closed_with(db: &SqlitePool, busy: impl std::future::Future<Output = HashSet<String>>) -> HashMap<String, bool> {
    let mut readable = HashMap::new();
    let _g = CRYPT.lock().await;
    let busy = busy.await;
    let Ok(locked) = locked_chats(db).await else { return readable };
    let mut roots: HashMap<&str, bool> = HashMap::new();
    for (id, root) in &locked {
        *roots.entry(root.as_str()).or_default() |= busy.contains(id);
    }
    let shut: HashSet<&str> = roots
        .into_iter()
        .filter(|(root, busy)| !busy && !sessions(|s| s.open_anywhere(root, Moment::now(), backstop())))
        .map(|(root, _)| root)
        .collect();
    let Ok(keys) = sqlx::query_as::<_, (String, String)>("SELECT id, lock_public FROM chats WHERE lock_public IS NOT NULL").fetch_all(db).await else { return readable };
    let keys: HashMap<String, String> = keys.into_iter().collect();
    for &root in &shut {
        let same_key: Vec<&String> = locked
            .iter()
            .filter(|(_, r)| r.as_str() != root && shut.contains(r.as_str()) && keys.get(*r) == keys.get(root))
            .map(|(id, _)| id)
            .collect();
        let other_key: Vec<&String> = locked.iter().filter(|(_, r)| keys.get(*r) != keys.get(root)).map(|(id, _)| id).collect();
        match seal::seal_root(db, root, &same_key, &other_key).await {
            Ok(None) => {}
            Ok(Some(e)) => drop(readable.insert(root.to_string(), disk_full(&e))),
            Err(e) => {
                tracing::warn!("chat lock: encrypting {root} failed, will retry: {e}");
                readable.insert(root.to_string(), disk_full(&e));
            }
        }
    }
    readable
}

/// What the last sweep could not encrypt, for the user to know. Tried again every sweep.
fn not_encrypted<T>(f: impl FnOnce(&mut HashMap<String, bool>) -> T) -> T {
    static N: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    f(&mut N.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner()))
}

fn disk_full(e: &AppError) -> bool {
    match e {
        AppError::Io(e) => matches!(e.kind(), std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded),
        e => e.to_string().contains("disk is full"),
    }
}

/// The sweeper: at launch (a crash may have left a chat decrypted), every
/// minute, and whenever something closes.
pub fn start_sealer(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            let state = app.state::<AppState>();
            if sessions(|s| s.take_lapsed(Moment::now(), backstop())) {
                notify(&app);
            }
            let readable = seal_closed_with(&state.db, async { state.active_streams.read().await.keys().cloned().chain(at_work()).collect() }).await;
            if not_encrypted(|n| std::mem::replace(n, readable.clone())) != readable {
                let _ = app.emit("chats-changed", serde_json::json!({})); // the window reads the lock status again
            }
            if crate::db::damaged::kept(&state.app_data_dir) {
                // They may belong to its chats.
            } else if let Err(e) = crate::tools::outputs::sweep(&state.db, crate::tools::outputs::root()).await {
                tracing::warn!("could not look for deleted chats' saved outputs: {e}");
            }
            let _ = tokio::time::timeout(SWEEP_EVERY, KICK.notified()).await;
        }
    });
}

/// Quitting closes every unlock: encrypt everything before the process goes.
pub async fn seal_on_exit(db: &SqlitePool) {
    sessions(|s| s.by.clear());
    seal_last(db).await;
}

async fn seal_last(db: &SqlitePool) {
    // What is at work ends here, so it holds nothing open. Not on a phone, where the app may live on.
    let busy = if cfg!(desktop) { HashSet::new() } else { at_work().collect() };
    let sealed = seal_closed_with(db, async { busy });
    if cfg!(desktop) {
        results::QUITTING.scope((), sealed).await;
    } else {
        sealed.await;
    }
}

/// Bumped whenever which chats are locked changes, so a cache of lock roots
/// (the event stream's, [`StreamGate`]) knows to start again.
static LOCK_GEN: AtomicU64 = AtomicU64::new(0);

/// Which chats are locked, or deleted for the moment, is no longer what it was.
pub fn changed() {
    LOCK_GEN.fetch_add(1, Ordering::Relaxed);
}

// ─── Idle relock ──────────────────────────────────────────────────────────────

/// `app_settings` key: minutes without the holder's own activity before its
/// unlocks close again; 0 is never. 15 by default: the 0.20 unlock lasted until
/// restart, which on a machine left on for weeks is the same as no lock, and
/// fifteen minutes is the order of an OS screen lock or a password manager's.
pub const IDLE_KEY: &str = "chatLockIdleMinutes";
pub const DEFAULT_IDLE_MINUTES: u32 = 15;
const MAX_IDLE_MINUTES: u64 = 24 * 60;

/// The window and the phone close their own unlocks on time (they see the
/// keyboard); this is the backstop for one that cannot — a page frozen in a
/// pocket, or one that stopped reporting — so it is a minute later than theirs,
/// and their throttled activity reports always land inside it.
const BACKSTOP_GRACE: Duration = Duration::from_secs(60);

static IDLE_MINUTES: AtomicU32 = AtomicU32::new(DEFAULT_IDLE_MINUTES);

/// The setting as stored. Anything other than a whole number of minutes in
/// range reads as the default — the same reading as the window's `idleMinutes`.
pub fn idle_minutes(app_settings: &Value) -> u32 {
    match app_settings.get(IDLE_KEY) {
        None => DEFAULT_IDLE_MINUTES,
        Some(v) => v.as_u64().filter(|m| *m <= MAX_IDLE_MINUTES).map(|m| m as u32).unwrap_or(DEFAULT_IDLE_MINUTES),
    }
}

fn backstop() -> Option<Duration> {
    match IDLE_MINUTES.load(Ordering::Relaxed) {
        0 => None,
        m => Some(Duration::from_secs(u64::from(m) * 60) + BACKSTOP_GRACE),
    }
}

/// Re-read the idle time from `app_settings` (at launch, and on every write).
pub async fn sync_idle(db: &SqlitePool) {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
        .fetch_optional(db)
        .await
        .ok()
        .flatten();
    let v = raw.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
    IDLE_MINUTES.store(idle_minutes(&v), Ordering::Relaxed);
}

/// What `app_control` may do to the idle time: shorten it or switch it on,
/// never lengthen it or switch it off. A model told to "stop the chats locking
/// on me" is the one caller that must not be able to, by the same rule that
/// lets it lock a chat and never open one. `requested` is the value the write
/// would leave (None: the field is gone, which reads as the default).
pub fn agent_may_set_idle(requested: Option<&Value>) -> Result<(), String> {
    let current = IDLE_MINUTES.load(Ordering::Relaxed);
    let new = match requested {
        None => DEFAULT_IDLE_MINUTES,
        Some(v) => v.as_u64().filter(|m| *m <= MAX_IDLE_MINUTES).map(|m| m as u32).ok_or_else(|| {
            format!("{IDLE_KEY} is a whole number of minutes, 1 to {MAX_IDLE_MINUTES}, or 0 for never")
        })?,
    };
    agent_idle_change(current, new)
}

fn agent_idle_change(current: u32, new: u32) -> Result<(), String> {
    let strictness = |m: u32| if m == 0 { u32::MAX } else { m };
    if strictness(new) > strictness(current) {
        let say = |m: u32| if m == 0 { "never".to_string() } else { format!("{m} min") };
        return Err(format!(
            "an agent may make chat locks close sooner, never later: {IDLE_KEY} is {} and this would make it {}. \
             Only the user lengthens it or turns it off, in Settings → Data → Chat locks",
            say(current),
            say(new),
        ));
    }
    Ok(())
}

/// The window went to the tray: whoever walks up to the machine next should
/// meet the lock. Not when the user switched relocking off.
pub fn window_hidden(app: &AppHandle) {
    if IDLE_MINUTES.load(Ordering::Relaxed) != 0 && sessions(|s| s.close_holder(&Holder::Window)) {
        kick();
        notify(app);
    }
}

/// The OS screen locked (`screen_lock`): the window's and this machine's
/// browser tabs' unlocks close, as on hiding to the tray. Not when the user
/// switched relocking off.
pub fn screen_locked(app: &AppHandle) {
    if IDLE_MINUTES.load(Ordering::Relaxed) == 0 {
        return;
    }
    let closed = sessions(|s| s.close_at_this_machine());
    tracing::info!("screen locked: chat unlocks at this machine {}", if closed { "closed" } else { "(none open)" });
    if closed {
        kick();
        notify(app);
    }
}

// ─── Wrong passwords ──────────────────────────────────────────────────────────

/// Tries before the waits start, per device and across all of them. A paired
/// device can pair another (and so get a fresh count), which is what the
/// shared count is for.
const FREE_TRIES: u32 = 5;
const FREE_TRIES_ALL: u32 = 20;
/// A count with no new failure for this long starts again.
const FORGET_AFTER: Duration = Duration::from_secs(60 * 60);

#[derive(Default)]
struct Tries {
    failures: u32,
    last: Option<Moment>,
    until: Option<Moment>,
}

impl Tries {
    fn wait(&self, now: Moment) -> Option<Duration> {
        self.until.map(|u| u.duration_since(now)).filter(|d| !d.is_zero())
    }

    fn fail(&mut self, now: Moment, free: u32) {
        if self.last.is_some_and(|l| now.duration_since(l) > FORGET_AFTER) {
            *self = Tries::default();
        }
        self.failures += 1;
        self.last = Some(now);
        if self.failures > free {
            // 30 s, doubling, up to 16 min.
            let n = (self.failures - free - 1).min(5);
            self.until = Some(now + Duration::from_secs(30 << n));
        }
    }
}

/// Remote unlock attempts. The window is not counted: the person at it is the
/// one the lock is for, and nothing else can reach its IPC.
#[derive(Default)]
struct Guesses {
    by: HashMap<Holder, Tries>,
    all: Tries,
}

impl Guesses {
    /// Count a try before the slow hash runs, so twenty requests sent at once
    /// are twenty tries, not twenty free ones that all finish before the first
    /// failure is written down.
    fn claim(&mut self, h: &Holder, now: Moment) -> Result<(), Duration> {
        let mine = self.by.entry(h.clone()).or_default();
        if let Some(wait) = mine.wait(now).max(self.all.wait(now)) {
            return Err(wait);
        }
        mine.fail(now, FREE_TRIES);
        self.all.fail(now, FREE_TRIES_ALL);
        Ok(())
    }

    /// The claimed try was right: forgive the device, and take this try back
    /// out of the shared count.
    fn succeeded(&mut self, h: &Holder) {
        self.by.remove(h);
        self.all.failures = self.all.failures.saturating_sub(1);
        if self.all.failures <= FREE_TRIES_ALL {
            self.all.until = None;
        }
    }
}

fn guesses<T>(f: impl FnOnce(&mut Guesses) -> T) -> T {
    static G: OnceLock<Mutex<Guesses>> = OnceLock::new();
    let mut guard = G.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner());
    f(&mut guard)
}

// ─── The event stream ─────────────────────────────────────────────────────────

/// Which chats' turns one `/api/events` subscriber may watch. Without it every
/// paired device saw the tokens of a locked chat stream past whenever the
/// window had it open — the transcript, a word at a time.
#[derive(Default)]
pub struct StreamGate {
    generation: u64,
    roots: HashMap<String, Option<String>>,
}

impl StreamGate {
    /// Whether a `stream` event's payload may go to `holder`. A database error
    /// keeps it back.
    pub async fn allows(&mut self, db: &SqlitePool, holder: &Holder, payload: &str) -> bool {
        let Some(chat_id) = serde_json::from_str::<Value>(payload)
            .ok()
            .and_then(|v| v.get("chatId").and_then(Value::as_str).map(str::to_string))
        else {
            return true;
        };
        let generation = LOCK_GEN.load(Ordering::Relaxed);
        if generation != self.generation {
            self.roots.clear();
            self.generation = generation;
        }
        let root = match self.roots.get(&chat_id) {
            Some(r) => r.clone(),
            None => match lock_root(db, &chat_id).await {
                Ok(r) => {
                    self.roots.insert(chat_id, r.clone());
                    r
                }
                Err(_) => return false,
            },
        };
        root.map_or(true, |r| is_unlocked_for(holder, &r))
    }
}

// ─── Which chats are locked ───────────────────────────────────────────────────

/// Every chat under a lock, paired with the chat whose lock covers it (itself,
/// or the nearest locked ancestor). A CTE so search can use it inside its own
/// query rather than filtering after its LIMIT.
pub const LOCKED_CTE: &str = "WITH RECURSIVE locked(id, root) AS (
       SELECT id, id FROM chats WHERE lock_kind IS NOT NULL
       UNION
       SELECT c.id, l.root FROM chats c JOIN locked l ON c.parent_chat_id = l.id
        WHERE c.lock_kind IS NULL
     )";

/// [`LOCKED_CTE`]'s `locked`, and with it the chats deleted a moment ago (`undelete`), under a root nobody can open: what
/// search, Everything and sync leave out.
pub const HIDDEN_CTE: &str = "WITH RECURSIVE under(id, root) AS (
       SELECT id, id FROM chats WHERE lock_kind IS NOT NULL
       UNION
       SELECT c.id, u.root FROM chats c JOIN under u ON c.parent_chat_id = u.id
        WHERE c.lock_kind IS NULL
     ), locked(id, root) AS (SELECT id, root FROM under UNION ALL SELECT id, '' FROM chats WHERE deleting_at IS NOT NULL)";

/// chat id → the lock root covering it, for every locked chat.
pub async fn locked_chats(db: &SqlitePool) -> Result<HashMap<String, String>, sqlx::Error> {
    let rows: Vec<(String, String)> =
        sqlx::query_as(&format!("{LOCKED_CTE} SELECT id, root FROM locked"))
            .fetch_all(db)
            .await?;
    Ok(rows.into_iter().collect())
}

/// The root of a chat deleted with Undo still on offer (`undelete`): no session ever holds it open.
pub const DELETED: &str = "";

/// The chat whose lock covers `chat_id` — itself or its nearest locked
/// ancestor — or `None` when nothing does. [`DELETED`] for one deleted a moment ago.
pub async fn lock_root(db: &SqlitePool, chat_id: &str) -> Result<Option<String>, sqlx::Error> {
    let deleted = sqlx::query_scalar::<_, i64>("SELECT 1 FROM chats WHERE id = ?1 AND deleting_at IS NOT NULL").bind(chat_id).fetch_optional(db).await?;
    if deleted.is_some() {
        return Ok(Some(DELETED.into()));
    }
    own_root(db, chat_id).await
}

/// [`lock_root`], of a deleted chat too: the lock its rows are under.
pub async fn own_root(db: impl sqlx::SqliteExecutor<'_>, chat_id: &str) -> Result<Option<String>, sqlx::Error> {
    // Bounded depth, so a parent cycle (which nothing should create) cannot spin.
    sqlx::query_scalar(
        "WITH RECURSIVE up(id, parent, kind, depth) AS (
           SELECT id, parent_chat_id, lock_kind, 0 FROM chats WHERE id = ?1
           UNION ALL
           SELECT c.id, c.parent_chat_id, c.lock_kind, up.depth + 1
             FROM chats c JOIN up ON c.id = up.parent
            WHERE up.kind IS NULL AND up.depth < 64
         )
         SELECT id FROM up WHERE kind IS NOT NULL LIMIT 1",
    )
    .bind(chat_id)
    .fetch_optional(db)
    .await
}

/// Before `chat_id` is deleted. Its children hold its lock only through their
/// parent link, which the delete sets to NULL, so a branch (a copy of the
/// locked history) or a sub-agent would come out readable. Each child with no
/// lock of its own takes the lock it was under — with its keys, since what the
/// child holds may be encrypted under them.
pub async fn hand_down(db: &SqlitePool, chat_id: &str) -> crate::error::AppResult<()> {
    let Some(root) = own_root(db, chat_id).await? else { return Ok(()) };
    results::before_delete(db, chat_id).await?;
    // What was remembered in it stays behind its lock only while it is here to be locked.
    let own: Vec<String> = sqlx::query_scalar("SELECT id FROM memories WHERE origin_chat_id = ?1").bind(chat_id).fetch_all(db).await?;
    for id in own {
        crate::tools::memory::delete_node(db, &id).await?; // what other chats filed under a topic of its own stays
    }
    sqlx::query(
        "UPDATE chats SET (lock_kind, lock_hash, lock_public, lock_secret, lock_secret_app) =
                          (SELECT lock_kind, lock_hash, lock_public, lock_secret, lock_secret_app FROM chats WHERE id = ?1)
          WHERE parent_chat_id = ?2 AND lock_kind IS NULL",
    )
    .bind(&root)
    .bind(chat_id)
    .execute(db)
    .await?;
    Ok(())
}

/// `to` is a copy of `from` that hangs under no chat, so it takes the lock `from` is under as its own,
/// open for whoever is copying. Before any text is copied into it.
pub async fn copy_lock(db: &mut sqlx::SqliteConnection, from: &str, to: &str) -> Result<(), sqlx::Error> {
    let Some(root) = own_root(&mut *db, from).await? else { return Ok(()) };
    if is_unlocked(&root) {
        sessions(|s| s.open(&current_holder(), to, Moment::now()));
    }
    sqlx::query(
        "UPDATE chats SET (lock_kind, lock_hash, lock_public, lock_secret, lock_secret_app) =
                          (SELECT lock_kind, lock_hash, lock_public, lock_secret, lock_secret_app FROM chats WHERE id = ?1)
          WHERE id = ?2",
    )
    .bind(&root)
    .bind(to)
    .execute(db)
    .await?;
    LOCK_GEN.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

/// The locks an automation's run copied from `root`'s, for the chats it made after that one, newest first. The same key says
/// neither was given another password since.
/// shortcut: the newest 50, as each is decrypted when `root` is opened; older ones open by themselves with the same password.
pub(super) async fn made_like(db: &SqlitePool, root: &str) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "WITH RECURSIVE made(id) AS (
           SELECT ?1 UNION SELECT c.id FROM chats c JOIN made ON c.lock_of = made.id
            WHERE c.lock_public = (SELECT lock_public FROM chats WHERE id = ?1)
         )
         SELECT c.id FROM chats c JOIN made ON c.id = made.id WHERE c.id != ?1 ORDER BY c.created_at DESC LIMIT 50",
    )
    .bind(root)
    .fetch_all(db)
    .await
}

/// Opens [`made_like`] of a lock being opened with `key`. The caller holds `CRYPT`.
async fn open_made(db: &SqlitePool, holder: &Holder, made: Vec<String>, key: &seal::Key) {
    for id in made {
        match unseal(db, &id, key).await {
            Ok(_) => sessions(|s| s.open(holder, &id, Moment::now())),
            Err(e) => tracing::warn!("a chat of the same run stays locked: {e}"),
        }
    }
}

/// [`close_everywhere`], with what opening `root` opened.
async fn close_with_made(db: &SqlitePool, root: &str) {
    for id in made_like(db, root).await.unwrap_or_default() {
        close_everywhere(&id);
    }
    close_everywhere(root);
}

/// What a chat deleted a moment ago answers, as one that is really gone.
pub fn gone(chat_id: &str) -> AppError {
    AppError::NotFound(format!("chat {chat_id}"))
}

/// For the window's own reads and for turns: refuse unless the chat is unlocked
/// for this session (or not locked at all).
pub async fn ensure_open(db: &SqlitePool, chat_id: &str) -> AppResult<()> {
    match lock_root(db, chat_id).await? {
        Some(root) if root == DELETED => Err(gone(chat_id)),
        Some(root) if !is_unlocked(&root) => Err(AppError::Invalid(LOCKED_MESSAGE.into())),
        _ => Ok(()),
    }
}

/// [`ensure_open`] for what reads and writes a chat's rows for longer than a moment: they stay readable until it is done.
pub async fn hold_open(db: &SqlitePool, chat_id: &str) -> AppResult<results::Held> {
    let _g = CRYPT.lock().await;
    ensure_open(db, chat_id).await?;
    Ok(results::Held::new(chat_id))
}

/// `rows` that each tell of a chat, as the caller may read them: none of a chat whose lock they have not opened.
pub async fn of_open_chats<T>(db: &SqlitePool, mut rows: Vec<T>, chat: impl Fn(&T) -> &String) -> AppResult<Vec<T>> {
    if !rows.is_empty() {
        let locked = locked_chats(db).await?;
        rows.retain(|r| locked.get(chat(r)).is_none_or(|root| is_unlocked(root)));
    }
    Ok(rows)
}

/// The same for a row reached by its own id (a review, a run's candidate, a step's picture): refused while the chat it
/// belongs to is closed to the caller, as that chat's own routes are. A row that isn't there is its reader's to report.
pub async fn ensure_row_open(db: &SqlitePool, table: &'static str, id: &str) -> AppResult<()> {
    match chat_of(db, table, id).await? {
        Some(chat) => ensure_open(db, &chat).await,
        None => Ok(()),
    }
}

/// The chat a row belongs to.
pub async fn chat_of(db: &SqlitePool, table: &'static str, id: &str) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(&format!("SELECT chat_id FROM {table} WHERE id = ?1")).bind(id).fetch_optional(db).await
}

/// For a tool or job reaching into `target` from `from` (a chat's turn, or
/// `None` for something unattended): a locked target is reachable only from
/// inside the same unlocked lock — the chat's own turn reading its own
/// sub-agents — never from another chat, even while the user has it open.
pub async fn ensure_reachable(db: &SqlitePool, from: Option<&str>, target: &str) -> AppResult<()> {
    let Some(root) = lock_root(db, target).await? else { return Ok(()) };
    if root == DELETED {
        return Err(gone(target));
    }
    let from_root = match from {
        Some(f) => lock_root(db, f).await?,
        None => None,
    };
    if from_root.as_deref() == Some(root.as_str()) && is_unlocked(&root) {
        Ok(())
    } else {
        Err(AppError::Invalid(LOCKED_MESSAGE.into()))
    }
}

/// The chats the code running now may not see (under a lock its holder hasn't
/// opened), as a JSON array, for project-wide reads that would otherwise count
/// or list what came out of them: `chat_id NOT IN (SELECT value FROM json_each(?))`.
pub async fn hidden_chats_json(db: &SqlitePool) -> AppResult<String> {
    let locked = locked_chats(db).await?;
    let ids: Vec<&String> = locked.iter().filter(|(_, root)| !is_unlocked(root)).map(|(id, _)| id).collect();
    Ok(serde_json::to_string(&ids).unwrap_or_else(|_| "[]".into()))
}

/// The same for a model's turn in `chat_id`: every locked chat but those
/// under that chat's own lock root, opened in the window or not. The window
/// opening chat A is the user reading A, not a model in chat B being allowed to.
pub async fn hidden_chats_json_for(db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let locked = locked_chats(db).await?;
    let own = locked.get(chat_id);
    let ids: Vec<&String> = locked.iter().filter(|(_, root)| Some(*root) != own).map(|(id, _)| id).collect();
    Ok(serde_json::to_string(&ids).unwrap_or_else(|_| "[]".into()))
}

/// What a locked chat is called in every list until it is unlocked.
pub const LOCKED_TITLE: &str = "Locked chat";

/// Blank what a chat row says about its contents (its title, compaction summary,
/// waiting plan and how its agent ended) for every chat under a lock — unless `session` and the user has it
/// open. Only list reads come through here; a rename writes its own title.
pub async fn redact(db: &SqlitePool, chats: &mut [crate::db::models::Chat], session: bool) -> AppResult<()> {
    let locked = locked_chats(db).await?;
    for c in chats.iter_mut() {
        if let Some(root) = locked.get(&c.id) {
            if !(session && is_unlocked(root)) {
                c.context_summary = None;
                c.title = LOCKED_TITLE.into();
                c.plan_waiting = false;
                c.agent_ended = None;
            }
        }
    }
    Ok(())
}

// ─── Changing locks ───────────────────────────────────────────────────────────

async fn app_hash(db: &SqlitePool) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT hash FROM app_lock WHERE id = 1").fetch_optional(db).await
}

async fn chat_lock(db: &SqlitePool, chat_id: &str) -> AppResult<(Option<String>, Option<String>)> {
    sqlx::query_as("SELECT lock_kind, lock_hash FROM chats WHERE id = ?1")
        .bind(chat_id)
        .fetch_optional(db)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("chat {chat_id}")))
}

/// Whether `password` opens this chat's own lock. The app password opens a
/// per-chat lock too — that is how a forgotten one is recovered.
#[cfg(test)]
async fn password_opens(db: &SqlitePool, chat_id: &str, password: &str) -> AppResult<bool> {
    Ok(open_key(db, chat_id, password).await?.is_some())
}

// ─── Keys ─────────────────────────────────────────────────────────────────────

const KEY_BROKEN: &str = "the password is right but this chat's key would not open; nothing was changed";

async fn unwrap_blocking(stored: String, password: &str) -> Option<seal::Key> {
    let password = password.to_owned();
    tokio::task::spawn_blocking(move || seal::unwrap(&stored, &password)).await.expect("unwrapping panicked")
}

async fn wrap_blocking(secret: seal::Key, password: &str) -> String {
    let password = password.to_owned();
    tokio::task::spawn_blocking(move || seal::wrap(&secret, &password)).await.expect("wrapping panicked")
}

/// The app password's hash and key, if one is set. The key is missing on a
/// password set before 0.21, until it is next typed.
async fn app_keys(db: &SqlitePool) -> Result<Option<(String, Option<seal::Key>, Option<String>)>, sqlx::Error> {
    let row: Option<(String, Option<String>, Option<String>)> =
        sqlx::query_as("SELECT hash, public_key, secret FROM app_lock WHERE id = 1").fetch_optional(db).await?;
    Ok(row.map(|(h, p, s)| (h, p.as_deref().and_then(seal::decode_key), s)))
}

/// The app key's secret, from the (already verified) app password — made now
/// if the password predates it.
async fn app_secret(db: &SqlitePool, wrapped: Option<String>, password: &str) -> AppResult<seal::Key> {
    if let Some(w) = wrapped {
        return unwrap_blocking(w, password).await.ok_or_else(|| AppError::Other(KEY_BROKEN.into()));
    }
    let (secret, public) = seal::new_keypair();
    sqlx::query("UPDATE app_lock SET public_key = ?1, secret = ?2 WHERE id = 1")
        .bind(seal::encode_key(&public))
        .bind(wrap_blocking(secret, password).await)
        .execute(db)
        .await?;
    Ok(secret)
}

/// A new key pair for lock root `chat_id`: its secret wrapped under `password`
/// (a per-chat lock) and sealed to the app key when there is one. `lock`: the kind and hash of the lock being
/// set, written with its keys in one step, so a crash leaves the old lock whole or the new one; `None` keeps them.
async fn key_root(
    db: &SqlitePool, chat_id: &str, password: Option<&str>, app_public: Option<seal::Key>, lock: Option<(&str, Option<String>)>,
) -> AppResult<seal::Key> {
    let (secret, public) = seal::new_keypair();
    let wrapped = match password {
        Some(pw) => Some(wrap_blocking(secret, pw).await),
        None => None,
    };
    let for_app = app_public.map(|p| seal::Sealer::to(&p)?.seal(&seal::encode_key(&secret))).transpose()?;
    let (kind, hash) = lock.unzip();
    sqlx::query(
        "UPDATE chats SET lock_public = ?1, lock_secret = ?2, lock_secret_app = ?3,
                lock_hash = CASE WHEN ?5 IS NULL THEN lock_hash ELSE ?6 END, lock_kind = COALESCE(?5, lock_kind)
          WHERE id = ?4",
    )
        .bind(seal::encode_key(&public))
        .bind(wrapped)
        .bind(for_app)
        .bind(chat_id)
        .bind(kind)
        .bind(hash.flatten())
        .execute(db)
        .await?;
    Ok(secret)
}

/// What each lock root's last decrypting left encrypted. A root is open only after one, so this says why.
fn left<T>(f: impl FnOnce(&mut HashMap<String, seal::Left>) -> T) -> T {
    static L: OnceLock<Mutex<HashMap<String, seal::Left>>> = OnceLock::new();
    f(&mut L.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner()))
}

async fn unseal(db: &SqlitePool, root: &str, key: &seal::Key) -> AppResult<seal::Left> {
    let now = seal::unseal_root(db, root, key).await?;
    left(|l| l.insert(root.to_string(), now));
    Ok(now)
}

/// Before a chat's lock or key changes: nothing under it may still be
/// encrypted that the key it has now (or the lock above it) opens. What no key
/// opens is no reason to refuse: it stays as it is under any lock.
async fn ensure_rekeyable(db: &SqlitePool, chat_id: &str) -> AppResult<()> {
    let waits = match lock_root(db, chat_id).await? {
        Some(root) => !sessions(|s| s.open_anywhere(&root, Moment::now(), backstop())) || left(|l| l.get(&root).is_none_or(|l| l.stuck)),
        None => false,
    };
    if waits && seal::has_sealed(db, chat_id).await? {
        return Err(AppError::Invalid(
            "part of this chat is still encrypted (it did not all decrypt when it was opened); its lock can't change until it does".into(),
        ));
    }
    Ok(())
}

/// What `password` opens on lock root `chat_id`. `None`: nothing — a wrong
/// password. `Some(None)`: the lock, but no key (not locked; or locked before
/// 0.21 and opened with the app password, so there is nothing encrypted yet).
/// `Some(Some(k))`: the root's secret. A lock from before 0.21 gets its key
/// here, the first time its password is typed.
async fn open_key(db: &SqlitePool, chat_id: &str, password: &str) -> AppResult<Option<Option<seal::Key>>> {
    type Row = (Option<String>, Option<String>, Option<String>, Option<String>, Option<String>);
    let (kind, hash, public, secret, secret_app): Row =
        sqlx::query_as("SELECT lock_kind, lock_hash, lock_public, lock_secret, lock_secret_app FROM chats WHERE id = ?1")
            .bind(chat_id)
            .fetch_optional(db)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("chat {chat_id}")))?;
    let Some(kind) = kind else { return Ok(Some(None)) };
    let app = app_keys(db).await?;
    if kind == KIND_CHAT {
        if let Some(h) = hash {
            if verify_blocking(password, h).await {
                let key = match secret {
                    Some(w) => unwrap_blocking(w, password).await.ok_or_else(|| AppError::Other(KEY_BROKEN.into()))?,
                    None if public.is_none() => key_root(db, chat_id, Some(password), app.as_ref().and_then(|a| a.1), None).await?,
                    None => return Err(AppError::Other(KEY_BROKEN.into())),
                };
                // Locked before there was an app key: let the app password
                // recover it from now on.
                if let (None, Some(app_public)) = (&secret_app, app.as_ref().and_then(|a| a.1)) {
                    sqlx::query("UPDATE chats SET lock_secret_app = ?1 WHERE id = ?2")
                        .bind(seal::Sealer::to(&app_public)?.seal(&seal::encode_key(&key))?)
                        .bind(chat_id)
                        .execute(db)
                        .await?;
                }
                return Ok(Some(Some(key)));
            }
        }
    }
    let Some((app_hash, app_public, app_wrapped)) = app else { return Ok(None) };
    if !verify_blocking(password, app_hash).await {
        return Ok(None);
    }
    let app_secret = app_secret(db, app_wrapped, password).await?;
    if let Some(sealed) = secret_app {
        let key = seal::Opener::new(&app_secret).open(&sealed).as_deref().and_then(seal::decode_key);
        return key.map(|k| Some(Some(k))).ok_or_else(|| AppError::Other(KEY_BROKEN.into()));
    }
    match public {
        None if kind == KIND_APP => {
            let app_public = app_public.unwrap_or_else(|| seal::public_of(&app_secret));
            Ok(Some(Some(key_root(db, chat_id, None, Some(app_public), None).await?)))
        }
        // A per-chat lock from before 0.21: only its own password keys it.
        None => Ok(Some(None)),
        Some(_) => Err(AppError::Invalid(
            "this chat's key was made before the app password could open it; open it once with its own password, \
             and the app password opens it from then on"
                .into(),
        )),
    }
}

/// What is open changed. A goal's text and an automation's results are shown or hidden with their chat, so those are read again too.
pub fn notify(app: &AppHandle) {
    let _ = app.emit("chats-changed", serde_json::json!({}));
    let _ = app.emit("goals-changed", serde_json::json!({ "id": "" }));
    let _ = app.emit("triggers-changed", serde_json::json!({}));
}

/// Lock with the app password, or re-lock now if already locked. The only lock
/// operation the API has, so it takes no password: it cannot set one.
pub async fn lock_with_app_password(db: &SqlitePool, chat_id: &str) -> AppResult<()> {
    let _g = CRYPT.lock().await;
    lock_app(db, chat_id, false).await
}

/// `switch`: an open lock of its own becomes the app password's.
async fn lock_app(db: &SqlitePool, chat_id: &str, switch: bool) -> AppResult<()> {
    let (kind, _) = chat_lock(db, chat_id).await?;
    if kind.is_none() || switch {
        let Some((_, app_public, _)) = app_keys(db).await? else {
            return Err(AppError::Invalid(
                "no app password is set; the user sets one in Settings → Data → Chat locks".into(),
            ));
        };
        // Under a lock already closed, part of it may be encrypted under that
        // lock's key, which this one would not have.
        ensure_rekeyable(db, chat_id).await?;
        if app_public.is_some() {
            key_root(db, chat_id, None, app_public, Some((KIND_APP, None))).await?;
        } else {
            // An app password from before 0.21 has no key until it is next typed;
            // the chat is encrypted from its first unlock after that.
            sqlx::query("UPDATE chats SET lock_kind = ?1, lock_hash = NULL, lock_public = NULL, lock_secret = NULL, lock_secret_app = NULL WHERE id = ?2")
                .bind(KIND_APP)
                .bind(chat_id)
                .execute(db)
                .await?;
        }
    }
    after_lock(db, chat_id).await
}

/// Close the session (which wakes the sweeper to encrypt it) and take the chat
/// (and its branches) off the mirror's disk, which is plain text in a folder
/// the user may sync somewhere. The lock stands either way; a copy that could
/// not be removed is an error, so the user hears that it is still there.
async fn after_lock(db: &SqlitePool, chat_id: &str) -> AppResult<()> {
    close_with_made(db, chat_id).await;
    let mut stuck = Vec::new();
    if let Ok(locked) = locked_chats(db).await {
        for (id, root) in locked {
            if root == chat_id {
                stuck.extend(crate::commands::mirror::unmirror_chat(db, &id).await);
            }
        }
    }
    if stuck.is_empty() {
        return Ok(());
    }
    Err(AppError::Invalid(format!(
        "the chat is locked, but its Markdown mirror copy could not be removed; delete it by hand: {}",
        stuck.join(", ")
    )))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LockStatus {
    pub app_password_set: bool,
    /// Lock roots the caller has open — the window's, or this device's — so a
    /// reloaded page agrees with us.
    pub unlocked: Vec<String>,
    /// Of those, the ones holding values that could not be decrypted, and how many.
    pub unreadable: HashMap<String, usize>,
    /// Closed lock roots that could not be encrypted yet: true when the disk is full. For people only, not agents.
    pub not_encrypted: HashMap<String, bool>,
}

#[tauri::command(root = "crate")]
pub async fn chat_lock_status(state: State<'_, AppState>) -> AppResult<LockStatus> {
    let h = current_holder();
    let unlocked = sessions(|s| s.roots(&h, Moment::now(), backstop()));
    let unreadable = left(|l| unlocked.iter().filter_map(|r| Some((r.clone(), l.get(r)?.unreadable))).filter(|(_, n)| *n > 0).collect());
    let not_encrypted = if by_agent() { HashMap::new() } else { not_encrypted(|n| n.clone()) };
    Ok(LockStatus { app_password_set: app_hash(&state.db).await?.is_some(), unlocked, unreadable, not_encrypted })
}

/// The caller's user did something (`idle` false), keeping its unlocks open;
/// or its idle time ran out (`idle` true), closing them all. Only ever the
/// caller's own: the static token's are always none, so a model calling this
/// keeps nothing open.
#[tauri::command(root = "crate")]
pub async fn chat_lock_activity(app: AppHandle, idle: Option<bool>) -> AppResult<()> {
    let h = current_holder();
    let closed = sessions(|s| {
        if idle == Some(true) {
            return s.close_holder(&h);
        }
        s.touch(&h, Moment::now(), backstop());
        if s.lapsed {
            kick();
        }
        false
    });
    if closed {
        kick();
        notify(&app);
    }
    Ok(())
}

const NOT_FOR_THE_TOKEN: &str = "a chat is unlocked by the person who will read it — in the window, or on a \
     paired device or browser tab with its own sign-in; the API token is not one person, so it cannot unlock";

/// Open the lock covering `chat_id` for `holder`, if `password` opens it.
/// `false` for a wrong password; an error when the caller may not try, or
/// has tried too often.
pub async fn unlock_as(db: &SqlitePool, holder: &Holder, chat_id: &str, password: &str) -> AppResult<bool> {
    if *holder == Holder::Nobody {
        return Err(AppError::Invalid(NOT_FOR_THE_TOKEN.into()));
    }
    let Some(root) = lock_root(db, chat_id).await? else { return Ok(true) };
    if root == DELETED {
        return Err(gone(chat_id));
    }
    let _g = CRYPT.lock().await;
    let Some(key) = password_checks(db, holder, &root, password).await? else { return Ok(false) };
    // Decrypted before the unlock opens, so no reader meets ciphertext; a
    // value that would not open stays as it is, and the rest still opens.
    if let Some(key) = &key {
        unseal(db, &root, key).await?;
    }
    sessions(|s| s.open(holder, &root, Moment::now()));
    if let Some(key) = &key {
        open_made(db, holder, made_like(db, &root).await?, key).await;
    }
    results::opened();
    Ok(true)
}

/// What `password` opens on `root`'s lock (as `open_key`), a remote holder's
/// guesses counted and throttled as for unlocking, without opening it or
/// decrypting anything. The caller holds `CRYPT`: `open_key` may key an old lock.
async fn password_checks(
    db: &SqlitePool,
    holder: &Holder,
    root: &str,
    password: &str,
) -> AppResult<Option<Option<seal::Key>>> {
    if *holder == Holder::Nobody {
        return Err(AppError::Invalid(NOT_FOR_THE_TOKEN.into()));
    }
    if holder.remote() {
        if let Err(wait) = guesses(|g| g.claim(holder, Moment::now())) {
            return Err(AppError::Invalid(format!(
                "too many wrong passwords from here; try again in {} s",
                wait.as_secs().max(1)
            )));
        }
    }
    let key = open_key(db, root, password).await?;
    if key.is_some() && holder.remote() {
        guesses(|g| g.succeeded(holder));
    }
    Ok(key)
}

/// Asked for when a chat under a closed lock is deleted without a password.
pub const DELETE_NEEDS_PASSWORD: &str = "This chat is locked: deleting it needs its password.";

/// Deleting a chat under a lock needs that lock's password unless the caller
/// has it open (decided 30 Nov: a forgotten password no longer makes a chat
/// deletable by anyone). The password is checked as `unlock_as` checks it, so
/// the static token can't and a remote device's guesses are throttled, but the
/// lock is not opened: deleting a branch must leave its root shut.
pub async fn ensure_may_delete(db: &SqlitePool, chat_id: &str, password: Option<&str>) -> AppResult<()> {
    let holder = current_holder();
    let Some(root) = lock_root(db, chat_id).await? else { return Ok(()) };
    if root == DELETED {
        return Err(gone(chat_id));
    }
    if is_unlocked_for(&holder, &root) {
        return Ok(());
    }
    let Some(pw) = password.filter(|p| !p.is_empty()) else {
        return Err(AppError::Invalid(DELETE_NEEDS_PASSWORD.into()));
    };
    let _g = CRYPT.lock().await;
    if password_checks(db, &holder, &root, pw).await?.is_none() {
        return Err(AppError::Invalid("Wrong password.".into()));
    }
    Ok(())
}

/// Lock a chat: with its own `password`, or with the app password when none is
/// given. Changing an existing lock needs the chat open first.
#[tauri::command(root = "crate")]
pub async fn lock_chat(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
    password: Option<String>,
) -> AppResult<()> {
    let locked = lock_as_asked(&state.db, &chat_id, password).await;
    // The lock may stand with a mirror copy left behind: everyone still hears of the lock.
    notify(&app);
    locked
}

async fn lock_as_asked(db: &SqlitePool, chat_id: &str, password: Option<String>) -> AppResult<()> {
    let chat_id = chat_id.to_string();
    let _g = CRYPT.lock().await;
    let (kind, _) = chat_lock(db, &chat_id).await?;
    if kind.is_some() && !is_unlocked(&chat_id) {
        return Err(AppError::Invalid("unlock the chat before changing its lock".into()));
    }
    match password.filter(|p| !p.is_empty()) {
        Some(pw) => {
            ensure_rekeyable(db, &chat_id).await?;
            let app_public = app_keys(db).await?.and_then(|a| a.1);
            let hash = hash_blocking(pw.clone()).await;
            key_root(db, &chat_id, Some(&pw), app_public, Some((KIND_CHAT, Some(hash)))).await?;
            after_lock(db, &chat_id).await
        }
        None => lock_app(db, &chat_id, true).await,
    }
}

/// Open a locked chat for the caller — the window over IPC, or the device or
/// tab whose request this is. `false` for a wrong password.
#[tauri::command(root = "crate")]
pub async fn unlock_chat(app: AppHandle, state: State<'_, AppState>, chat_id: String, password: String) -> AppResult<bool> {
    let open = unlock_as(&state.db, &current_holder(), &chat_id, &password).await?;
    if open {
        notify(&app);
    }
    Ok(open)
}

/// "Lock now": close the chat early, everywhere it is open, which encrypts it
/// again.
#[tauri::command(root = "crate")]
pub async fn relock_chat(app: AppHandle, state: State<'_, AppState>, chat_id: String) -> AppResult<()> {
    close_with_made(&state.db, &chat_id).await;
    // So a phone that had it open drops what it is showing.
    notify(&app);
    Ok(())
}

/// Remove a chat's lock for good. Needs the password again, not just an open
/// session, so a window left unlocked cannot be stripped of its lock. `None`
/// for a wrong password, else how many values could not be decrypted.
#[tauri::command(root = "crate")]
pub async fn remove_chat_lock(
    app: AppHandle,
    state: State<'_, AppState>,
    chat_id: String,
    password: String,
) -> AppResult<Option<usize>> {
    let Some(unreadable) = remove_lock(&state.db, &chat_id, &password).await? else { return Ok(None) };
    crate::commands::mirror::mirror_chat_best_effort(&state.db, &chat_id).await;
    notify(&app);
    Ok(Some(unreadable))
}

async fn remove_lock(db: &SqlitePool, chat_id: &str, password: &str) -> AppResult<Option<usize>> {
    let _g = CRYPT.lock().await;
    let Some(key) = open_key(db, chat_id, password).await? else { return Ok(None) };
    // Decrypted for good first; a lock is only removed once nothing under it
    // is left that its key alone could open.
    let left = match &key {
        Some(key) => unseal(db, chat_id, key).await?,
        None => seal::Left::default(),
    };
    if left.stuck {
        return Err(AppError::Invalid(
            "a file of this chat could not be decrypted just now (is the disk full?); its lock stays until it can".into(),
        ));
    }
    // These keep their lock, and its password was just given: a run that waits for them goes on.
    if let Some(key) = &key {
        open_made(db, &current_holder(), made_like(db, chat_id).await?, key).await;
    }
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    sqlx::query(
        "UPDATE chats SET lock_kind = NULL, lock_hash = NULL, lock_public = NULL, lock_secret = NULL, lock_secret_app = NULL
          WHERE id = ?1",
    )
    .bind(chat_id)
    .execute(&mut *tx)
    .await?;
    // Together, or a phone's old copy of a message could come in before the log says this one is newer.
    crate::sync::unlocked(&mut tx, chat_id).await?;
    let goals: Vec<String> = sqlx::query_scalar(&format!("{} SELECT id FROM goals WHERE lead_chat_id IN t", seal::MEMBERS)).bind(chat_id).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    results::freed().extend(goals);
    close_everywhere(chat_id);
    results::opened();
    Ok(Some(left.unreadable))
}

/// Set, change (`current` + `new`) or remove (`new` = None) the app password.
/// Removing it is refused while chats still use it — they would be unopenable.
/// Changing it re-wraps the app key under the new password: every chat sealed
/// to that key opens with the new password, and nothing is re-encrypted.
#[tauri::command(root = "crate")]
pub async fn set_app_lock_password(
    app: AppHandle,
    state: State<'_, AppState>,
    current: Option<String>,
    new: Option<String>,
) -> AppResult<()> {
    set_app_password(&state.db, current, new).await?;
    // Every other window and phone reads whether there is one: their Lock chat offers it, or asks for one to be made.
    notify(&app);
    Ok(())
}

async fn set_app_password(db: &SqlitePool, current: Option<String>, new: Option<String>) -> AppResult<()> {
    let _g = CRYPT.lock().await;
    let mut app_secret_now = None;
    if let Some((h, _, wrapped)) = app_keys(db).await? {
        let ok = match current.as_deref() {
            Some(c) => verify_blocking(c, h).await,
            None => false,
        };
        if !ok {
            return Err(AppError::Invalid("the current app password is wrong".into()));
        }
        if let (Some(w), Some(c)) = (wrapped, current.as_deref()) {
            app_secret_now = Some(unwrap_blocking(w, c).await.ok_or_else(|| AppError::Other(KEY_BROKEN.into()))?);
        }
    }
    match new.filter(|p| !p.is_empty()) {
        Some(pw) => {
            // The same key under the new password, or a first one.
            let (secret, public) = match app_secret_now {
                Some(s) => (s, seal::public_of(&s)),
                None => seal::new_keypair(),
            };
            sqlx::query(
                "INSERT INTO app_lock (id, hash, public_key, secret) VALUES (1, ?1, ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET hash = excluded.hash, public_key = excluded.public_key, secret = excluded.secret",
            )
            .bind(hash_blocking(pw.clone()).await)
            .bind(seal::encode_key(&public))
            .bind(wrap_blocking(secret, &pw).await)
            .execute(db)
            .await?;
        }
        None => {
            let using: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chats WHERE lock_kind = ?1")
                .bind(KIND_APP)
                .fetch_one(db)
                .await?;
            if using > 0 {
                let (s, verb) = if using == 1 { ("", "uses") } else { ("s", "use") };
                return Err(AppError::Invalid(format!(
                    "{using} locked chat{s} {verb} the app password; remove their locks first"
                )));
            }
            // Per-chat locks keep their own passwords; their copies sealed to
            // the app key go with it.
            sqlx::query("UPDATE chats SET lock_secret_app = NULL WHERE lock_secret_app IS NOT NULL").execute(db).await?;
            sqlx::query("DELETE FROM app_lock").execute(db).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
pub mod tests_support {
    /// Stand in for a successful `unlock_chat` without a password round.
    pub fn open_session(root: &str) {
        open_for(&super::Holder::Window, root);
    }

    pub fn open_for(h: &super::Holder, root: &str) {
        super::sessions(|s| s.open(h, root, super::Moment::now()));
    }

    /// Lock `root` with a password of its own, and encrypt what nobody has open.
    pub async fn lock_and_seal(db: &sqlx::SqlitePool, root: &str, password: &str) {
        super::lock_as_asked(db, root, Some(password.into())).await.unwrap();
        super::seal_closed(db, &Default::default()).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&pool).await.unwrap();
        for (id, parent) in [("a", None), ("a-branch", Some("a")), ("a-sub", Some("a-branch")), ("b", None)] {
            sqlx::query("INSERT INTO chats (id, title, parent_chat_id, created_at, updated_at) VALUES (?1, ?1, ?2, 0, 0)")
                .bind(id)
                .bind(parent)
                .execute(&pool)
                .await
                .unwrap();
        }
        pool
    }

    /// Every command that names a chat asks for its lock, but for what a locked chat's row and menu offer and what only borrows
    /// its zone. (The API has one layer for all of them, `api::chat_lock_mw`.)
    #[test]
    fn the_windows_chat_commands_ask_for_the_lock() {
        let left_open = [
            "rename_chat", "set_chat_project", "add_board_card", "quick_open_in_main", "kept_edits",
            "start_chat_share", "end_chat_share", // refused for a locked chat by itself; stopping is always allowed
            "get_chat_tail", // says it is locked
            "summarize_for_speech", "setup_new_project", "draw_project_icon", "list_skill_commands", "invoke_skill", // its zone or its project's folder, nothing it says
            "cancel_stream", // stopping is always allowed
            "send_message", "regenerate_response", "regenerate_participant", "resume_run", // their turn asks, before it writes anything
        ];
        let mut asks_not = Vec::new();
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let files = ["commands", "commands/messages"].iter().flat_map(|d| std::fs::read_dir(src.join(d)).unwrap().map(|e| e.unwrap().path()));
        for file in files.filter(|p| p.extension().is_some_and(|e| e == "rs")).chain([src.join("limit_resume.rs")]) {
            let text = std::fs::read_to_string(&file).unwrap();
            for command in text.split("#[tauri::command(root = \"crate\")]").skip(1) {
                let command = command.split("\n}\n").next().unwrap();
                let (name, rest) = command.split_once("fn ").unwrap().1.split_once('(').unwrap();
                let takes = rest.split('{').next().unwrap();
                let chat = takes.contains("chat_id: String") || takes.contains("chat_id: Option<String>") || (file.ends_with("chats.rs") && takes.contains(" id: String"));
                if chat && !rest.contains("chat_lock::ensure_") && !rest.contains("chat_lock::hold_open") && !left_open.contains(&name) {
                    asks_not.push(name.to_string());
                }
            }
        }
        assert!(asks_not.is_empty(), "{asks_not:?}");
    }

    #[test]
    fn a_password_verifies_and_a_wrong_one_does_not() {
        let h = hash_with("correct horse", 1_000);
        assert!(h.starts_with("pbkdf2-sha256$1000$"));
        assert!(verify_password("correct horse", &h));
        assert!(!verify_password("correct hors", &h));
        assert!(!verify_password("", &h));
        // Salted: the same password never hashes the same way twice.
        assert_ne!(h, hash_with("correct horse", 1_000));
        // Malformed or foreign hashes are a mismatch, never a panic.
        for bad in ["", "plain", "pbkdf2-sha256$0$AAAA$AAAA", "md5$1$a$b", &format!("{h}$extra")] {
            assert!(!verify_password("correct horse", bad), "{bad}");
        }
        assert!(hash_password("x").starts_with(&format!("{SCHEME}${ITERATIONS}$")));
    }

    /// RFC 7914 §11's PBKDF2-HMAC-SHA256 vector (P="passwd", S="salt", c=1),
    /// so `derive` is PBKDF2 and not merely self-consistent.
    #[test]
    fn derive_matches_the_published_vector() {
        let got = derive(b"passwd", b"salt", 1);
        let want = [
            0x55, 0xac, 0x04, 0x6e, 0x56, 0xe3, 0x08, 0x9f, 0xec, 0x16, 0x91, 0xc2, 0x25, 0x44, 0xb6, 0x05,
            0xf9, 0x41, 0x85, 0x21, 0x6d, 0xde, 0x04, 0x65, 0xe6, 0x8b, 0x9d, 0x57, 0xc2, 0x0d, 0xac, 0xbc,
        ];
        assert_eq!(got, want);
    }

    #[tokio::test]
    async fn deleting_a_locked_chat_or_one_under_a_lock_leaves_its_children_locked() {
        let db = pool().await;
        sqlx::query("UPDATE chats SET lock_kind = 'chat', lock_hash = 'h' WHERE id = 'a'").execute(&db).await.unwrap();
        // A chat under the lock, not its root: its child must not fall out from under it.
        hand_down(&db, "a-branch").await.unwrap();
        sqlx::query("DELETE FROM chats WHERE id = 'a-branch'").execute(&db).await.unwrap();
        assert_eq!(lock_root(&db, "a-sub").await.unwrap().as_deref(), Some("a-sub"));
        let kept: (Option<String>, Option<String>) =
            sqlx::query_as("SELECT lock_kind, lock_hash FROM chats WHERE id = 'a-sub'").fetch_one(&db).await.unwrap();
        assert_eq!(kept, (Some("chat".into()), Some("h".into())), "the same password opens it");
        // The root itself, and a chat under no lock hands nothing down.
        sqlx::query("INSERT INTO chats (id, title, parent_chat_id, created_at, updated_at) VALUES ('a-2', 'x', 'a', 0, 0), ('b-1', 'x', 'b', 0, 0)").execute(&db).await.unwrap();
        hand_down(&db, "a").await.unwrap();
        hand_down(&db, "b").await.unwrap();
        sqlx::query("DELETE FROM chats WHERE id IN ('a', 'b')").execute(&db).await.unwrap();
        assert_eq!(lock_root(&db, "a-2").await.unwrap().as_deref(), Some("a-2"));
        assert_eq!(lock_root(&db, "b-1").await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_copy_that_hangs_under_nothing_takes_the_lock_with_it() {
        let db = pool().await;
        sqlx::query("INSERT INTO chats (id, title, parent_chat_id, lock_kind, lock_hash, created_at, updated_at) VALUES ('cp-src', 'x', NULL, 'chat', 'h', 0, 0), ('cp-under', 'x', 'cp-src', NULL, NULL, 0, 0), ('cp-1', 'x', NULL, NULL, NULL, 0, 0), ('cp-2', 'x', NULL, NULL, NULL, 0, 0), ('cp-3', 'x', NULL, NULL, NULL, 0, 0)").execute(&db).await.unwrap();
        copy_lock(&mut db.acquire().await.unwrap(), "cp-under", "cp-1").await.unwrap();
        assert_eq!(lock_root(&db, "cp-1").await.unwrap().as_deref(), Some("cp-1"), "even from a chat under the lock");
        assert!(!is_unlocked("cp-1"));
        tests_support::open_session("cp-src");
        copy_lock(&mut db.acquire().await.unwrap(), "cp-under", "cp-2").await.unwrap();
        assert!(is_unlocked("cp-2"), "open for whoever had it open");
        copy_lock(&mut db.acquire().await.unwrap(), "b", "cp-3").await.unwrap();
        assert_eq!(lock_root(&db, "cp-3").await.unwrap(), None);
    }

    #[tokio::test]
    async fn deleting_a_closed_locked_chat_needs_its_password_and_never_takes_the_token() {
        let db = pool().await;
        sqlx::query("INSERT INTO chats (id, title, lock_kind, lock_hash, created_at, updated_at) VALUES ('del-locked', 't', 'chat', ?1, 0, 0)")
            .bind(hash_with("pw", 1_000)).execute(&db).await.unwrap();
        // The static token holds no unlocks and can't use a password either.
        let token = as_holder(Holder::Nobody, ensure_may_delete(&db, "del-locked", Some("pw"))).await;
        assert!(token.is_err());
        // The window: nothing, a wrong one, then the right one.
        let none = ensure_may_delete(&db, "del-locked", None).await.unwrap_err().to_string();
        assert!(none.contains("needs its password"), "{none}");
        assert!(ensure_may_delete(&db, "del-locked", Some("nope")).await.unwrap_err().to_string().contains("Wrong"));
        ensure_may_delete(&db, "del-locked", Some("pw")).await.unwrap();
        // The password let the delete through without opening the lock.
        assert!(!is_unlocked("del-locked"), "deleting must not open the lock");
        assert!(ensure_may_delete(&db, "del-locked", None).await.is_err());
        // An unlocked chat, or one under no lock, needs nothing.
        tests_support::open_session("del-locked");
        ensure_may_delete(&db, "del-locked", None).await.unwrap();
        ensure_may_delete(&db, "b", None).await.unwrap();
    }

    #[tokio::test]
    async fn a_locked_chat_lists_as_locked_chat_until_it_is_opened() {
        let db = pool().await;
        sqlx::query("UPDATE chats SET lock_kind = 'app' WHERE id = 'a'").execute(&db).await.unwrap();
        let list = |db: SqlitePool| async move {
            let mut rows: Vec<crate::db::models::Chat> =
                sqlx::query_as(&format!("SELECT {} FROM chats ORDER BY id", crate::commands::chats::CHAT_COLS)).fetch_all(&db).await.unwrap();
            redact(&db, &mut rows, false).await.unwrap();
            rows.into_iter().map(|c| (c.id, c.title)).collect::<Vec<_>>()
        };
        let got = list(db.clone()).await;
        assert_eq!(got, vec![
            ("a".into(), LOCKED_TITLE.into()),
            ("a-branch".into(), LOCKED_TITLE.into()),
            ("a-sub".into(), LOCKED_TITLE.into()),
            ("b".into(), "b".to_string()),
        ]);
        // Nor does the row say how its agent ended, or that a plan waits in it.
        let mut row: Vec<crate::db::models::Chat> =
            sqlx::query_as(&format!("SELECT {} FROM chats WHERE id = 'a'", crate::commands::chats::CHAT_COLS)).fetch_all(&db).await.unwrap();
        (row[0].plan_waiting, row[0].agent_ended) = (true, Some("failed".into()));
        redact(&db, &mut row, false).await.unwrap();
        assert_eq!((row[0].plan_waiting, row[0].agent_ended.as_deref()), (false, None));
        // A tab that opened it sees the title; the token, and other tabs, still don't.
        // Its own chat: the session table is shared with tests running alongside.
        sqlx::query("INSERT INTO chats (id, title, lock_kind, created_at, updated_at) VALUES ('redact-tab', 'redact-tab', 'app', 0, 0)")
            .execute(&db).await.unwrap();
        let tab = Holder::Browser("redact-tab-1".into());
        sessions(|s| s.open(&tab, "redact-tab", Moment::now()));
        let titled = |db: SqlitePool, h: Holder| async move {
            let mut rows: Vec<crate::db::models::Chat> =
                sqlx::query_as(&format!("SELECT {} FROM chats WHERE id = 'redact-tab'", crate::commands::chats::CHAT_COLS)).fetch_all(&db).await.unwrap();
            as_holder(h, redact(&db, &mut rows, true)).await.unwrap();
            rows.remove(0).title
        };
        assert_eq!(titled(db.clone(), tab.clone()).await, "redact-tab");
        assert_eq!(titled(db.clone(), Holder::Nobody).await, LOCKED_TITLE);
        assert_eq!(titled(db.clone(), Holder::Browser("redact-tab-2".into())).await, LOCKED_TITLE);
        sessions(|s| s.close_root("redact-tab"));
        // Redacting a read never writes: the stored title is untouched.
        let stored: String = sqlx::query_scalar("SELECT title FROM chats WHERE id = 'a'").fetch_one(&db).await.unwrap();
        assert_eq!(stored, "a");
    }

    #[tokio::test]
    async fn a_lock_covers_branches_and_sub_agents_and_nothing_else() {
        let db = pool().await;
        sqlx::query("UPDATE chats SET lock_kind = 'app' WHERE id = 'a'").execute(&db).await.unwrap();
        assert_eq!(lock_root(&db, "a-sub").await.unwrap().as_deref(), Some("a"));
        assert_eq!(lock_root(&db, "b").await.unwrap(), None);
        let all = locked_chats(&db).await.unwrap();
        assert_eq!(all.len(), 3);
        assert!(!all.contains_key("b"));

        // Locked → closed to the window, to the chat's own tools, and to others.
        assert!(ensure_open(&db, "a-sub").await.is_err());
        assert!(ensure_reachable(&db, Some("a"), "a-sub").await.is_err());
        tests_support::open_session("a");
        assert!(ensure_open(&db, "a-branch").await.is_ok());
        // Open: the chat's own turn reaches its sub-agents; another chat and an
        // unattended job still do not.
        assert!(ensure_reachable(&db, Some("a"), "a-sub").await.is_ok());
        assert!(ensure_reachable(&db, Some("b"), "a-sub").await.is_err());
        assert!(ensure_reachable(&db, None, "a").await.is_err());
        assert!(ensure_reachable(&db, None, "b").await.is_ok());
        // The window's unlock is the window's: a device's turn, or an API
        // request, does not see it.
        let phone = Holder::Device("phone".into());
        assert!(as_holder(phone.clone(), ensure_open(&db, "a")).await.is_err());
        assert!(as_holder(Holder::Nobody, ensure_open(&db, "a")).await.is_err());
        close_everywhere("a");
        assert!(ensure_open(&db, "a").await.is_err());
    }

    /// An unlock is the holder's own, closes after its idle time, and is kept
    /// open only by its own activity.
    #[test]
    fn unlocks_are_per_holder_and_close_when_idle() {
        let mut s = Sessions::default();
        let t0 = Moment::now();
        let idle = Some(Duration::from_secs(300));
        let phone = Holder::Device("phone".into());
        let tablet = Holder::Device("tablet".into());
        s.open(&phone, "x", t0);
        assert!(s.is_open(&phone, "x", t0, idle));
        assert!(!s.is_open(&tablet, "x", t0, idle), "another device");
        assert!(!s.is_open(&Holder::Window, "x", t0, idle), "the window");
        assert!(!s.is_open(&phone, "y", t0, idle), "another lock");

        // Activity keeps it open; another holder's does not.
        s.touch(&phone, t0 + Duration::from_secs(200), idle);
        s.touch(&tablet, t0 + Duration::from_secs(400), idle);
        assert!(s.is_open(&phone, "x", t0 + Duration::from_secs(450), idle));
        assert!(!s.is_open(&phone, "x", t0 + Duration::from_secs(500), idle), "idle");
        // Gone is gone: activity after the idle time does not bring it back.
        assert!(s.take_lapsed(t0 + Duration::from_secs(500), idle) && !s.take_lapsed(t0 + Duration::from_secs(500), idle), "its screens are told, once");
        s.touch(&phone, t0 + Duration::from_secs(501), idle);
        assert!(!s.is_open(&phone, "x", t0 + Duration::from_secs(502), idle));

        // Off: open until closed.
        s.open(&phone, "x", t0);
        assert!(s.is_open(&phone, "x", t0 + Duration::from_secs(86_400), None));
        s.open(&Holder::Window, "x", t0);
        s.close_root("x");
        assert!(!s.is_open(&phone, "x", t0, None) && !s.is_open(&Holder::Window, "x", t0, None));

        // The static token can never hold one.
        s.open(&Holder::Nobody, "x", t0);
        assert!(!s.is_open(&Holder::Nobody, "x", t0, None));
    }

    /// The screen locking closes what was unlocked at this machine, the window
    /// and its browser tabs, and leaves a paired phone its own.
    #[test]
    fn a_screen_lock_closes_this_machines_unlocks_and_not_the_phones() {
        let mut s = Sessions::default();
        let t0 = Moment::now();
        let phone = Holder::Device("phone".into());
        let tab = Holder::Browser("tab".into());
        for h in [&Holder::Window, &tab, &phone] {
            s.open(h, "x", t0);
        }
        assert!(s.close_at_this_machine());
        assert!(!s.is_open(&Holder::Window, "x", t0, None), "the window");
        assert!(!s.is_open(&tab, "x", t0, None), "a browser tab on this machine");
        assert!(s.is_open(&phone, "x", t0, None), "the phone is not this screen");
        assert!(!s.close_at_this_machine(), "nothing left to close here");
    }

    #[tokio::test]
    async fn only_a_person_can_unlock_and_only_for_themselves() {
        let db = pool().await;
        // Their own ids: sessions are process-wide and other tests open "a".
        for (id, parent) in [("u", None), ("u-sub", Some("u"))] {
            sqlx::query("INSERT INTO chats (id, title, parent_chat_id, created_at, updated_at) VALUES (?1, ?1, ?2, 0, 0)")
                .bind(id)
                .bind(parent)
                .execute(&db)
                .await
                .unwrap();
        }
        sqlx::query("UPDATE chats SET lock_kind = 'chat', lock_hash = ?1 WHERE id = 'u'")
            .bind(hash_with("pw", 1_000))
            .execute(&db)
            .await
            .unwrap();
        // The API token — scripts and app_control — is refused outright, even
        // with the right password.
        assert!(unlock_as(&db, &Holder::Nobody, "u", "pw").await.is_err());

        let phone = Holder::Device("unlock-test-phone".into());
        assert!(!unlock_as(&db, &phone, "u", "nope").await.unwrap());
        assert!(!is_unlocked_for(&phone, "u"));
        // Through a sub-agent's id: the lock covering it is what opens.
        assert!(unlock_as(&db, &phone, "u-sub", "pw").await.unwrap());
        assert!(is_unlocked_for(&phone, "u"));
        assert!(!is_unlocked_for(&Holder::Window, "u"));
        assert!(!is_unlocked_for(&Holder::Device("other".into()), "u"));
        // An unlocked chat needs no password and opens nothing.
        assert!(unlock_as(&db, &phone, "b", "").await.unwrap());
        assert!(!is_unlocked_for(&phone, "b"));
        close_everywhere("u");
        assert!(!is_unlocked_for(&phone, "u"));
    }

    #[test]
    fn wrong_passwords_back_off_per_device_and_overall() {
        let mut g = Guesses::default();
        let t0 = Moment::now();
        let phone = Holder::Device("phone".into());
        for _ in 0..=FREE_TRIES {
            assert!(g.claim(&phone, t0).is_ok());
        }
        // Counted at the claim, so a burst is refused before any hash runs.
        let wait = g.claim(&phone, t0).unwrap_err();
        assert_eq!(wait, Duration::from_secs(30));
        assert!(g.claim(&phone, t0 + Duration::from_secs(29)).is_err());
        assert!(g.claim(&phone, t0 + Duration::from_secs(30)).is_ok());
        assert_eq!(g.claim(&phone, t0 + Duration::from_secs(31)).unwrap_err(), Duration::from_secs(59), "doubles");
        // Another device has its own count...
        let tablet = Holder::Device("tablet".into());
        assert!(g.claim(&tablet, t0).is_ok());
        // ...and a right password forgives the device that typed it.
        g.succeeded(&phone);
        assert!(g.claim(&phone, t0 + Duration::from_secs(31)).is_ok());

        // Across devices — a device can pair another — the shared count stops
        // them all.
        let mut g = Guesses::default();
        for i in 0..=FREE_TRIES_ALL {
            assert!(g.claim(&Holder::Device(format!("d{}", i / 2)), t0).is_ok());
        }
        assert!(g.claim(&Holder::Device("fresh".into()), t0).is_err());

        // An hour without a failure starts the count again.
        let mut g = Guesses::default();
        for _ in 0..=FREE_TRIES {
            let _ = g.claim(&phone, t0);
        }
        assert!(g.claim(&phone, t0 + FORGET_AFTER + Duration::from_secs(1)).is_ok());
        assert!(g.claim(&phone, t0 + FORGET_AFTER + Duration::from_secs(2)).is_ok());
    }

    /// The computer's sleep is idle time and rest time, for all that `Instant` stands still in it.
    #[tokio::test]
    async fn time_asleep_counts_for_unlocks_and_for_the_rest_after_wrong_passwords() {
        use crate::util::clock::test::sleep;
        let phone = Holder::Device("asleep-test-phone".into());
        sessions(|s| s.open(&phone, "asleep-root", Moment::now()));
        sleep(Duration::from_secs(5 * 60));
        assert!(is_unlocked_for(&phone, "asleep-root"), "a short sleep");
        sleep(Duration::from_secs(8 * 60 * 60));
        assert!(!is_unlocked_for(&phone, "asleep-root"), "a night");

        let mut g = Guesses::default();
        while g.claim(&phone, Moment::now()).is_ok() {}
        sleep(Duration::from_secs(20));
        assert!(g.claim(&phone, Moment::now()).is_err());
        sleep(Duration::from_secs(20));
        assert!(g.claim(&phone, Moment::now()).is_ok(), "rested");
    }

    #[test]
    fn an_agent_may_shorten_the_idle_time_never_lengthen_it() {
        assert!(agent_idle_change(15, 5).is_ok());
        assert!(agent_idle_change(15, 15).is_ok());
        assert!(agent_idle_change(0, 60).is_ok(), "switching it on is stricter");
        assert!(agent_idle_change(15, 30).is_err());
        assert!(agent_idle_change(15, 0).is_err(), "off is the loosest of all");
        assert!(agent_idle_change(5, 0).unwrap_err().contains("Settings"));
        assert_eq!(idle_minutes(&serde_json::json!({})), DEFAULT_IDLE_MINUTES);
        assert_eq!(idle_minutes(&serde_json::json!({ IDLE_KEY: 0 })), 0);
        assert_eq!(idle_minutes(&serde_json::json!({ IDLE_KEY: 30 })), 30);
        for bad in [serde_json::json!("never"), serde_json::json!(-1), serde_json::json!(99_999), serde_json::json!(2.5)] {
            assert_eq!(idle_minutes(&serde_json::json!({ IDLE_KEY: bad })), DEFAULT_IDLE_MINUTES, "{bad}");
        }
    }

    #[tokio::test]
    async fn the_event_stream_hides_a_locked_chats_turn_unless_this_holder_opened_it() {
        let db = pool().await;
        sqlx::query("INSERT INTO chats (id, title, lock_kind, created_at, updated_at) VALUES ('s', 's', 'app', 0, 0)")
            .execute(&db)
            .await
            .unwrap();
        let phone = Holder::Device("stream-test-phone".into());
        let ev = |id: &str| serde_json::json!({ "chatId": id, "event": { "type": "delta" } }).to_string();
        let mut gate = StreamGate::default();
        assert!(gate.allows(&db, &phone, &ev("b")).await);
        assert!(!gate.allows(&db, &phone, &ev("s")).await);
        tests_support::open_session("s");
        assert!(!gate.allows(&db, &phone, &ev("s")).await, "open in the window is not open on the phone");
        tests_support::open_for(&phone, "s");
        assert!(gate.allows(&db, &phone, &ev("s")).await);
        close_everywhere("s");
        assert!(!gate.allows(&db, &phone, &ev("s")).await);
    }

    #[tokio::test]
    async fn agents_lock_only_with_an_app_password_and_the_app_password_recovers() {
        let db = pool().await;
        // No app password yet: the agent-facing lock refuses rather than
        // leaving a chat nobody can open.
        assert!(lock_with_app_password(&db, "b").await.is_err());
        sqlx::query("INSERT INTO app_lock (id, hash) VALUES (1, ?1)")
            .bind(hash_with("app-pw", 1_000))
            .execute(&db)
            .await
            .unwrap();
        lock_with_app_password(&db, "b").await.unwrap();
        assert_eq!(chat_lock(&db, "b").await.unwrap().0.as_deref(), Some(KIND_APP));

        // A per-chat lock opens with its own password or with the app password.
        sqlx::query("UPDATE chats SET lock_kind = 'chat', lock_hash = ?1 WHERE id = 'a'")
            .bind(hash_with("chat-pw", 1_000))
            .execute(&db)
            .await
            .unwrap();
        assert!(password_opens(&db, "a", "app-pw").await.unwrap());
        assert!(password_opens(&db, "a", "chat-pw").await.unwrap());
        // Its own password made its key, sealed to the app key too, so the
        // app password still recovers it.
        assert!(password_opens(&db, "a", "app-pw").await.unwrap());
        assert!(!password_opens(&db, "a", "guess").await.unwrap());
        assert!(!password_opens(&db, "b", "chat-pw").await.unwrap());
    }

    // ─── Encryption ──────────────────────────────────────────────────────────

    const SECRET_WORD: &str = "colorsteel";

    /// Synced with a phone, locked, written in while open, and the lock taken off: the phone hears nothing in between, and all of it after.
    #[tokio::test]
    async fn a_lock_keeps_a_chat_on_its_device_until_it_is_taken_off() {
        use crate::sync::{sync_with, Peer, SyncState};
        let (db, dir) = enc_pool("synclock").await;
        let phone = pool().await;
        let mut st = SyncState::default();
        let words = "SELECT COALESCE(group_concat(id || content, ' '), '') FROM (SELECT id, content FROM messages UNION ALL SELECT id, content FROM memories ORDER BY id)";
        let said = |db: SqlitePool| async move { sqlx::query_scalar::<_, String>(words).fetch_one(&db).await.unwrap() };
        set_app_password(&db, None, Some("app-pw".into())).await.unwrap();
        lock_with_app_password(&db, "synclock").await.unwrap();
        // Open here: readable in the database, and still nobody else's.
        sync_with(&phone, &Peer::Db(db.clone()), "ph", &mut st).await.unwrap();
        assert!(!said(phone.clone()).await.contains(SECRET_WORD));
        seal_closed(&db, &HashSet::new()).await;
        sync_with(&phone, &Peer::Db(db.clone()), "ph", &mut st).await.unwrap();
        assert_eq!(said(phone.clone()).await, "mem-freethe user likes tea", "nor what it is encrypted to");
        assert!(unlock_as(&db, &Holder::Window, "synclock", "app-pw").await.unwrap());
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m-late', 'synclock-branch', 'user', 'while open', 5)").execute(&db).await.unwrap();
        sync_with(&phone, &Peer::Db(db.clone()), "ph", &mut st).await.unwrap();
        assert_eq!(said(phone.clone()).await, "mem-freethe user likes tea");
        assert_eq!(remove_lock(&db, "synclock", "app-pw").await.unwrap(), Some(0));
        sync_with(&phone, &Peer::Db(db.clone()), "ph", &mut st).await.unwrap();
        assert!(said(phone.clone()).await.contains("while open"));
        assert_eq!(said(phone.clone()).await, said(db.clone()).await);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A lock root `root` with a branch and a sub-agent under it, each with a
    /// message (text, reasoning, tool calls) that says the secret word, a
    /// title and summary that do, and a text attachment and a PDF's page on
    /// disk that do. Ids are the test's own: unlocks are process-wide.
    async fn enc_pool(root: &str) -> (SqlitePool, std::path::PathBuf) {
        let db = pool().await;
        let dir = std::env::temp_dir().join(format!("mz-lock-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("pdf")).unwrap();
        let (branch, sub) = (format!("{root}-branch"), format!("{root}-sub"));
        for (id, parent) in [(root, None), (branch.as_str(), Some(root)), (sub.as_str(), Some(branch.as_str()))] {
            sqlx::query("INSERT INTO chats (id, title, context_summary, parent_chat_id, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, 0, 0)")
                .bind(id)
                .bind(format!("{SECRET_WORD} title {id}"))
                .bind(format!("{SECRET_WORD} summary {id}"))
                .bind(parent)
                .execute(&db)
                .await
                .unwrap();
            let content = serde_json::json!([{ "type": "text", "text": format!("the {SECRET_WORD} roof, in {id}") }]).to_string();
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, reasoning, tool_calls, created_at) VALUES (?1, ?2, 'assistant', ?3, ?4, ?5, 0)")
                .bind(format!("m-{id}"))
                .bind(id)
                .bind(content)
                .bind(format!("thinking about {SECRET_WORD}"))
                .bind(format!(r#"[{{"name":"note","arguments":"{SECRET_WORD}"}}]"#))
                .execute(&db)
                .await
                .unwrap();
            sqlx::query("INSERT INTO call_replay (id, data) VALUES (?1, ?2)").bind(format!("m-{id}")).bind(format!(r#"{{"k":"{SECRET_WORD}"}}"#)).execute(&db).await.unwrap();
        }
        let text = dir.join("notes.txt");
        std::fs::write(&text, format!("{SECRET_WORD} notes")).unwrap();
        std::fs::write(dir.join("pdf").join("page_0001.jpg"), format!("{SECRET_WORD} page")).unwrap();
        for (id, chat, msg, name, path, content) in [
            ("att-text", Some(sub.clone()), None, "colorsteel.txt", text.to_string_lossy().to_string(), Some(format!("{SECRET_WORD} notes"))),
            ("att-pdf", None, Some(format!("m-{root}")), "colorsteel.pdf", dir.join("pdf").to_string_lossy().to_string(), None),
        ] {
            sqlx::query("INSERT INTO attachments (id, message_id, chat_id, file_name, file_type, storage_path, content, created_at) VALUES (?1, ?2, ?3, ?4, 'text', ?5, ?6, 0)")
                .bind(id).bind(msg).bind(chat).bind(name).bind(path).bind(content)
                .execute(&db).await.unwrap();
        }
        crate::tools::outputs::keep(Some(&sub), "out", &format!("{SECRET_WORD} log")).unwrap();
        // The rows elsewhere that quote it: a plan with its Markdown copy, a
        // research run, a memory kept in the sub-agent and a project topic
        // remembered in the branch; and a global memory that quotes nothing.
        // Per test process: a shared folder let another process's run (another
        // worker's `cargo test`) write this fixture's plan back in plain text.
        crate::plans::set_docs_root(std::env::temp_dir().join(format!("mz-lock-plan-docs-{}", std::process::id())));
        let steps = serde_json::json!([{ "title": format!("check the {SECRET_WORD} flashing"), "status": "pending" }]).to_string();
        sqlx::query("INSERT INTO plans (id, chat_id, title, goal, context, steps, status, created_at, updated_at) VALUES (?1, ?2, ?3, ?3, ?3, ?4, 'approved', 0, 0)")
            .bind(format!("plan-{root}")).bind(root).bind(format!("{SECRET_WORD} plan")).bind(steps)
            .execute(&db).await.unwrap();
        crate::plans::refresh_doc(&db, &format!("plan-{root}")).await.unwrap();
        sqlx::query("INSERT INTO research_runs (id, chat_id, question, max_searches, max_fetches, notes, created_at, updated_at) VALUES ('rr', ?1, ?2, 1, 1, ?3, 0, 0)")
            .bind(&branch).bind(format!("is {SECRET_WORD} rust-proof?")).bind(format!(r#"["{SECRET_WORD} lasts"]"#))
            .execute(&db).await.unwrap();
        for (id, scope, scope_id, origin, content, title) in [
            ("mem-chat", "chat", Some(sub.as_str()), None, format!("{SECRET_WORD} is green"), None),
            ("mem-topic", "project", Some("p1"), Some(branch.as_str()), format!("{SECRET_WORD} supplier"), Some(format!("{SECRET_WORD} roofing"))),
            ("mem-free", "global", None, None, "the user likes tea".to_string(), None),
        ] {
            sqlx::query("INSERT INTO memories (id, scope, scope_id, origin_chat_id, content, title, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, 0)")
                .bind(id).bind(scope).bind(scope_id).bind(origin).bind(content).bind(title)
                .execute(&db).await.unwrap();
        }
        // What its turns did, and what the second brain read in it.
        crate::events::record(&db, &sub, None, None, "tool_call", "Ran", Some(serde_json::json!({ "command": format!("echo {SECRET_WORD}") }))).await;
        crate::events::record(&db, root, None, None, "guest_steer", "Added", Some(serde_json::json!({ "message": format!("m-{root}") }))).await;
        sqlx::query("INSERT INTO brain_facts (id, kind, text, chat_id, at, created_at) VALUES ('fact', 'todo', ?1, ?2, 0, 0)")
            .bind(format!("order the {SECRET_WORD}")).bind(&branch).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO brain_entities (id, kind, name, created_at) VALUES ('ana', 'person', 'Ana', 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO brain_mentions (id, entity_id, src_kind, src_id, at, text) VALUES ('mention', 'ana', 'chat', ?1, 0, ?2)")
            .bind(root).bind(format!("Ana sells {SECRET_WORD}")).execute(&db).await.unwrap();
        // And what else hangs off its chats: a kept note, a review, a compete run, a queued edit, a queued message, a team
        // note and a picture of the agent's browser.
        let words = format!("[\"{SECRET_WORD}\"]");
        for sql in [
            "INSERT INTO context_pins (id, chat_id, note, created_at) VALUES ('pin', ?1, ?2, 0)",
            "INSERT INTO reviews (id, chat_id, turn_id, findings, fix_prompt, error, created_at, updated_at) VALUES ('rev', ?1, 't', ?2, ?2, ?2, 0, 0)",
            "INSERT INTO compete_runs (id, chat_id, status, task, test_command, baseline, candidates, ranking, reason, review, error, created_at, updated_at)
             VALUES ('run', ?1, 'stopped', ?2, ?2, ?2, ?2, ?2, ?2, ?2, ?2, 0, 0)",
            "INSERT INTO staged_edits (id, chat_id, path, display_path, tool, existed, content, created_at) VALUES ('edit', ?1, ?2, ?2, 'write', 0, ?2, 0)",
            "INSERT INTO pending_messages (id, chat_id, text, hidden) VALUES ('queued-' || ?1, ?1, ?2, ?2)",
            "INSERT INTO work_notes (id, session_id, author_chat_id, author_name, text, created_at) VALUES ('note', ?1, 'someone', 'x', ?2, 0)",
            "INSERT INTO browser_shots (id, chat_id, action, url, title, image, created_at) VALUES ('shot', ?1, 'open', ?2, ?2, CAST(?2 AS BLOB), 0)",
            "INSERT INTO checkpoints (id, chat_id, turn_id, created_at) VALUES ('undo', ?1, 't', 0)",
            "INSERT INTO checkpoint_files (checkpoint_id, path, display_path, existed, link, led_to) VALUES ('undo', '/a/' || ?2, ?2, 0, ?2, ?2), ('undo', '/b/' || ?2, ?2, 0, NULL, NULL)",
        ] {
            sqlx::query(sql).bind(root).bind(&words).execute(&db).await.unwrap();
        }
        // The goal its branch leads, with a worker's instructions; and an automation that ran in it, one over and one that waits.
        for sql in [
            "INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, lead_chat_id, test_command, finish_line, note, created_at, updated_at) VALUES ('goal', ?2, ?2, '', '', ?2, ?1, ?2, ?2, ?2, 0, 0)",
            "INSERT INTO goal_items (id, goal_id, position, title, detail, branch, note, created_at, updated_at) VALUES ('item', 'goal', 1, ?2, ?2, ?2, ?2, 0, 0)",
            "INSERT INTO goal_cards (id, goal_id, kind, title, body, question, comment, created_at) VALUES ('card', 'goal', 'item', ?2, ?2, ?2, ?2, 0)",
            "UPDATE chats SET agent_spec = json_object('instructions', ?2) WHERE id = ?1",
            "INSERT INTO triggers (id, name, kind, prompt, created_at, updated_at) VALUES ('auto', 'Nightly', 'webhook', 'p', 0, 0)",
            "INSERT INTO trigger_runs (id, trigger_id, fired_at, source, event, status, chat_id, output, error, in_call, steps_log)
             VALUES ('ran', 'auto', 0, ?2, json_object('deliveryId', 'd1', 'text', ?2), 'failed', ?1, ?2, ?2, json_object(?1, ?2), json_array(json_object('chatId', ?1, 'error', ?2, 'output', ?2, 'status', 'done')))",
            "INSERT INTO trigger_runs (id, trigger_id, fired_at, source, event, status, chat_id, output, in_call, steps_log)
             VALUES ('waits', 'auto', 0, ?2, json_object('text', ?2), 'waiting', ?1, ?2, json_object(?1, ?2),
                     json_array(json_object('chatId', ?1, 'output', ?2, 'status', 'done'), json_object('message', ?2, 'status', 'waiting', 'type', 'approval')))",
        ] {
            sqlx::query(sql).bind(&branch).bind(&words).execute(&db).await.unwrap();
        }
        (db, dir)
    }

    /// Everything stored about the fixture, as text: rows, the FTS index and the files.
    async fn dump(db: &SqlitePool, dir: &std::path::Path) -> String {
        let chats: Vec<(String, String, Option<String>)> =
            sqlx::query_as("SELECT id, title, context_summary FROM chats ORDER BY id").fetch_all(db).await.unwrap();
        let msgs: Vec<(String, String, Option<String>, Option<String>)> =
            sqlx::query_as("SELECT id, content, reasoning, tool_calls FROM messages ORDER BY id").fetch_all(db).await.unwrap();
        let atts: Vec<(String, String, Option<String>)> =
            sqlx::query_as("SELECT id, file_name, content FROM attachments ORDER BY id").fetch_all(db).await.unwrap();
        let files = [dir.join("notes.txt"), dir.join("pdf").join("page_0001.jpg")]
            .map(|f| String::from_utf8_lossy(&std::fs::read(f).unwrap()).to_string());
        type PlanRow = (String, String, Option<String>, Option<String>, String, Option<String>);
        let plans: Vec<PlanRow> =
            sqlx::query_as("SELECT id, title, goal, context, steps, doc_path FROM plans ORDER BY id").fetch_all(db).await.unwrap();
        let runs: Vec<(String, String, String)> =
            sqlx::query_as("SELECT id, question, notes FROM research_runs ORDER BY id").fetch_all(db).await.unwrap();
        let mems: Vec<(String, String, Option<String>)> =
            sqlx::query_as("SELECT id, content, title FROM memories ORDER BY id").fetch_all(db).await.unwrap();
        let quotes: Vec<(String, Option<String>)> =
            sqlx::query_as("SELECT id, detail FROM session_events UNION ALL SELECT id, text FROM brain_facts UNION ALL SELECT id, text FROM brain_mentions ORDER BY 1")
                .fetch_all(db).await.unwrap();
        // This fixture's plan documents, by the plan id at the end of the name.
        let mut docs: Vec<(String, String)> = std::fs::read_dir(crate::plans::docs_root().unwrap())
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|f| plans.iter().any(|p| f.to_string_lossy().ends_with(&format!("--{}.md", p.0))))
            .map(|f| (f.to_string_lossy().to_string(), std::fs::read_to_string(&f).unwrap()))
            .collect();
        docs.sort();
        let kept: Vec<String> = chats.iter().flat_map(|c| crate::tools::outputs::files(&c.0)).map(|f| String::from_utf8_lossy(&std::fs::read(f).unwrap()).into()).collect();
        let mut more = Vec::new();
        for (table, _, cols) in seal::QUOTES.iter().filter(|q| q.0 != "plans") {
            let v: Vec<String> = sqlx::query_scalar(&format!("SELECT json_array(rowid, {}) FROM {table} ORDER BY rowid", cols.join(", "))).fetch_all(db).await.unwrap();
            more.extend(v);
        }
        let runs_and_specs = "SELECT json_array(id, source, event, output, error, in_call, steps_log) FROM trigger_runs UNION ALL SELECT json_array(id, agent_spec) FROM chats WHERE agent_spec IS NOT NULL ORDER BY 1";
        more.extend(sqlx::query_scalar::<_, String>(runs_and_specs).fetch_all(db).await.unwrap());
        let shots: Vec<Vec<u8>> = sqlx::query_scalar("SELECT image FROM browser_shots").fetch_all(db).await.unwrap();
        more.extend(shots.iter().map(|s| String::from_utf8_lossy(s).into()));
        format!("{more:?}\n{chats:?}\n{msgs:?}\n{atts:?}\n{files:?}\n{plans:?}\n{runs:?}\n{mems:?}\n{docs:?}\n{kept:?}\n{quotes:?}")
    }

    async fn fts_hits(db: &SqlitePool) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH ?1")
            .bind(SECRET_WORD)
            .fetch_one(db)
            .await
            .unwrap()
    }

    async fn sealed_everywhere(db: &SqlitePool, dir: &std::path::Path) {
        let d = dump(db, dir).await;
        // Only the unlocked chat `b` says anything; it has no secret word.
        assert!(!d.contains(SECRET_WORD), "plaintext left: {d}");
        assert_eq!(fts_hits(db).await, 0, "search has nothing to find");
        let titles: Vec<String> =
            sqlx::query_scalar("SELECT title FROM chats WHERE id != 'b' AND id NOT IN ('a', 'a-branch', 'a-sub')").fetch_all(db).await.unwrap();
        assert!(titles.iter().all(|t| t == LOCKED_TITLE), "{titles:?}");
    }

    /// A turn that starts while the sweep waits on an unlock is seen as running.
    #[tokio::test]
    async fn a_turn_started_while_the_sweep_waits_holds_it_off() {
        let (db, dir) = enc_pool("race").await;
        set_app_password(&db, None, Some("app-pw".into())).await.unwrap();
        let plain = dump(&db, &dir).await;
        lock_with_app_password(&db, "race").await.unwrap();
        let streams = std::sync::Arc::new(tokio::sync::RwLock::new(HashSet::<String>::new()));
        let unlocking = CRYPT.lock().await;
        let (s, db2) = (streams.clone(), db.clone());
        let sweep = tokio::spawn(async move { seal_closed_with(&db2, async { s.read().await.clone() }).await });
        tokio::task::yield_now().await;
        streams.write().await.insert("race".to_string());
        drop(unlocking);
        sweep.await.unwrap();
        assert_eq!(dump(&db, &dir).await, plain);
    }

    #[tokio::test]
    async fn a_locked_chat_is_ciphertext_on_disk_until_its_password_opens_it() {
        let (db, dir) = enc_pool("enc").await;
        set_app_password(&db, None, Some("app-pw".into())).await.unwrap();
        let plain = dump(&db, &dir).await;
        assert_eq!(fts_hits(&db).await, 3);

        lock_with_app_password(&db, "enc").await.unwrap();
        // A turn still running in the sub-agent holds the encrypting off.
        seal_closed(&db, &HashSet::from(["enc-sub".to_string()])).await;
        assert_eq!(dump(&db, &dir).await, plain);
        seal_closed(&db, &HashSet::new()).await;
        sealed_everywhere(&db, &dir).await;
        let sealed = dump(&db, &dir).await;
        assert!(crate::remote::share::asked_again(&db, "enc").await.is_ok(), "a guest's note is still read by SQL");
        let free: String = sqlx::query_scalar("SELECT content FROM memories WHERE id = 'mem-free'").fetch_one(&db).await.unwrap();
        assert_eq!(free, "the user likes tea", "a memory that quotes no locked chat stays as it is");
        let topic: Option<String> = sqlx::query_scalar("SELECT title FROM memories WHERE id = 'mem-topic'").fetch_one(&db).await.unwrap();
        assert!(topic.as_deref().is_some_and(seal::is_sealed), "a topic stays a topic (title not NULL), encrypted");

        // A wrong password opens nothing and changes nothing.
        assert!(!unlock_as(&db, &Holder::Window, "enc-sub", "guess").await.unwrap());
        assert_eq!(dump(&db, &dir).await, sealed);

        // The right one, through a descendant's id, restores it exactly — and
        // the search index with it.
        assert!(unlock_as(&db, &Holder::Window, "enc-sub", "app-pw").await.unwrap());
        assert_eq!(dump(&db, &dir).await, plain);
        assert_eq!(fts_hits(&db).await, 3);

        // Open for anyone, it stays decrypted; a second holder decrypts nothing more.
        let phone = Holder::Device("enc-phone".into());
        assert!(unlock_as(&db, &phone, "enc", "app-pw").await.unwrap());
        sessions(|s| s.close_holder(&Holder::Window));
        seal_closed(&db, &HashSet::new()).await;
        assert_eq!(dump(&db, &dir).await, plain, "the phone still has it open");

        // Closed everywhere ("Lock now", idle, the window hidden): encrypted again.
        close_everywhere("enc");
        seal_closed(&db, &HashSet::new()).await;
        sealed_everywhere(&db, &dir).await;
        assert_ne!(dump(&db, &dir).await, sealed, "fresh nonces each pass");
        // A second pass finds nothing left to do.
        let again = dump(&db, &dir).await;
        seal_closed(&db, &HashSet::new()).await;
        assert_eq!(dump(&db, &dir).await, again);

        // Deleting the root hands its lock and keys down: the branch still opens.
        hand_down(&db, "enc").await.unwrap();
        sqlx::query("DELETE FROM chats WHERE id = 'enc'").execute(&db).await.unwrap();
        assert!(unlock_as(&db, &Holder::Window, "enc-sub", "app-pw").await.unwrap());
        let title: String = sqlx::query_scalar("SELECT title FROM chats WHERE id = 'enc-sub'").fetch_one(&db).await.unwrap();
        assert_eq!(title, format!("{SECRET_WORD} title enc-sub"));
        close_everywhere("enc-branch");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_locked_chat_that_a_full_disk_keeps_readable_is_told_and_encrypted_later() {
        let (db, dir) = enc_pool("full").await;
        set_app_password(&db, None, Some("app-pw".into())).await.unwrap();
        lock_with_app_password(&db, "full").await.unwrap();
        let plain = dump(&db, &dir).await;
        let pages: i64 = sqlx::query_scalar("PRAGMA page_count").fetch_one(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('full-long', 'full', 'user', ?1, 0)").bind("x".repeat(40_000)).execute(&db).await.unwrap();
        sqlx::query(&format!("PRAGMA max_page_count = {}", pages + 12)).execute(&db).await.unwrap();
        assert_eq!(seal_closed_with(&db, async { HashSet::new() }).await.get("full"), Some(&true));
        sqlx::query("PRAGMA max_page_count = 1000000").execute(&db).await.unwrap();
        assert!(!seal_closed_with(&db, async { HashSet::new() }).await.contains_key("full"));
        sqlx::query("DELETE FROM messages WHERE id = 'full-long'").execute(&db).await.unwrap();
        sealed_everywhere(&db, &dir).await;
        assert!(unlock_as(&db, &Holder::Window, "full", "app-pw").await.unwrap());
        assert_eq!(dump(&db, &dir).await, plain, "nothing was lost on the way");
        close_everywhere("full");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Not only the rows: the database file itself keeps no old copies, for a program that reads it (T313). A few
    /// may stay where SQLite rebuilt a page while the text was still there; only "Compact the database" clears those.
    #[tokio::test]
    async fn the_text_of_a_locked_or_deleted_chat_goes_from_the_database_file() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::init(dir.path()).await.unwrap();
        for chat in ["wipelocked", "wipegone", "wipekept"] {
            sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES (?1, 'x', 0, 0)").bind(chat).execute(&db).await.unwrap();
            for n in 0..200 {
                let content = serde_json::json!([{ "type": "text", "text": format!("line {n} says word{chat} again") }]).to_string();
                sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, ?2, 'user', ?3, 0)")
                    .bind(format!("{chat}{n}")).bind(chat).bind(content).execute(&db).await.unwrap();
            }
        }
        let (kb, http) = (crate::brain::BRAIN_ID, reqwest::Client::new());
        crate::brain::pass(&db, &http).await.unwrap();
        for chat in ["wipelocked", "wipegone"] {
            assert!(sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM kb_documents WHERE project_id = ?1 AND source_id = ?2)").bind(kb).bind(chat).fetch_one(&db).await.unwrap());
            sqlx::query("INSERT INTO brain_facts (id, kind, text, chat_id, at, created_at) VALUES (?1, 'todo', ?2, ?1, 0, 0)").bind(chat).bind(format!("ask word{chat}")).execute(&db).await.unwrap();
            crate::events::record(&db, chat, None, None, "tool_call", "Ran", Some(serde_json::json!({ "command": format!("echo word{chat}") }))).await;
        }
        let on_disk = |word: &str| -> usize {
            let count = |f: &str| std::fs::read(dir.path().join(f)).unwrap_or_default().windows(word.len()).filter(|w| *w == word.as_bytes()).count();
            count("multizone.db") + count("multizone.db-wal")
        };
        assert!(on_disk("wordwipelocked") >= 400 && on_disk("wordwipegone") >= 400, "in the messages and in the index");
        set_app_password(&db, None, Some("app-pw".into())).await.unwrap();
        lock_with_app_password(&db, "wipelocked").await.unwrap();
        seal_closed(&db, &HashSet::new()).await;
        assert!(on_disk("wordwipelocked") < 10, "the locked chat's: {}", on_disk("wordwipelocked"));
        // Encrypted by a version that left this table alone: what it says goes from the log too, not only from its row.
        sqlx::query("INSERT INTO reviews (id, chat_id, turn_id, status, findings, created_at, updated_at) VALUES ('wipe-r', 'wipelocked', 't', 'issues', ?1, 0, 0)")
            .bind("wordwipelocked ".repeat(500)).execute(&db).await.unwrap();
        assert!(on_disk("wordwipelocked") >= 400);
        seal_closed(&db, &HashSet::new()).await;
        assert!(on_disk("wordwipelocked") < 10, "its review's: {}", on_disk("wordwipelocked"));
        assert!(crate::commands::chats::delete_row(&db, "wipegone").await.unwrap());
        crate::db::empty_log(&db).await;
        assert!(on_disk("wordwipegone") < 10, "the deleted chat's: {}", on_disk("wordwipegone"));
        let hits = |w: &'static str| sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH ?1").bind(w).fetch_one(&db);
        assert_eq!((hits("wordwipekept").await.unwrap(), hits("wordwipelocked").await.unwrap(), hits("wordwipegone").await.unwrap()), (200, 0, 0));
        sqlx::query("INSERT INTO messages_fts(messages_fts, rank) VALUES ('integrity-check', 1)").execute(&db).await.unwrap();
    }

    /// Quitting while a locked chat is being answered: a step saved after the last encryption stayed readable until the next start.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn nothing_is_written_readable_after_the_last_encryption() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::init(dir.path()).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('quit-ans', 'x', 0, 0)").execute(&db).await.unwrap();
        tests_support::lock_and_seal(&db, "quit-ans", "pw").await;
        assert!(unlock_as(&db, &Holder::Window, "quit-ans", "pw").await.unwrap());
        let writers: Vec<_> = (0..4)
            .map(|w| {
                let db = db.clone();
                tokio::spawn(async move {
                    let mut saved = 0;
                    for n in 0..200 {
                        let step = sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, 'quit-ans', 'assistant', '[{\"type\":\"text\",\"text\":\"wordquitans\"}]', 0)");
                        saved += i64::from(step.bind(format!("{w}-{n}")).execute(&db).await.is_ok());
                        tokio::time::sleep(Duration::from_millis(3)).await;
                    }
                    saved
                })
            })
            .collect();
        tokio::time::sleep(Duration::from_millis(100)).await;
        close_everywhere("quit-ans");
        let last = crate::db::only_ours(&db, Duration::from_secs(60)).await;
        assert_eq!(db.size(), 0, "it ended because nobody writes any more, however busy the computer, not because time was up");
        seal_closed(&last, &HashSet::new()).await;
        crate::db::empty_log(&last).await;
        let mut saved = 0;
        for w in writers {
            saved += w.await.unwrap();
        }
        let (all, readable): (i64, i64) = sqlx::query_as("SELECT COUNT(*), COALESCE(SUM(content LIKE '%wordquitans%'), 0) FROM messages").fetch_one(&last).await.unwrap();
        assert_eq!(readable, 0, "of {all}");
        assert_eq!(all, saved, "every step said to be saved is there");
        assert!(saved > 0);
        // A long read holds quitting up no longer than it may.
        let db = crate::db::init(dir.path()).await.unwrap();
        let _reads = db.acquire().await.unwrap();
        let last = crate::db::only_ours(&db, Duration::from_millis(50)).await;
        assert_eq!((db.size(), sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM messages").fetch_one(&last).await.unwrap()), (1, all));
    }

    /// What a goal or an undo is at work on stays readable for it, but not once the app quits.
    #[cfg(desktop)]
    #[tokio::test]
    async fn quitting_encrypts_what_is_still_at_work() {
        let (db, dir) = enc_pool("atw").await;
        lock_as_asked(&db, "atw", Some("pw".into())).await.unwrap();
        close_everywhere("atw");
        let plain = dump(&db, &dir).await;
        let _held = results::Held::new("atw-branch");
        seal_closed(&db, &HashSet::new()).await;
        assert_eq!(dump(&db, &dir).await, plain);
        assert!(hold_open(&db, "atw").await.is_err(), "nothing begins in a closed one");
        seal_last(&db).await;
        sealed_everywhere(&db, &dir).await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_per_chat_lock_opens_with_its_own_or_the_app_password_and_survives_a_password_change() {
        let (db, dir) = enc_pool("pcl").await;
        set_app_password(&db, None, Some("app-1".into())).await.unwrap();
        let plain = dump(&db, &dir).await;
        lock_as_asked(&db, "pcl", Some("chat-pw".into())).await.unwrap();
        seal_closed(&db, &HashSet::new()).await;
        sealed_everywhere(&db, &dir).await;

        // The app password recovers it.
        assert!(unlock_as(&db, &Holder::Window, "pcl", "app-1").await.unwrap());
        assert_eq!(dump(&db, &dir).await, plain);
        close_everywhere("pcl");
        seal_closed(&db, &HashSet::new()).await;

        // A wrong current password changes nothing; the right one re-wraps the
        // app key, and the chats sealed to it follow without re-encrypting.
        let sealed = dump(&db, &dir).await;
        assert!(set_app_password(&db, Some("nope".into()), Some("app-2".into())).await.is_err());
        set_app_password(&db, Some("app-1".into()), Some("app-2".into())).await.unwrap();
        assert_eq!(dump(&db, &dir).await, sealed);
        assert!(!unlock_as(&db, &Holder::Window, "pcl", "app-1").await.unwrap());
        assert!(unlock_as(&db, &Holder::Window, "pcl", "app-2").await.unwrap());
        assert_eq!(dump(&db, &dir).await, plain);
        close_everywhere("pcl");
        seal_closed(&db, &HashSet::new()).await;
        assert!(unlock_as(&db, &Holder::Window, "pcl", "chat-pw").await.unwrap());
        assert_eq!(dump(&db, &dir).await, plain);
        close_everywhere("pcl");
        seal_closed(&db, &HashSet::new()).await;

        // Removing the lock needs the password and leaves it decrypted for good.
        assert_eq!(remove_lock(&db, "pcl", "nope").await.unwrap(), None);
        assert_eq!(remove_lock(&db, "pcl", "chat-pw").await.unwrap(), Some(0));
        seal_closed(&db, &HashSet::new()).await;
        assert_eq!(dump(&db, &dir).await, plain);
        let keys: (Option<String>, Option<String>) =
            sqlx::query_as("SELECT lock_public, lock_secret FROM chats WHERE id = 'pcl'").fetch_one(&db).await.unwrap();
        assert_eq!(keys, (None, None));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A lock is changed whole or not at all, whatever stops the change.
    #[tokio::test]
    async fn a_lock_change_that_fails_leaves_the_old_lock_working() {
        let me = Holder::Device("a_lock_chang".into()); // another test closes everything the window has open
        as_holder(me.clone(), async move {
            let (db, dir) = enc_pool("chg").await;
            let plain = dump(&db, &dir).await;
            lock_as_asked(&db, "chg", Some("one".into())).await.unwrap();
            assert!(unlock_as(&db, &me, "chg", "one").await.unwrap());
            // The keys can't be written.
            let full = "CREATE TRIGGER full BEFORE UPDATE OF lock_public ON chats BEGIN SELECT RAISE(ABORT, 'full'); END";
            sqlx::query(full).execute(&db).await.unwrap();
            assert!(lock_as_asked(&db, "chg", Some("two".into())).await.is_err());
            sqlx::query("DROP TRIGGER full").execute(&db).await.unwrap();
            close_everywhere("chg");
            seal_closed(&db, &HashSet::new()).await;
            sealed_everywhere(&db, &dir).await;
            assert!(!unlock_as(&db, &me, "chg", "two").await.unwrap());
            assert!(unlock_as(&db, &me, "chg", "one").await.unwrap());
            assert_eq!(dump(&db, &dir).await, plain);
            // The same for the change to the app password.
            set_app_password(&db, None, Some("app".into())).await.unwrap();
            sqlx::query(full).execute(&db).await.unwrap();
            assert!(lock_as_asked(&db, "chg", None).await.is_err());
            sqlx::query("DROP TRIGGER full").execute(&db).await.unwrap();
            assert_eq!(lock_root(&db, "chg").await.unwrap().as_deref(), Some("chg"));
            // And both changes, when they can be made.
            lock_as_asked(&db, "chg", Some("two".into())).await.unwrap();
            assert!(unlock_as(&db, &me, "chg", "two").await.unwrap());
            lock_as_asked(&db, "chg", None).await.unwrap();
            seal_closed(&db, &HashSet::new()).await;
            sealed_everywhere(&db, &dir).await;
            assert!(!unlock_as(&db, &me, "chg", "two").await.unwrap());
            assert!(unlock_as(&db, &me, "chg", "app").await.unwrap());
            assert_eq!(dump(&db, &dir).await, plain);
            close_everywhere("chg");
            let _ = std::fs::remove_dir_all(dir);
        })
        .await;
    }

    /// Asked for the app password's lock when no app password is set, the chat keeps the one it has.
    #[tokio::test]
    async fn without_an_app_password_a_chat_keeps_its_own_lock() {
        let me = Holder::Device("no_app".into()); // another test closes everything the window has open
        as_holder(me.clone(), async move {
            let (db, dir) = enc_pool("noapp").await;
            let plain = dump(&db, &dir).await;
            lock_as_asked(&db, "noapp", Some("one".into())).await.unwrap();
            assert!(unlock_as(&db, &me, "noapp", "one").await.unwrap());
            assert!(lock_as_asked(&db, "noapp", None).await.is_err());
            assert_eq!(lock_root(&db, "noapp").await.unwrap().as_deref(), Some("noapp"), "still locked");
            close_everywhere("noapp");
            seal_closed(&db, &HashSet::new()).await;
            sealed_everywhere(&db, &dir).await;
            assert!(unlock_as(&db, &me, "noapp", "one").await.unwrap());
            assert_eq!(dump(&db, &dir).await, plain);
            close_everywhere("noapp");
            let _ = std::fs::remove_dir_all(dir);
        })
        .await;
    }

    /// A damaged value stays as it is, everything else opens, and the lock can still be changed, taken off and set again.
    #[tokio::test]
    async fn a_value_nothing_opens_does_not_hold_the_lock() {
        let me = Holder::Device("damaged".into()); // another test closes everything the window has open
        as_holder(me.clone(), async move {
            let (db, dir) = enc_pool("dmg").await;
            lock_as_asked(&db, "dmg", Some("one".into())).await.unwrap();
            seal_closed(&db, &HashSet::new()).await;
            let page = dir.join("pdf").join("page_0001.jpg");
            let mut bytes = std::fs::read(&page).unwrap();
            *bytes.last_mut().unwrap() ^= 1;
            std::fs::write(&page, &bytes).unwrap();
            sqlx::query("UPDATE messages SET content = 'mzenc:v1:AAAA' WHERE id = 'm-dmg'").execute(&db).await.unwrap();
            let kept = || async {
                let content: String = sqlx::query_scalar("SELECT content FROM messages WHERE id = 'm-dmg'").fetch_one(&db).await.unwrap();
                assert!(content == "mzenc:v1:AAAA" && std::fs::read(&page).unwrap() == bytes, "as they were");
                let notes = std::fs::read_to_string(dir.join("notes.txt")).unwrap();
                let reasoning: String = sqlx::query_scalar("SELECT reasoning FROM messages WHERE id = 'm-dmg'").fetch_one(&db).await.unwrap();
                assert!(notes.contains(SECRET_WORD) && reasoning.contains(SECRET_WORD), "the rest is open");
            };
            assert!(unlock_as(&db, &me, "dmg", "one").await.unwrap());
            assert_eq!(left(|l| l["dmg"].unreadable), 2);
            kept().await;
            let read = crate::commands::chats::read_messages(&db, "dmg", None).await.unwrap();
            assert!(read[0].content.contains("couldn't be decrypted") && read[0].reasoning.as_deref().is_some_and(|r| r.contains(SECRET_WORD)));
            lock_as_asked(&db, "dmg", Some("two".into())).await.unwrap();
            seal_closed(&db, &HashSet::new()).await;
            // Closed, everything else under it is encrypted, so nothing under it can take another lock.
            assert!(lock_as_asked(&db, "dmg-sub", Some("x".into())).await.is_err());
            assert!(unlock_as(&db, &me, "dmg", "two").await.unwrap());
            kept().await;
            assert_eq!(remove_lock(&db, "dmg", "two").await.unwrap(), Some(2));
            kept().await;
            lock_as_asked(&db, "dmg", Some("three".into())).await.unwrap();
            seal_closed(&db, &HashSet::new()).await;
            assert!(unlock_as(&db, &me, "dmg", "three").await.unwrap());
            kept().await;
            close_everywhere("dmg");
            let _ = std::fs::remove_dir_all(dir);
        })
        .await;
    }

    /// A file the key does open but that could not be written back keeps the key: it opens the next time.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_file_that_could_not_be_written_back_keeps_its_key() {
        use std::os::unix::fs::PermissionsExt;
        let me = Holder::Device("stuck".into()); // another test closes everything the window has open
        as_holder(me.clone(), async move {
            let (db, dir) = enc_pool("stk").await;
            let plain = dump(&db, &dir).await;
            lock_as_asked(&db, "stk", Some("one".into())).await.unwrap();
            seal_closed(&db, &HashSet::new()).await;
            let may = |mode| std::fs::set_permissions(dir.join("pdf"), std::fs::Permissions::from_mode(mode)).unwrap();
            may(0o500);
            assert!(unlock_as(&db, &me, "stk", "one").await.unwrap());
            assert!(lock_as_asked(&db, "stk", Some("two".into())).await.is_err());
            assert!(remove_lock(&db, "stk", "one").await.is_err());
            may(0o700);
            assert_eq!(remove_lock(&db, "stk", "one").await.unwrap(), Some(0));
            assert_eq!(dump(&db, &dir).await, plain);
            let _ = std::fs::remove_dir_all(dir);
        })
        .await;
    }

    /// What starts, saves and applies while a chat is closed leaves its encrypted rows as they are, and they work once it is open.
    #[tokio::test]
    async fn what_runs_while_a_chat_is_closed_leaves_its_encrypted_rows_alone() {
        let me = Holder::Device("what_runs_wh".into()); // another test closes everything the window has open
        as_holder(me.clone(), async move {
            use crate::commands::pending;
            let (db, dir) = enc_pool("cls").await;
            sqlx::query("UPDATE compete_runs SET status = 'running', candidates = ?1").bind(serde_json::to_string(&[crate::compete::run::Candidate { k: 1, ..Default::default() }]).unwrap()).execute(&db).await.unwrap();
            lock_as_asked(&db, "cls", Some("pw".into())).await.unwrap();
            seal_closed(&db, &HashSet::new()).await;
            // A restart.
            crate::compete::run::end_cut_off(&db).await;
            pending::restore(&db).await;
            assert!(pending::list("cls").is_empty(), "nothing encrypted is shown or sent");
            pending::sync_chat(&db, "cls").await;
            for force in [false, true] {
                assert!(crate::review::apply_change(&db, "edit", None, force).await.is_err());
            }
            for (table, id) in [("reviews", "rev"), ("compete_runs", "run"), ("staged_edits", "edit"), ("browser_shots", "shot")] {
                assert!(ensure_row_open(&db, table, id).await.is_err(), "{table}");
            }
            ensure_row_open(&db, "reviews", "none").await.unwrap();
            assert!(unlock_as(&db, &me, "cls", "pw").await.unwrap());
            ensure_row_open(&db, "reviews", "rev").await.unwrap();
            assert_eq!(crate::compete::run::get(&db, "run").await.unwrap().candidates.len(), 1);
            let queued = pending::list("cls");
            assert!(queued.len() == 1 && queued[0].held && queued[0].text.contains(SECRET_WORD), "{queued:?}");
            close_everywhere("cls");
            seal_closed(&db, &HashSet::new()).await;
            assert!(unlock_as(&db, &me, "cls", "pw").await.unwrap());
            assert_eq!(pending::list("cls").len(), 1, "not twice");
            // Deleted, nothing of it stays.
            hand_down(&db, "cls").await.unwrap();
            crate::commands::chats::delete_row(&db, "cls").await.unwrap();
            crate::commands::chats::after_delete(&db, "cls").await;
            for t in ["context_pins", "reviews", "compete_runs", "staged_edits", "pending_messages", "work_notes", "browser_shots"] {
                let n: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {t}")).fetch_one(&db).await.unwrap();
                assert_eq!(n, 0, "{t}");
            }
            let _ = std::fs::remove_dir_all(dir);
        })
        .await;
    }

    #[tokio::test]
    async fn a_lock_from_before_encryption_is_keyed_the_first_time_its_password_is_typed() {
        let (db, dir) = enc_pool("old").await;
        // 0.20: an app password with no key, and a chat locked with it.
        sqlx::query("INSERT INTO app_lock (id, hash) VALUES (1, ?1)").bind(hash_with("app-pw", 1_000)).execute(&db).await.unwrap();
        lock_with_app_password(&db, "old").await.unwrap();
        let plain = dump(&db, &dir).await;
        seal_closed(&db, &HashSet::new()).await;
        assert_eq!(dump(&db, &dir).await, plain, "no key yet, nothing to encrypt with");
        assert!(unlock_as(&db, &Holder::Window, "old", "app-pw").await.unwrap());
        close_everywhere("old");
        seal_closed(&db, &HashSet::new()).await;
        sealed_everywhere(&db, &dir).await;
        assert!(unlock_as(&db, &Holder::Window, "old", "app-pw").await.unwrap());
        assert_eq!(dump(&db, &dir).await, plain);
        close_everywhere("old");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_file_another_unlocked_chat_shares_is_left_alone_and_a_closed_lock_cannot_be_relocked_over() {
        let (db, dir) = enc_pool("shr").await;
        set_app_password(&db, None, Some("app-pw".into())).await.unwrap();
        // `b` (unlocked) shares the text file, as a branch made before the lock would.
        sqlx::query("INSERT INTO attachments (id, chat_id, file_name, file_type, storage_path, created_at) VALUES ('att-b', 'b', 'n', 'text', ?1, 0)")
            .bind(dir.join("notes.txt").to_string_lossy().to_string())
            .execute(&db)
            .await
            .unwrap();
        lock_with_app_password(&db, "shr").await.unwrap();
        seal_closed(&db, &HashSet::new()).await;
        assert_eq!(std::fs::read_to_string(dir.join("notes.txt")).unwrap(), format!("{SECRET_WORD} notes"));
        assert!(!std::fs::read(dir.join("pdf").join("page_0001.jpg")).unwrap().windows(10).any(|w| w == SECRET_WORD.as_bytes()));
        // Locking a sub-agent on its own while its data is encrypted under the
        // parent's key would strand it: refused.
        assert!(lock_as_asked(&db, "shr-sub", Some("x".into())).await.is_err());
        assert!(lock_with_app_password(&db, "shr-sub").await.is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A standalone copy of a locked chat uses its files: encrypted once both are closed, and back when either opens.
    #[tokio::test]
    async fn files_a_locked_chat_shares_with_its_copy_are_encrypted_too() {
        let (db, dir) = enc_pool("dup").await;
        set_app_password(&db, None, Some("app-pw".into())).await.unwrap();
        lock_with_app_password(&db, "dup").await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('dup-copy', 'x', 0, 0)").execute(&db).await.unwrap();
        copy_lock(&mut db.acquire().await.unwrap(), "dup", "dup-copy").await.unwrap();
        let file = dir.join("notes.txt");
        sqlx::query("INSERT INTO attachments (id, chat_id, file_name, file_type, storage_path, created_at) VALUES ('att-dup', 'dup-copy', 'n', 'text', ?1, 0)")
            .bind(file.to_string_lossy().to_string()).execute(&db).await.unwrap();
        let clear = || std::fs::read(&file).unwrap() == format!("{SECRET_WORD} notes").as_bytes();
        seal_closed(&db, &HashSet::from(["dup-copy".to_string()])).await;
        assert!(clear(), "the copy is still at work with it");
        for id in ["dup", "dup-copy"] {
            seal_closed(&db, &HashSet::new()).await;
            assert!(!clear());
            // Not the window: another test, run at the same time, closes everything the window has open.
            assert!(unlock_as(&db, &Holder::Device("dup-phone".into()), id, "app-pw").await.unwrap());
            assert!(clear(), "opened by {id}");
            seal_closed(&db, &HashSet::new()).await;
            assert!(clear(), "{id} has it open");
            close_everywhere(id);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Two locked chats with keys of their own that use the same files: each ends up with its own, and reads them.
    #[tokio::test]
    async fn files_shared_under_two_different_locks_are_encrypted_for_each() {
        let (db, dir) = enc_pool("two").await;
        set_app_password(&db, None, Some("app-pw".into())).await.unwrap();
        for (id, file) in [("att-b-text", "notes.txt"), ("att-b-pdf", "pdf")] {
            sqlx::query("INSERT INTO attachments (id, chat_id, file_name, file_type, storage_path, created_at) VALUES (?1, 'b', 'n', 'text', ?2, 0)")
                .bind(id).bind(dir.join(file).to_string_lossy().to_string()).execute(&db).await.unwrap();
        }
        fn files(dir: &std::path::Path) -> Vec<Vec<u8>> {
            std::fs::read_dir(dir).unwrap().flat_map(|e| { let p = e.unwrap().path(); if p.is_dir() { files(&p) } else { vec![std::fs::read(p).unwrap()] } }).collect()
        }
        let texts = |chat: &'static str| {
            let db = db.clone();
            async move {
                let paths: Vec<String> = sqlx::query_scalar("SELECT storage_path FROM attachments WHERE IFNULL(chat_id, substr(message_id, 3)) LIKE ?1 || '%'").bind(chat).fetch_all(&db).await.unwrap();
                let mut all: Vec<Vec<u8>> = paths.iter().flat_map(|p| { let p = std::path::Path::new(p); if p.is_dir() { files(p) } else { vec![std::fs::read(p).unwrap()] } }).collect();
                all.sort();
                all
            }
        };
        let (one, other) = (texts("two").await, texts("b").await);
        lock_with_app_password(&db, "two").await.unwrap();
        lock_with_app_password(&db, "b").await.unwrap();
        for _ in 0..2 {
            seal_closed(&db, &HashSet::new()).await;
        }
        assert!(!files(&dir).iter().any(|f| f.windows(SECRET_WORD.len()).any(|w| w == SECRET_WORD.as_bytes())));
        for (id, was) in [("two", one), ("b", other)] {
            assert!(unlock_as(&db, &Holder::Device("two-phone".into()), id, "app-pw").await.unwrap());
            assert_eq!(texts(id).await, was, "{id} reads what it did");
        }
        for id in ["two", "b"] {
            close_everywhere(id);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A locked chat's files are deleted with it, also while it is open; one that another chat uses is not.
    #[tokio::test]
    async fn deleting_a_locked_chat_deletes_the_files_only_it_uses() {
        let (db, dir) = enc_pool("del").await;
        set_app_password(&db, None, Some("app-pw".into())).await.unwrap();
        lock_with_app_password(&db, "del").await.unwrap();
        let (shared, own, free) = (dir.join("shared.txt"), dir.join("own.txt"), dir.join("free.txt"));
        for (id, chat, file) in [("d1", "del", &shared), ("d2", "b", &shared), ("d3", "del", &own), ("d4", "b", &free)] {
            std::fs::write(file, SECRET_WORD).unwrap();
            sqlx::query("INSERT INTO attachments (id, chat_id, file_name, file_type, storage_path, created_at) VALUES (?1, ?2, 'n', 'text', ?3, 0)")
                .bind(id).bind(chat).bind(file.to_string_lossy().to_string()).execute(&db).await.unwrap();
        }
        assert!(crate::commands::chats::delete_row(&db, "del").await.unwrap());
        assert!(!own.exists() && !dir.join("pdf").exists());
        assert!(shared.exists() && dir.join("notes.txt").exists(), "another chat still uses them");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What a crash left half decrypted beside a file does not stay in the clear.
    #[tokio::test]
    async fn a_half_written_copy_is_gone_once_the_chat_is_encrypted() {
        let (db, dir) = enc_pool("left").await;
        set_app_password(&db, None, Some("app-pw".into())).await.unwrap();
        lock_with_app_password(&db, "left").await.unwrap();
        seal_closed(&db, &HashSet::new()).await;
        let half = std::path::PathBuf::from(format!("{}.mzlock-tmp", crate::tools::outputs::files("left-sub")[0].display()));
        std::fs::write(&half, SECRET_WORD).unwrap();
        seal_closed(&db, &HashSet::new()).await;
        assert!(!half.exists());
        crate::tools::outputs::remove("left-sub");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Search leaves locked chats out inside the query, before its LIMIT.
    #[tokio::test]
    async fn search_leaves_locked_chats_out() {
        let db = pool().await;
        for (id, chat) in [("m1", "a-sub"), ("m2", "b")] {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, ?2, 'user', ?3, 0)")
                .bind(id)
                .bind(chat)
                .bind(serde_json::json!([{ "type": "text", "text": "colorsteel roof" }]).to_string())
                .execute(&db)
                .await
                .unwrap();
        }
        assert_eq!(crate::search::search_messages(&db, "colorsteel").await.unwrap().len(), 2);
        sqlx::query("UPDATE chats SET lock_kind = 'app' WHERE id = 'a'").execute(&db).await.unwrap();
        let hits = crate::search::search_messages(&db, "colorsteel").await.unwrap();
        assert_eq!(hits.iter().map(|h| h.chat_id.as_str()).collect::<Vec<_>>(), ["b"]);
    }

    #[tokio::test]
    async fn locked_chats_leave_the_search_index_whole() {
        // With the word index as migration 060 made it, and without its copy of the passages.
        for moved in [false, true] {
        let db = pool().await;
        if moved {
            crate::knowledge::drop_words_copy(&db).await.unwrap();
        }
        sqlx::raw_sql(
            r#"INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m1', 'a', 'user', '[{"type":"text","text":"qzvxmessage"}]', 0),
                 ('m2', 'a', 'user', '[{"type":"text","text":"kept"}]', 1), ('m3', 'b', 'user', '[{"type":"text","text":"delivery"}]', 0);
               INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p', 'p', 0, 0);
               INSERT INTO kb_documents (id, project_id, path, title, hash, chunk_count, status, indexed_at) VALUES ('d', 'p', 'chat:a', 't', 'h', 1, 'indexed', 0);
               INSERT INTO kb_chunks (id, project_id, document_id, ordinal, text, embedding, created_at) VALUES ('c', 'p', 'd', 0, 'qzvxchunk', x'', 0);
               DELETE FROM kb_documents;
               UPDATE messages SET content = '[]' WHERE id = 'm1';"#,
        )
        .execute(&db)
        .await
        .unwrap();
        let held = "SELECT (SELECT COUNT(*) FROM messages_fts_data WHERE instr(block, CAST('qzvxmessage' AS BLOB)))
                         + (SELECT COUNT(*) FROM kb_chunks_fts_data WHERE instr(block, CAST('qzvxchunk' AS BLOB)))";
        let count = |sql: &'static str| sqlx::query_scalar::<_, i64>(sql).fetch_one(&db);
        assert!(count(held).await.unwrap() > 0);
        let (_, public) = seal::new_keypair();
        sqlx::query("UPDATE chats SET lock_kind = 'app', lock_public = ?1 WHERE id = 'a'").bind(seal::encode_key(&public)).execute(&db).await.unwrap();
        seal::seal_root(&db, "a", &[&"a".to_string()], &[]).await.unwrap();
        assert_eq!(count(held).await.unwrap(), 0);
        assert_eq!(count("SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH 'delivery'").await.unwrap(), 1);
        }
    }
}
