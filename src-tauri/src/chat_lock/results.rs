//! What a locked chat leaves outside itself: the goal it leads, and what automations did in it. Both are shown only where
//! the chat is open, and encrypted with it while nobody has it open.
//!
//! A goal's text sits in plain columns ([`super::seal::QUOTES`]). Here are the columns that hold JSON the app's own SQL
//! reads: they stay JSON, with the words in them encrypted.

use super::seal::{is_sealed, MEMBERS, PREFIX};
use super::{ensure_open, is_unlocked, locked_chats, own_root, Holder, LOCKED_MESSAGE};
use crate::error::{AppError, AppResult};
use crate::goals::Goal;
use crate::triggers::{RunRow, TriggerRun};
use serde_json::{json, Value};
use sqlx::{Row, SqlitePool};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

// ─── At rest ──────────────────────────────────────────────────────────────────

/// Changes one text, or leaves it as it is (`None`).
type Change<'a> = dyn FnMut(&str) -> AppResult<Option<String>> + Send + 'a;

/// The words in a run's step log; the rest of an entry says how far the run is.
const WORDS: [&str; 6] = ["output", "error", "message", "note", "text", "question"];

fn words(v: &mut Value, f: &mut Change) -> AppResult<()> {
    match v {
        Value::Array(a) => a.iter_mut().try_for_each(|x| words(x, f)),
        Value::Object(o) => o.iter_mut().try_for_each(|(k, x)| match x {
            Value::String(s) if WORDS.contains(&k.as_str()) => {
                if let Some(new) = f(s)? {
                    *s = new;
                }
                Ok(())
            }
            _ => words(x, f),
        }),
        _ => Ok(()),
    }
}

/// Encrypted already, or only says that the chat was locked: why nothing ran is no secret, and the way out.
fn as_it_is(s: &str) -> bool {
    is_sealed(s) || s.contains(LOCKED_MESSAGE)
}

fn log_of(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or(Value::Null)
}

/// A whole JSON text put inside another: `{"sealed": …}`, with the id a webhook's call is known by left where SQL looks for it.
fn wrap(text: &str, f: &mut Change) -> AppResult<Option<String>> {
    let v = log_of(text);
    if text == "{}" || v["sealed"].as_str().is_some_and(is_sealed) {
        return Ok(None);
    }
    let Some(sealed) = f(text)? else { return Ok(None) };
    let mut out = json!({ "sealed": sealed });
    if !v["deliveryId"].is_null() {
        out["deliveryId"] = v["deliveryId"].clone();
    }
    Ok(Some(out.to_string()))
}

fn unwrap(text: &str, f: &mut Change) -> AppResult<Option<String>> {
    match log_of(text)["sealed"].as_str() {
        Some(s) if is_sealed(s) => f(s),
        _ => Ok(None),
    }
}

/// A run some of whose steps worked in a member of `t`.
const TOUCHES: &str = "(chat_id IN t OR EXISTS (SELECT 1 FROM t WHERE instr(steps_log, t.id) > 0))";

fn plain_json(col: &str) -> String {
    format!(
        "({col} IS NOT NULL AND {col} != '{{}}' AND CASE WHEN json_valid({col}) THEN IFNULL(substr(json_extract({col}, '$.sealed'), 1, {n}), '') ELSE '' END != '{PREFIX}')",
        n = PREFIX.len()
    )
}

const LOG: &str = "CASE WHEN json_valid(steps_log) THEN steps_log ELSE '[]' END";

/// One of the run's own chats is in `t`, not only named in its words: nothing goes on with the run before that is open.
fn own() -> String {
    format!("(chat_id IN t OR EXISTS (SELECT 1 FROM json_tree({LOG}) c WHERE c.key = 'chatId' AND c.atom IN (SELECT id FROM t)))")
}

fn listed(ids: impl IntoIterator<Item = String>) -> String {
    ids.into_iter().map(|id| format!("'{}'", id.replace('\'', "''"))).collect::<Vec<_>>().join(", ")
}

/// A waiting run that only its answer carries on: no path of it is at work or about to be ([`Held`]), and answering it asks
/// for its chat open ([`ensure_run_open`]).
fn settled() -> String {
    format!(
        "(({} OR trigger_runs.id NOT IN ({}) AND NOT EXISTS (SELECT 1 FROM json_each({LOG}) s WHERE json_extract(s.value, '$.status') IN ('running', 'retrying'))) AND {})",
        ended(),
        listed(held_chats()),
        own()
    )
}

/// A run that goes on once its chat is unlocked ([`park`]), with no path of it at work.
fn waiting() -> String {
    format!("(trigger_runs.id IN ({}) AND trigger_runs.id NOT IN ({}) AND {})", listed(parked_runs()), listed(held_chats()), own())
}

tokio::task_local! {
    /// Set while the app encrypts for the last time before it goes.
    pub(super) static QUITTING: ();
}

/// A run at work that ends with the app. One that carries on after a close waits for its chat then (`triggers::go_on`).
fn ended() -> String {
    if QUITTING.try_with(|_| ()).is_ok() { format!("(trigger_runs.trigger_id NOT IN (SELECT id FROM triggers WHERE carry_on) OR {})", own()) } else { "FALSE".into() }
}

/// Runs with something in the clear. One at work is left until it is over or only waits: its next step reads it.
fn plain_runs() -> String {
    let plain = |c: &str| format!("({c} IS NOT NULL AND substr({c}, 1, {}) != '{PREFIX}' AND instr({c}, '{LOCKED_MESSAGE}') = 0)", PREFIX.len());
    let keys = WORDS.map(|w| format!("'{w}'")).join(", ");
    format!(
        "((status != 'running' OR {}) AND (status != 'waiting' OR {}) OR {}) AND {TOUCHES} AND ({} OR {} OR {} OR {} OR {} OR EXISTS (
           SELECT 1 FROM json_tree(CASE WHEN json_valid(steps_log) THEN steps_log ELSE '[]' END) j
            WHERE j.type = 'text' AND j.key IN ({keys}) AND {}))",
        ended(), settled(), waiting(), plain("source"), plain("output"), plain("error"), plain_json("event"), plain_json("in_call"), plain("j.atom")
    )
}

fn sealed_runs() -> String {
    format!("{TOUCHES} AND instr(source || event || steps_log || IFNULL(output, '') || IFNULL(error, '') || IFNULL(in_call, ''), '{PREFIX}') > 0")
}

fn specs(sealed: bool) -> String {
    let plain = plain_json("agent_spec");
    format!("id IN t AND agent_spec IS NOT NULL AND {}", if sealed { format!("NOT {plain} AND agent_spec != '{{}}'") } else { plain })
}

/// Is anything here of `?1` and what is under its lock in the clear (or, `sealed`, encrypted)?
pub(super) fn any_sql(sealed: bool) -> String {
    let runs = if sealed { sealed_runs() } else { plain_runs() };
    format!("(EXISTS (SELECT 1 FROM trigger_runs WHERE {runs}) OR EXISTS (SELECT 1 FROM chats WHERE {}))", specs(sealed))
}

/// Encrypt (`seal`) or decrypt what is here of `root` with `f`, a row only if it still holds what was read. What another
/// lock encrypted (a run that worked in two locked chats) stays as it is, for that one to open.
pub(super) async fn pass(tx: &mut sqlx::SqliteConnection, root: &str, seal: bool, f: &mut Change<'_>) -> AppResult<()> {
    const COLS: [&str; 6] = ["source", "output", "error", "event", "in_call", "steps_log"];
    let which = if seal { plain_runs() } else { sealed_runs() };
    let done = |s: &str| if seal { as_it_is(s) } else { !is_sealed(s) };
    let rows = sqlx::query(&format!("{MEMBERS} SELECT id, {} FROM trigger_runs WHERE {which}", COLS.join(", "))).bind(root).fetch_all(&mut *tx).await?;
    for row in rows {
        let old = (1..=COLS.len()).map(|i| row.try_get::<Option<String>, _>(i)).collect::<Result<Vec<_>, _>>()?;
        let mut new = old.clone();
        for (i, v) in new.iter_mut().enumerate() {
            let Some(text) = v.as_deref() else { continue };
            let changed = match COLS[i] {
                "steps_log" => {
                    let mut log = log_of(text);
                    words(&mut log, &mut |s: &str| if done(s) { Ok(None) } else { f(s) })?;
                    (!log.is_null()).then(|| log.to_string())
                }
                "event" | "in_call" if seal => wrap(text, f)?,
                "event" | "in_call" => unwrap(text, f)?,
                _ if done(text) => None,
                _ => f(text)?,
            };
            if changed.is_some() {
                *v = changed;
            }
        }
        let mut q = sqlx::query(
            "UPDATE trigger_runs SET source = ?2, output = ?3, error = ?4, event = ?5, in_call = ?6, steps_log = ?7
              WHERE id = ?1 AND source IS ?8 AND output IS ?9 AND error IS ?10 AND event IS ?11 AND in_call IS ?12 AND steps_log IS ?13",
        )
        .bind(row.try_get::<String, _>(0)?);
        for v in new.into_iter().chain(old) {
            q = q.bind(v);
        }
        q.execute(&mut *tx).await?;
    }
    // A sub-agent's instructions: a goal's worker has the goal's text in them.
    let rows: Vec<(String, String)> = sqlx::query_as(&format!("{MEMBERS} SELECT id, agent_spec FROM chats WHERE {}", specs(!seal))).bind(root).fetch_all(&mut *tx).await?;
    for (id, old) in rows {
        if let Some(new) = if seal { wrap(&old, f)? } else { unwrap(&old, f)? } {
            sqlx::query("UPDATE chats SET agent_spec = ?2 WHERE id = ?1 AND agent_spec IS ?3").bind(id).bind(new).bind(old).execute(&mut *tx).await?;
        }
    }
    Ok(())
}

/// A locked chat that leads a goal is not deleted before the goal.
pub async fn ensure_leads_no_goal(db: &SqlitePool, chat: &str) -> AppResult<()> {
    let leads = sqlx::query_scalar::<_, i64>("SELECT 1 FROM goals WHERE lead_chat_id = ?1 LIMIT 1").bind(chat).fetch_optional(db).await?.is_some();
    if leads && own_root(db, chat).await?.is_some() {
        return Err(AppError::Invalid("This locked chat leads a goal, whose text is locked with it. Unlock the chat and delete the goal first, then delete the chat.".into()));
    }
    Ok(())
}

/// Before locked chat `chat` is deleted: what automations did in it goes with it, as its messages do. That they ran, when and
/// for how much stays. A goal's record holds more than the chat (its plan, results and work), so that is deleted first.
pub(super) async fn before_delete(db: &SqlitePool, chat: &str) -> AppResult<()> {
    ensure_leads_no_goal(db, chat).await?;
    let rows: Vec<(String, String, String)> = sqlx::query_as("SELECT id, event, steps_log FROM trigger_runs WHERE chat_id = ?1 OR instr(steps_log, ?1) > 0").bind(chat).fetch_all(db).await?;
    for (id, event, log) in rows {
        let mut log = log_of(&log);
        words(&mut log, &mut |_: &str| Ok(Some(String::new())))?;
        let known = log_of(&event)["deliveryId"].clone();
        let event = if known.is_null() { json!({}) } else { json!({ "deliveryId": known }) };
        sqlx::query("UPDATE trigger_runs SET source = '', output = NULL, error = NULL, in_call = NULL, event = ?2, steps_log = ?3 WHERE id = ?1")
            .bind(&id).bind(event.to_string()).bind(if log.is_null() { "[]".into() } else { log.to_string() }).execute(db).await?;
        // One that waited for it has nothing left to go on with.
        if !held_chats().contains(&id) {
            unpark(&id);
            crate::triggers::chat_gone(db, &id).await?;
        }
    }
    Ok(())
}

// ─── In what is shown ─────────────────────────────────────────────────────────

/// What stands where an automation's words would, unless more than one of its chats has to be unlocked ([`Closed`]).
pub const RUN_LOCKED: &str = "Unlock its chat to see this.";

/// The chats of a run to unlock: "its chat", or by step where it worked under several locks.
pub struct Closed {
    pub chats: String,
    pub several: bool,
}

/// Those of `run` closed to the caller, but for what opens with another of them. `locked` is [`locked_chats`].
pub async fn closed(db: &SqlitePool, run: &TriggerRun, locked: &HashMap<String, String>) -> AppResult<Closed> {
    // Each lock and the first step under it.
    let mut roots: Vec<(&String, Option<usize>)> = vec![];
    for (step, at) in run.steps.iter().zip(1..).map(|(s, i)| (Some(s), Some(i))).chain([(None, None)]) {
        let mut chats = vec![];
        match step {
            Some(s) => chats_in(s, &mut chats),
            None => chats.extend(run.row.chat_id.as_deref()),
        }
        for root in chats.into_iter().filter_map(|c| locked.get(c)) {
            if !roots.iter().any(|(r, _)| *r == root) {
                roots.push((root, at));
            }
        }
    }
    let (mut with_all, mut with_shut) = (HashSet::new(), HashSet::new());
    if roots.len() > 1 {
        for (root, _) in &roots {
            let made = super::made_like(db, root).await?;
            if !is_unlocked(root) {
                with_shut.extend(made.clone());
            }
            with_all.extend(made);
        }
    }
    let apart = roots.iter().filter(|(r, _)| !with_all.contains(*r)).count();
    let shut: Vec<_> = roots.iter().filter(|(r, _)| !is_unlocked(r) && !with_shut.contains(*r)).collect();
    let steps: Vec<String> = shut.iter().filter_map(|(_, at)| at.map(|i| i.to_string())).collect();
    // The one that was locked opens all the others.
    let one = apart <= 1 && shut.iter().all(|(r, _)| !with_all.contains(*r));
    Ok(match steps.as_slice() {
        _ if one || steps.len() < shut.len() => Closed { chats: if shut.len() > 1 { "its chats" } else { "its chat" }.into(), several: shut.len() > 1 },
        [] => Closed { chats: "its chat".into(), several: false },
        [step] => Closed { chats: format!("the chat of step {step}"), several: false },
        [rest @ .., last] => Closed { chats: format!("the chats of steps {} and {last}", rest.join(", ")), several: true },
    })
}
pub const GOAL_LOCKED: &str = "Locked goal";
/// Why a run can't go on though its chat was open when that was asked.
pub const STILL_SEALED: &str = "Nothing was changed: what this run did so far is still encrypted. Unlock its chat and try again. If it says this again, that can't be decrypted any more: run the automation anew.";

fn chats_in<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    match v {
        Value::Array(a) => a.iter().for_each(|x| chats_in(x, out)),
        Value::Object(o) => {
            for (k, x) in o {
                match x {
                    Value::String(s) if k == "chatId" => out.push(s),
                    _ => chats_in(x, out),
                }
            }
        }
        _ => {}
    }
}

/// Take out what these runs did, and what set them off, where one of their chats is closed to the caller.
pub async fn hide_runs(db: &SqlitePool, runs: &mut [TriggerRun]) -> AppResult<()> {
    let locked = locked_chats(db).await?;
    for r in runs {
        let mut steps = Value::Array(std::mem::take(&mut r.steps));
        let mut chats: Vec<&str> = r.row.chat_id.as_deref().into_iter().collect();
        chats_in(&steps, &mut chats);
        let shut = chats.iter().any(|c| locked.get(*c).is_some_and(|root| !is_unlocked(root)))
            // Its chat is gone, or another lock closed it.
            || r.event["sealed"].as_str().is_some_and(is_sealed)
            || [Some(&r.row.source), r.row.output.as_ref(), r.row.error.as_ref()].into_iter().flatten().any(|v| is_sealed(v));
        if shut {
            r.steps = steps.as_array().cloned().unwrap_or_default();
            let unlock = format!("Unlock {} to see this", closed(db, r, &locked).await?.chats);
            words(&mut steps, &mut |_: &str| Ok(Some(String::new())))?;
            r.locked = true;
            r.row.error = r.row.error.take().filter(|e| e.contains(LOCKED_MESSAGE));
            (r.event, r.row.output, r.row.source) = (json!({}), None, String::new());
            r.waiting_for = r.waiting_for.take().map(|_| format!("{unlock}."));
            for w in &mut r.waiting {
                w["message"] = json!(format!("{unlock}."));
            }
            r.unlock = Some(unlock);
        }
        if let Value::Array(s) = steps {
            r.steps = s;
        }
    }
    Ok(())
}

/// Refuse what goes on with run `id` (an answer, a retry) where one of its chats is closed: the next step would hand its
/// words to another chat.
pub async fn ensure_run_open(db: &SqlitePool, id: &str) -> AppResult<()> {
    for c in run_chats(db, id).await? {
        ensure_open(db, &c).await?;
    }
    Ok(())
}

/// The same while one is under a lock at all, open or not ([`under_lock`]).
pub async fn ensure_run_unlocked(db: &SqlitePool, id: &str) -> AppResult<()> {
    for c in run_chats(db, id).await? {
        if under_lock(db, Some(&c)).await {
            return Err(AppError::Invalid(LOCKED_MESSAGE.into()));
        }
    }
    Ok(())
}

/// Is anything of `run` encrypted? Nothing goes on from it then: its next step would be handed that instead of the words.
pub fn run_sealed(run: &RunRow) -> bool {
    let wrapped = |v: &str| log_of(v)["sealed"].as_str().is_some_and(is_sealed);
    let mut found = [Some(&run.source), run.output.as_ref(), run.error.as_ref()].into_iter().flatten().any(|v| is_sealed(v))
        || wrapped(&run.event)
        || run.in_call.as_deref().is_some_and(wrapped);
    let _ = words(&mut log_of(&run.steps_log), &mut |s: &str| {
        found |= is_sealed(s);
        Ok(None)
    });
    found
}

/// Refuse to go on with `run` while any of it is encrypted: its chat was closed a moment ago, or a value doesn't open.
pub fn ensure_run_readable(run: &RunRow) -> AppResult<()> {
    match run_sealed(run) {
        true => Err(AppError::Conflict(STILL_SEALED.into())),
        false => Ok(()),
    }
}

async fn run_chats(db: &SqlitePool, id: &str) -> AppResult<Vec<String>> {
    let row: Option<(Option<String>, String)> = sqlx::query_as("SELECT chat_id, steps_log FROM trigger_runs WHERE id = ?1").bind(id).fetch_optional(db).await?;
    let Some((chat, log)) = row else { return Ok(vec![]) }; // its reader says so
    let log = log_of(&log);
    let mut chats: Vec<&str> = chat.as_deref().into_iter().collect();
    chats_in(&log, &mut chats);
    Ok(chats.into_iter().map(String::from).collect())
}

/// Is `chat` under a lock that isn't open to the caller? One deleted a moment ago ([`crate::undelete`]) is asked by its own.
async fn shut(db: &SqlitePool, chat: &str) -> bool {
    own_root(db, chat).await.map_or(true, |r| r.is_some_and(|root| !is_unlocked(&root)))
}

/// An automation's last error, or a step's answer, that came out of `chat`: nothing where that is closed.
pub async fn shown(db: &SqlitePool, chat: Option<&str>, text: Option<String>) -> Option<String> {
    let text = text.filter(|t| !is_sealed(t))?;
    match chat {
        Some(c) if !text.contains(LOCKED_MESSAGE) && shut(db, c).await => None,
        _ => Some(text),
    }
}

/// Is `chat` under a lock, open or not? A notice goes to screens that never asked for a password, and a board is no part
/// of the chat, so neither gets its words. Not known: as if it were.
pub async fn under_lock(db: &SqlitePool, chat: Option<&str>) -> bool {
    match chat {
        Some(c) => own_root(db, c).await.map_or(true, |r| r.is_some()),
        None => false,
    }
}

/// Is goal `g` closed to the caller, with the chat that leads it?
pub async fn goal_shut(db: &SqlitePool, g: &Goal) -> bool {
    is_sealed(&g.title)
        || match &g.lead_chat_id {
            Some(c) => shut(db, c).await,
            None => false,
        }
}

/// Its text taken out; how it stands stays.
pub fn blank(g: &mut Goal) {
    g.title = GOAL_LOCKED.into();
    for v in [&mut g.description, &mut g.folder, &mut g.base_branch, &mut g.goal_branch] {
        v.clear();
    }
    (g.test_command, g.finish_line, g.note) = (None, None, None);
}

/// A goal's title for a message to the user.
pub async fn goal_title(db: &SqlitePool, title: String, lead: Option<&str>) -> String {
    shown(db, lead, Some(title)).await.unwrap_or_else(|| GOAL_LOCKED.into())
}

pub async fn ensure_goal_open(db: &SqlitePool, id: &str) -> AppResult<()> {
    match goal_shut(db, &crate::goals::get(db, id).await?).await {
        true => Err(AppError::Invalid(LOCKED_MESSAGE.into())),
        false => Ok(()),
    }
}

// ─── A goal at work ───────────────────────────────────────────────────────────

/// Woken when a chat is unlocked: a goal that waited for it goes on.
pub static OPENED: tokio::sync::Notify = tokio::sync::Notify::const_new();
/// The same for automation runs ([`park`]).
pub static RUNS: tokio::sync::Notify = tokio::sync::Notify::const_new();

pub(super) fn opened() {
    OPENED.notify_one();
    RUNS.notify_one();
}

/// The goals whose lock was taken off since: nothing says any more that they waited for it.
pub fn freed() -> std::sync::MutexGuard<'static, HashSet<String>> {
    static F: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    F.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner())
}

fn held() -> &'static Mutex<HashMap<String, usize>> {
    static H: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();
    H.get_or_init(Default::default)
}

/// The lead chats of goals with a step or a worker under way, the runs with one, and the chats an undo is at work in: they are encrypted once that is over.
pub(super) fn held_chats() -> Vec<String> {
    held().lock().unwrap_or_else(|p| p.into_inner()).keys().cloned().collect()
}

/// Keeps a goal's text (by its lead chat), an automation run's (by its id), or a chat's rows readable for the step that reads and writes them.
pub struct Held(String);

impl Held {
    pub fn new(id: &str) -> Held {
        *held().lock().unwrap_or_else(|p| p.into_inner()).entry(id.into()).or_default() += 1;
        Held(id.into())
    }
    /// Nothing else of this goal is under way.
    pub fn alone(&self) -> bool {
        held().lock().unwrap_or_else(|p| p.into_inner()).get(&self.0) == Some(&1)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let mut h = held().lock().unwrap_or_else(|p| p.into_inner());
        if let Some(n) = h.get_mut(&self.0) {
            *n -= 1;
            if *n == 0 {
                h.remove(&self.0);
                super::kick(); // what it kept readable is encrypted now, not at the next minute
            }
        }
    }
}

/// [`Held`] for goal `id`; `None` when its text is encrypted (or it is gone), so there is nothing to work from. Asked with
/// nothing being encrypted meanwhile, so what is read next stays as it is.
pub async fn hold_goal(db: &SqlitePool, id: &str) -> AppResult<Option<Held>> {
    let _g = super::CRYPT.lock().await;
    let row: Option<(Option<String>, String)> = sqlx::query_as("SELECT lead_chat_id, title FROM goals WHERE id = ?1").bind(id).fetch_optional(db).await?;
    Ok(row.filter(|(_, title)| !is_sealed(title)).map(|(lead, _)| Held::new(lead.as_deref().unwrap_or(id))))
}

/// `work` of goal `id`, done as whoever has its chat open, like a run's ([`run_holder`]): a task of its own is else the window's.
/// Nobody has: as the caller, who finds it shut and waits.
pub async fn as_goal_holder<F: std::future::Future>(db: &SqlitePool, id: &str, work: F) -> F::Output {
    let lead: Option<String> = sqlx::query_scalar("SELECT lead_chat_id FROM goals WHERE id = ?1").bind(id).fetch_optional(db).await.ok().flatten().flatten();
    let who = match lead {
        Some(c) => chat_holder(db, &c).await,
        None => None,
    };
    super::as_holder(who.unwrap_or_else(super::current_holder), work).await
}

/// Who has `chat` open: whoever is running now, else anyone. Always someone where it is under no lock.
pub async fn chat_holder(db: &SqlitePool, chat: &str) -> Option<Holder> {
    super::holder_of(own_root(db, chat).await.ok().flatten().as_slice())
}

// ─── An automation run that waits for its chat ────────────────────────────────

/// What its history says meanwhile, of [`Closed`].
pub fn waits(c: &Closed) -> String {
    format!("Waits until {} {} unlocked, then goes on.", c.chats, if c.several { "are" } else { "is" })
}

/// By run: the steps that wait, or None: all of it, as the last close left it.
type Parked = HashMap<String, Option<Vec<usize>>>;

fn parked() -> std::sync::MutexGuard<'static, Parked> {
    static P: OnceLock<Mutex<Parked>> = OnceLock::new();
    P.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner())
}

/// Run `id` (or only its log's entry `at`) goes on once its chats are open, and is encrypted until then.
pub fn park(id: &str, at: Option<usize>) {
    let mut p = parked();
    match at {
        Some(at) => p.entry(id.into()).or_insert_with(|| Some(vec![])).iter_mut().for_each(|v| v.push(at)),
        None => drop(p.insert(id.into(), None)),
    }
    drop(p);
    RUNS.notify_one(); // opened between the look and here
    super::kick();
}

/// It no longer waits: whoever gets it here goes on with it, or ends it.
pub fn unpark(id: &str) -> Option<Option<Vec<usize>>> {
    parked().remove(id)
}

pub fn parked_runs() -> Vec<String> {
    parked().keys().cloned().collect()
}

/// Whether entry `at` of run `id`'s log is what waits, or all of it does.
pub fn is_parked(id: &str, at: usize) -> bool {
    parked().get(id).is_some_and(|steps| steps.as_ref().map_or(true, |s| s.contains(&at)))
}

/// Is `chat` under a lock that nobody at all has open?
pub async fn closed_to_all(db: &SqlitePool, chat: &str) -> bool {
    own_root(db, chat).await.ok().flatten().is_some_and(|root| super::holder_of(&[root]).is_none())
}

/// The locks run `id`'s chats are under. A chat deleted a moment ago is asked by its own, as in [`shut`].
async fn run_roots(db: &SqlitePool, id: &str) -> AppResult<Vec<String>> {
    let mut roots = vec![];
    for c in run_chats(db, id).await? {
        roots.extend(own_root(db, &c).await?);
    }
    Ok(roots)
}

/// Who run `id`'s next chat is written as: whoever has all its locks open. None: nobody does, so it waits.
pub async fn run_holder(db: &SqlitePool, id: &str) -> AppResult<Option<Holder>> {
    Ok(super::holder_of(&run_roots(db, id).await?))
}

/// [`Held`] for run `id` left by a close; None while it has to wait for its chats ([`park`]).
pub async fn hold_run(db: &SqlitePool, id: &str) -> AppResult<Option<Held>> {
    let sealed = || async { AppResult::Ok(run_sealed(&crate::triggers::run_row(db, id).await?)) };
    if run_roots(db, id).await?.is_empty() && !sealed().await? {
        return Ok(Some(Held::new(id)));
    }
    let _g = super::CRYPT.lock().await; // what is read next stays as it is
    Ok((run_holder(db, id).await?.is_some() && !sealed().await?).then(|| Held::new(id)))
}

/// `to`, a new chat for run `id`, takes the lock that run's other chats are under, before anything of them is in it.
pub async fn lock_like_run(db: &SqlitePool, id: &str, to: &str) -> AppResult<()> {
    let roots = run_roots(db, id).await?;
    let Some(root) = roots.first() else { return Ok(()) };
    super::copy_lock(&mut *db.acquire().await?, root, to).await?;
    sqlx::query("UPDATE chats SET lock_of = ?1 WHERE id = ?2").bind(root).bind(to).execute(db).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat_lock::{self as lock, tests_support::open_session, KIND_CHAT};

    /// Chat `root` under a lock that no one has open, leading goal `g`; automation `t` ran in it (`in`), in chat `free`
    /// (`out`), first there and then in `root` (`both`), and waits in it (`waits`).
    async fn pool(root: &str) -> SqlitePool {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for (id, kind) in [(root, Some(KIND_CHAT)), ("free", None)] {
            sqlx::query("INSERT INTO chats (id, title, lock_kind, created_at, updated_at) VALUES (?1, 'x', ?2, 0, 0)").bind(id).bind(kind).execute(&db).await.unwrap();
        }
        for sql in [
            "INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, lead_chat_id, note, status, created_at, updated_at) VALUES ('g', 'colorsteel', 'colorsteel', '/colorsteel', 'm', 'goal/colorsteel', ?1, 'colorsteel', 'running', 0, 0)",
            "INSERT INTO goal_items (id, goal_id, position, title, detail, status, finished_at, cost_micros, created_at, updated_at) VALUES ('i', 'g', 1, 'colorsteel', 'colorsteel', 'done', ?2, 5, 0, 0)",
            "INSERT INTO goal_cards (id, goal_id, item_id, kind, title, body, created_at) VALUES ('c', 'g', 'i', 'item', 'colorsteel', 'colorsteel', 0)",
            "INSERT INTO triggers (id, name, kind, prompt, created_at, updated_at, chat_id, as_schedule) VALUES ('t', 'Nightly', 'schedule', 'p', 0, 0, ?1, 1)",
        ] {
            sqlx::query(sql).bind(root).bind(crate::commands::now_ts()).execute(&db).await.unwrap();
        }
        for (id, first, last, status) in [("in", root, root, "failed"), ("out", "free", "free", "failed"), ("both", "free", root, "done"), ("waits", root, root, "waiting")] {
            let log = json!([
                { "chatId": first, "status": "done", "output": "colorsteel", "type": "run" },
                { "chatId": last, "status": if status == "waiting" { "waiting" } else { "done" }, "output": "colorsteel", "message": "colorsteel", "type": "run" }
            ]);
            sqlx::query("INSERT INTO trigger_runs (id, trigger_id, fired_at, finished_at, source, event, status, chat_id, output, error, steps_log) VALUES (?1, 't', ?5, 1, 'colorsteel', '{\"a\":\"colorsteel\"}', ?2, ?3, 'colorsteel', 'colorsteel', ?4)")
                .bind(id).bind(status).bind(first).bind(log.to_string()).bind(if id == "in" { 9 } else { 1 }).execute(&db).await.unwrap();
        }
        db
    }

    /// Everything that is said about goals and automations, as the window, the API and an agent's tools read it.
    async fn said(db: &SqlitePool) -> String {
        let g = crate::goals::get(db, "g").await.unwrap();
        let mut runs = crate::triggers::runs(db, None, None, 50, true).await.unwrap();
        runs.retain(|r| r.row.id != "out");
        let board = match crate::commands::boards::show_goal(db, "g", Some("new"), &json!({})).await {
            Ok((v, _)) => {
                let id = v["board"]["id"].as_str().unwrap().to_string();
                crate::commands::boards::reviews(db, &id, &[]).await.unwrap().to_string() + &v.to_string()
            }
            Err(e) => e.to_string(),
        };
        [
            crate::goals::view(db, &g).await.unwrap().to_string(),
            crate::goals::summary(db, &g).await.unwrap().to_string(),
            crate::goals::items_with_spend(db, &g).await.map_or_else(|e| e.to_string(), |v| v.to_string()),
            crate::goal_week::summary(db, None, None).await.unwrap().to_string(),
            crate::goal_templates::save_goal(db, "g", "n", false).await.map_or_else(|e| e.to_string(), |t| t.description),
            serde_json::to_string(&runs).unwrap(),
            serde_json::to_string(&crate::schedule::list(db).await.unwrap()).unwrap(),
            crate::handover::step_answer(db, "t", "s2").await.unwrap().unwrap_or_default(),
            crate::commands::zones::delete_zone_in(db, "z").await.unwrap_err().to_string(),
            board,
        ]
        .join("\n")
    }

    #[tokio::test]
    async fn a_locked_chats_goal_and_automation_results_show_only_where_it_is_open() {
        let db = pool("res-show").await;
        sqlx::query("UPDATE goals SET lead_zone_id = 'z'").execute(&db).await.unwrap();
        let shut = said(&db).await;
        assert!(!shut.contains("colorsteel"), "{shut}");
        assert!(shut.contains(GOAL_LOCKED) && shut.contains(r#""locked":true"#) && shut.contains(RUN_LOCKED), "{shut}");
        let out = crate::triggers::runs(&db, None, None, 50, true).await.unwrap().into_iter().find(|r| r.row.id == "out").unwrap();
        assert_eq!((out.locked, out.row.output.as_deref()), (false, Some("colorsteel")), "a run in another chat stays as it is");
        assert!(ensure_run_open(&db, "waits").await.is_err() && ensure_run_open(&db, "out").await.is_ok());
        assert!(crate::grid::fill(&db, &HashSet::new(), "none", &json!({ "rule": "goal", "id": "colorst" })).await.is_err(), "nor found by its words");

        open_session("res-show");
        let open = said(&db).await;
        assert!(open.matches("colorsteel").count() > 20 && !open.contains(GOAL_LOCKED) && !open.contains(RUN_LOCKED), "{open}");
        assert!(ensure_run_open(&db, "waits").await.is_ok());
        let board = crate::commands::boards::show_goal(&db, "g", Some("new"), &json!({})).await.unwrap().0;
        assert_eq!(board["board"]["title"], "Goal", "a new board isn't named after it");
        // An agent's own call, and the notices: never, open or not.
        let agent = lock::as_holder(lock::Holder::Nobody, said(&db)).await;
        assert!(!agent.contains("colorsteel"), "{agent}");
        assert!(ensure_run_unlocked(&db, "in").await.is_err() && under_lock(&db, Some("res-show")).await);
    }

    /// A run's log stays JSON that the app's own SQL reads.
    #[tokio::test]
    async fn encrypted_runs_are_still_read_by_sql_and_come_back_as_they_were() {
        let db = pool("res-seal").await;
        let all = "SELECT group_concat(id || source || event || IFNULL(output, '') || IFNULL(error, '') || steps_log, '|') FROM trigger_runs ORDER BY id";
        let was: String = sqlx::query_scalar(all).fetch_one(&db).await.unwrap();
        lock::lock_as_asked(&db, "res-seal", Some("pw".into())).await.unwrap_err(); // no key yet, and closed
        open_session("res-seal");
        lock::lock_as_asked(&db, "res-seal", Some("pw".into())).await.unwrap();
        let held = hold_goal(&db, "g").await.unwrap().unwrap();
        assert!(held.alone());
        lock::seal_closed(&db, &HashSet::new()).await;
        let title = || sqlx::query_scalar::<_, String>("SELECT title FROM goals").fetch_one(&db);
        assert_eq!(title().await.unwrap(), "colorsteel", "a worker's result is still being taken in");
        drop(held);
        lock::seal_closed(&db, &HashSet::new()).await;
        assert!(is_sealed(&title().await.unwrap()));
        assert!(hold_goal(&db, "g").await.unwrap().is_none(), "nothing to work from");
        let words = |id: &'static str| sqlx::query_scalar::<_, String>("SELECT source || event || IFNULL(output, '') || IFNULL(error, '') || steps_log FROM trigger_runs WHERE id = ?1").bind(id).fetch_one(&db);
        for (id, plain) in [("in", false), ("both", false), ("out", true), ("waits", false)] {
            assert_eq!(words(id).await.unwrap().contains("colorsteel"), plain, "{id}");
        }
        let done: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM trigger_runs r, json_each(r.steps_log) s WHERE json_extract(s.value, '$.status') = 'done' AND json_valid(r.event)").fetch_one(&db).await.unwrap();
        assert_eq!(done, 7);
        assert!(!said_shut(&db).await.contains("mzenc"), "nor is what is encrypted shown");
        assert!(!lock::unlock_as(&db, &lock::Holder::Window, "res-seal", "no").await.unwrap());
        assert!(is_sealed(&title().await.unwrap()));
        assert!(lock::remove_lock(&db, "res-seal", "pw").await.unwrap().is_some());
        assert_eq!(sqlx::query_scalar::<_, String>(all).fetch_one(&db).await.unwrap(), was);
        assert_eq!(title().await.unwrap(), "colorsteel");
        assert!(freed().contains("g"), "it was closed, so its goal waited, and goes on");
    }

    /// A goal works as whoever has its chat open: a phone's unlock is as good as the window's.
    #[tokio::test]
    async fn a_goal_goes_on_as_whoever_opened_its_chat() {
        let db = pool("res-goal-phone").await;
        let shut_now = || async { goal_shut(&db, &crate::goals::get(&db, "g").await.unwrap()).await };
        assert!(as_goal_holder(&db, "g", shut_now()).await, "nobody has it open");
        let phone = lock::Holder::Device("goal-phone".into());
        lock::tests_support::open_for(&phone, "res-goal-phone");
        assert!(shut_now().await, "not open in the window");
        assert!(!as_goal_holder(&db, "g", shut_now()).await);
        assert_eq!(as_goal_holder(&db, "g", async { lock::current_holder() }).await, phone, "and its turns are the phone's");
        lock::sessions(|s| s.close_holder(&phone));
        assert!(as_goal_holder(&db, "g", shut_now()).await);
        // One without a lock, or that is gone: as whoever asks.
        sqlx::query("UPDATE goals SET lead_chat_id = 'free'").execute(&db).await.unwrap();
        let tab = lock::Holder::Browser("goal-tab".into());
        for id in ["g", "gone"] {
            assert_eq!(lock::as_holder(tab.clone(), as_goal_holder(&db, id, async { lock::current_holder() })).await, tab);
        }
    }

    /// What reads a run without asking for its chat keeps its words: a step at work on any path, and what comes right after.
    #[tokio::test]
    async fn a_run_at_work_is_encrypted_once_it_only_waits() {
        let db = pool("res-work").await;
        let of = |status: &'static str| json!([{ "chatId": "res-work", "status": "done", "output": "colorsteel" }, { "status": "waiting", "message": "colorsteel" }, { "chatId": "free", "status": status, "output": "colorsteel" }]);
        for (id, status, log) in [
            ("goes", "running", of("done")),
            ("path", "waiting", of("running")),
            ("again", "waiting", of("retrying")),
            ("held", "waiting", of("done")),
            // Its words name the locked chat, but answering it asks for no chat of that lock.
            ("named", "waiting", json!([{ "chatId": "free", "status": "done", "output": "colorsteel in res-work" }, { "status": "waiting" }])),
        ] {
            sqlx::query("INSERT INTO trigger_runs (id, trigger_id, fired_at, source, status, output, steps_log) VALUES (?1, 't', 1, 's', ?2, 'colorsteel', ?3)")
                .bind(id).bind(status).bind(log.to_string()).execute(&db).await.unwrap();
        }
        let readable = || async {
            lock::seal_closed(&db, &HashSet::new()).await;
            let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM trigger_runs WHERE instr(output || steps_log, 'colorsteel') > 0 ORDER BY id").fetch_all(&db).await.unwrap();
            ids.join(" ")
        };
        open_session("res-work");
        lock::lock_as_asked(&db, "res-work", Some("pw".into())).await.unwrap();
        let held = Held::new("held");
        assert_eq!(readable().await, "again goes held named out path");
        drop(held);
        sqlx::query("UPDATE trigger_runs SET status = 'waiting', steps_log = json_set(steps_log, '$[2].status', 'done') WHERE id IN ('goes', 'path', 'again')").execute(&db).await.unwrap();
        assert_eq!(readable().await, "named out");
    }

    /// Quitting leaves nothing readable of a run at work, whether it ends there or goes on once its chat is unlocked.
    #[cfg(desktop)]
    #[tokio::test]
    async fn quitting_encrypts_a_run_at_work() {
        let db = pool("res-quit").await;
        for on in [false, true] {
            sqlx::query("INSERT INTO triggers (id, name, kind, prompt, created_at, updated_at, carry_on) VALUES (?1, 'n', 'webhook', 'p', 0, 0, ?1)").bind(on).execute(&db).await.unwrap();
        }
        let at_work = json!({ "chatId": "res-quit", "status": "running" });
        let asks = json!([at_work, { "chatId": "res-quit", "status": "waiting", "message": "colorsteel" }]).to_string();
        for (id, trigger, status, log) in [("ends", "0", "running", json!([at_work]).to_string()), ("ends-asking", "0", "waiting", asks.clone()), ("goes", "1", "running", json!([at_work]).to_string()), ("goes-asking", "1", "waiting", asks)] {
            sqlx::query("INSERT INTO trigger_runs (id, trigger_id, fired_at, source, status, chat_id, event, steps_log) VALUES (?1, ?2, 1, 's', ?3, 'res-quit', '{\"body\":\"colorsteel\"}', ?4)")
                .bind(id).bind(trigger).bind(status).bind(log).execute(&db).await.unwrap();
        }
        let readable = || async {
            sqlx::query_scalar::<_, String>("SELECT IFNULL(group_concat(id, ' '), '') FROM (SELECT id FROM trigger_runs WHERE trigger_id != 't' AND instr(event || steps_log, 'colorsteel') > 0 ORDER BY id)").fetch_one(&db).await.unwrap()
        };
        open_session("res-quit");
        lock::lock_as_asked(&db, "res-quit", Some("pw".into())).await.unwrap();
        lock::close_everywhere("res-quit");
        lock::seal_closed(&db, &HashSet::new()).await;
        assert_eq!(readable().await, "ends ends-asking goes goes-asking", "the app goes on, and so do they");
        lock::seal_last(&db).await;
        assert_eq!(readable().await, "");
    }

    /// Taking the lock off opens it for good: a run that waited goes on.
    #[tokio::test]
    async fn a_run_that_waits_goes_on_once_the_lock_is_taken_off() {
        let db = pool("res-off").await;
        // An id of its own: the runs that wait are one list for all tests, and another one's deleted chat took "in" off it.
        sqlx::query("UPDATE trigger_runs SET id = 'off-in', status = 'running' WHERE id = 'in'").execute(&db).await.unwrap();
        open_session("res-off");
        lock::lock_as_asked(&db, "res-off", Some("pw".into())).await.unwrap();
        lock::close_everywhere("res-off");
        assert!(hold_run(&db, "off-in").await.unwrap().is_none());
        park("off-in", None);
        lock::seal_closed(&db, &HashSet::new()).await;
        assert!(run_sealed(&crate::triggers::run_row(&db, "off-in").await.unwrap()));
        assert!(lock::remove_lock(&db, "res-off", "pw").await.unwrap().is_some());
        assert!(hold_run(&db, "off-in").await.unwrap().is_some());
        assert_eq!(unpark("off-in"), Some(None));
    }

    /// T467: a run's later chats have the lock of the one that was locked, each as its own, so opening that one was not
    /// enough and the run went on waiting without a word.
    #[tokio::test]
    async fn opening_the_chat_that_was_locked_opens_those_its_run_made() {
        let pool = pool("like-a").await;
        let db = &pool;
        for (id, at) in [("like-a", 10), ("like-b", 20), ("like-own", 25), ("like-c", 30), ("like-copy", 40)] {
            sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES (?1, 'colorsteel', ?2, 0) ON CONFLICT(id) DO UPDATE SET created_at = ?2").bind(id).bind(at).execute(db).await.unwrap();
        }
        let me = lock::Holder::Device("like-me".into());
        open_session("like-a");
        lock::lock_as_asked(db, "like-a", Some("pw".into())).await.unwrap();
        let log = |chats: &[&str]| json!(chats.iter().map(|c| json!({ "type": "run", "status": "done", "chatId": c, "output": "colorsteel" })).collect::<Vec<_>>()).to_string();
        sqlx::query("INSERT INTO trigger_runs (id, trigger_id, fired_at, source, status, chat_id, steps_log) VALUES ('like', 't', 1, 's', 'running', 'like-a', ?1)").bind(log(&["like-a"])).execute(db).await.unwrap();
        // The run goes on while it is open, in two chats more; the user copies one, and locks another with the same password.
        assert!(lock::unlock_as(db, &me, "like-a", "pw").await.unwrap());
        for to in ["like-b", "like-c"] {
            lock::as_holder(me.clone(), lock_like_run(db, "like", to)).await.unwrap();
        }
        lock::copy_lock(&mut db.acquire().await.unwrap(), "like-b", "like-copy").await.unwrap();
        open_session("like-own");
        lock::lock_as_asked(db, "like-own", Some("pw".into())).await.unwrap();
        sqlx::query("UPDATE trigger_runs SET steps_log = ?1 WHERE id = 'like'").bind(log(&["like-a", "like-b", "like-c"])).execute(db).await.unwrap();
        let shut = || async {
            for c in ["like-a", "like-b", "like-c", "like-own", "like-copy"] {
                lock::close_everywhere(c);
            }
            lock::seal_closed(db, &HashSet::new()).await;
            assert!(hold_run(db, "like").await.unwrap().is_none());
        };
        // What the history says to someone who has none of them open, or only `mine`.
        let says = |mine: &'static [&'static str]| async move {
            let me = lock::Holder::Device("like-reader".into());
            for c in ["like-a", "like-b", "like-c"] {
                lock::sessions(|s| if mine.contains(&c) { s.open(&me, c, lock::Moment::now()) });
            }
            let run = crate::triggers::as_run(crate::triggers::run_row(db, "like").await.unwrap(), String::new());
            let said = lock::as_holder(me.clone(), closed(db, &run, &locked_chats(db).await.unwrap())).await.unwrap();
            lock::sessions(|s| s.close_holder(&me));
            waits(&said)
        };
        let open = |who: &lock::Holder| ["like-a", "like-b", "like-c", "like-own", "like-copy"].into_iter().filter(|c| lock::is_unlocked_for(who, c)).collect::<Vec<_>>();
        let title = |id: &'static str| sqlx::query_scalar::<_, String>("SELECT title FROM chats WHERE id = ?1").bind(id).fetch_one(db);
        shut().await;
        assert_eq!(says(&[]).await, "Waits until its chat is unlocked, then goes on.");
        assert_eq!(says(&["like-a"]).await, "Waits until the chats of steps 2 and 3 are unlocked, then goes on.");
        assert!(!lock::unlock_as(db, &me, "like-a", "no").await.unwrap() && open(&me).is_empty());
        assert!(lock::unlock_as(db, &me, "like-a", "pw").await.unwrap());
        assert_eq!(open(&me), ["like-a", "like-b", "like-c"], "not one the user locked or copied");
        assert_eq!((title("like-c").await.unwrap().as_str(), title("like-copy").await.unwrap() == "colorsteel"), ("colorsteel", false));
        assert_eq!(run_holder(db, "like").await.unwrap(), Some(me.clone()), "so it goes on");

        // One the run made doesn't open the one that was locked, nor does that open one whose password is another by now.
        shut().await;
        assert!(lock::unlock_as(db, &me, "like-c", "pw").await.unwrap());
        assert_eq!(open(&me), ["like-c"]);
        assert!(lock::unlock_as(db, &me, "like-b", "pw").await.unwrap());
        lock::as_holder(me.clone(), lock::lock_as_asked(db, "like-b", Some("other".into()))).await.unwrap();
        shut().await;
        assert!(lock::unlock_as(db, &me, "like-a", "pw").await.unwrap());
        assert_eq!(open(&me), ["like-a", "like-c"]);
        assert!(run_holder(db, "like").await.unwrap().is_none());
        assert_eq!(says(&["like-a", "like-c"]).await, "Waits until the chat of step 2 is unlocked, then goes on.");
        assert_eq!(says(&[]).await, "Waits until the chats of steps 1 and 2 are unlocked, then goes on.");
        assert!(lock::unlock_as(db, &me, "like-b", "other").await.unwrap());
        assert_eq!(run_holder(db, "like").await.unwrap(), Some(me.clone()));

        // "Lock now" closes what it opened. With its lock taken off, the run goes on too, and the other keeps its own.
        lock::close_with_made(db, "like-a").await;
        assert_eq!(open(&me), ["like-b"]);
        assert!(lock::as_holder(me.clone(), lock::remove_lock(db, "like-a", "pw")).await.unwrap().is_some());
        assert_eq!(open(&me), ["like-b", "like-c"]);
        assert_eq!(run_holder(db, "like").await.unwrap(), Some(me));
        assert_eq!(own_root(db, "like-c").await.unwrap().as_deref(), Some("like-c"));
    }

    async fn said_shut(db: &SqlitePool) -> String {
        let runs = crate::triggers::runs(db, None, None, 50, true).await.unwrap();
        serde_json::to_string(&runs).unwrap() + &serde_json::to_string(&crate::schedule::list(db).await.unwrap()).unwrap()
    }

    #[tokio::test]
    async fn a_locked_chats_goal_stays_on_this_device_until_it_is_unlocked() {
        let db = pool("res-sync").await;
        let goals = |v: Vec<crate::sync::Change>| v.into_iter().filter(|c| c.tbl.starts_with("goal") && c.row.is_some()).map(|c| c.tbl).collect::<HashSet<_>>();
        assert_eq!(goals(crate::sync::changes(&db, 0, None, 1000).await.unwrap().changes), HashSet::new());
        sqlx::query("UPDATE chats SET lock_kind = NULL").execute(&db).await.unwrap();
        crate::sync::unlocked(&mut *db.acquire().await.unwrap(), "res-sync").await.unwrap();
        assert_eq!(goals(crate::sync::changes(&db, 0, None, 1000).await.unwrap().changes).len(), 3);
    }

    #[tokio::test]
    async fn deleting_a_locked_chat_takes_its_results_along_and_waits_for_its_goal() {
        let db = pool("res-del").await;
        let e = lock::hand_down(&db, "res-del").await.unwrap_err().to_string();
        assert!(e.contains("delete the goal first"), "{e}");
        sqlx::query("DELETE FROM goals").execute(&db).await.unwrap();
        lock::hand_down(&db, "res-del").await.unwrap();
        let left: Vec<(String, String, String)> = sqlx::query_as("SELECT id, status, source || event || IFNULL(output, '') || IFNULL(error, '') || steps_log FROM trigger_runs ORDER BY id").fetch_all(&db).await.unwrap();
        assert_eq!(left.iter().map(|r| (r.0.as_str(), r.1.as_str(), r.2.contains("colorsteel"))).collect::<Vec<_>>(), [("both", "done", false), ("in", "failed", false), ("out", "failed", true), ("waits", "waiting", false)]);
    }
}
