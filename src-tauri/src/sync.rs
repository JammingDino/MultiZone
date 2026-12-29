//! Phone ↔ computer sync (phase B, docs/PHONE_STANDALONE.md).
//!
//! Both devices run the same schema, so sync is row exchange. Migration 089
//! logs every change to the synced tables by trigger (`sync_log`: one row per
//! synced row, a delete leaves a tombstone), so change detection never depends
//! on a code path remembering to bump `updated_at`. The phone drives: it pulls
//! the computer's changes, resolves them against its own, applies, then pushes
//! its own. The computer only answers `GET /api/sync/changes` and applies
//! `POST /api/sync/apply`. Rules (also in the doc):
//!
//! - A delete wins over an edit on the other side, and never comes back.
//! - A chat whose messages changed on both sides keeps both: the computer's
//!   version stays the chat, and the phone's version becomes a branch of it
//!   ("… (this phone)") on both devices.
//! - Any other row changed on both sides: the later `updated_at` wins, with the computer's clock corrected by the
//!   measured skew; a tie goes to the computer. A chat is two halves, each from the side where it is later: its name
//!   and settings (`edited_at`), and the rest (`updated_at`), so one renamed here and written in there keeps both.
//!   Its `updated_at` (its place in the list) is then at least its newest message's time. With an app from before
//!   `edited_at` on the other side, the chat goes by whole rows.
//! - A board changed (differently) on both sides keeps both: the computer's version stays the
//!   board, the phone's becomes a copy "… (this phone)" on both devices. Board versions and
//!   board audio stay on their device; a board too big to send ([`board_max`]) is not, and a change to the other side's
//!   old one is kept as a copy too. Its place in the lists (`drawn_at`) moves here
//!   only when what is on it changes, so an app from before that column can't move or reset it.
//! - A computer whose data went back to an earlier copy (its app went back a version, or a backup was opened) is read
//!   from the start. What it had and only the phone still has stays here, neither sent nor written over ([`lost`]), until
//!   the user says to give it back; then both sides are kept where both wrote.
//! - Reminders sync, so a phone notifies too; which ones a device has shown (`reminders_fired`)
//!   stays on it.
//! - Locked chats, providers, keys, zones and projects stay on their device;
//!   a chat's zone/project link is kept where it exists and left empty where not.
//! - A chat that asks first for good (Run once, `asks_first`) does so on both; a sync can begin that, never end it.
//!   One that asks only until your next message stays with its device: the mark could come back after you wrote.

use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::SqlitePool;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

/// Synced tables, in the order rows are applied (parents first).
pub const TABLES: &[&str] = &["tags", "chats", "messages", "chat_tags", "memories", "plans", "boards", "pins", "reminders", "goals", "goal_items", "goal_cards", "goal_templates"];
/// A board row bigger than this (its items, with any pasted images) stays on its device.
fn board_max() -> usize { crate::commands::boards::max_bytes().saturating_mul(2).saturating_add(8 << 20) } // a row is JSON in JSON, so its quotes double: any board that saves also syncs
/// Not a table: a row of the log that says a chat's lock was taken off here, so the other side sends what was refused
/// while it was on. An app that doesn't know it skips it.
const UNLOCKED: &str = "unlocked";
/// On the phone, the origin of rows written from the computer.
pub const COMPUTER: &str = "computer";
const PAGE: i64 = 500;
/// The phone writes this many rows of what it pulled at a time, so a message sent there during a first sync isn't kept waiting for
/// all of them. One that stops in between is pulled again, which changes nothing in the rows it has.
const PART: usize = 1000;
/// Between two parts whoever waits to write gets in.
const PAUSE: std::time::Duration = std::time::Duration::from_millis(10);
/// How long the computer has for one answer, a whole board on a slow network included.
const WAIT: std::time::Duration = std::time::Duration::from_secs(if cfg!(test) { 2 } else { 600 });
/// A page ends once its rows weigh this much, so a few big boards don't make one answer of hundreds of MB.
const PAGE_BYTES: usize = 16 << 20;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub seq: i64,
    pub tbl: String,
    pub id: String,
    #[serde(default)]
    pub chat_id: Option<String>,
    pub deleted: bool,
    #[serde(default)]
    pub row: Option<Map<String, Value>>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub changes: Vec<Change>,
    pub next: i64,
    pub more: bool,
    /// The sender's clock (ms), for the skew correction.
    pub now: i64,
    /// The sender's newest migration (0: an app from before 0.23.13), so the phone knows when either side was updated.
    #[serde(default)]
    pub schema: i64,
    /// What the phone asking left at the end of its last sync ([`set_mark`]). Another one than it remembers: this data went
    /// back to an earlier copy. None: an app from before 0.23.14.
    #[serde(default)]
    pub mark: Option<String>,
    /// The titles of this side's boards that are too big to send.
    #[serde(default)]
    pub too_big: Vec<String>,
}

/// This app's newest migration.
fn schema() -> i64 {
    crate::db::MIGRATOR.iter().map(|m| m.version).max().unwrap_or(0)
}

/// Parents first: by table, and a chat after the one it hangs under, however late that one was last written.
fn in_order<T: std::borrow::Borrow<Change>>(changes: &mut [T]) {
    let up: HashMap<String, String> = changes
        .iter()
        .map(|c| c.borrow())
        .filter(|c| c.tbl == "chats")
        .filter_map(|c| Some((c.id.clone(), c.row.as_ref()?.get("parent_chat_id")?.as_str()?.to_string())))
        .collect();
    let depth = |c: &Change| if c.tbl == "chats" { std::iter::successors(up.get(&c.id), |p| up.get(*p)).take(up.len()).count() } else { 0 };
    changes.sort_by_cached_key(|c| { let c = c.borrow(); (TABLES.iter().position(|t| *t == c.tbl), depth(c), c.seq) });
}

fn known(tbl: &str) -> AppResult<()> {
    if TABLES.contains(&tbl) { Ok(()) } else { Err(AppError::Invalid(format!("'{tbl}' is not synced"))) }
}

/// (name, is primary key, not null), primary key columns in key order.
async fn columns(db: &SqlitePool, tbl: &str) -> AppResult<Vec<(String, i64, bool)>> {
    known(tbl)?;
    // An Undo on offer is this device's own: sent, it would delete the chat over there as well.
    Ok(sqlx::query_as("SELECT name, pk, \"notnull\" FROM pragma_table_info(?1) WHERE name NOT IN ('deleting_at', 'deleting_sets')").bind(tbl).fetch_all(db).await?)
}

fn pk_cols(cols: &[(String, i64, bool)]) -> Vec<String> {
    let mut pk: Vec<_> = cols.iter().filter(|c| c.1 > 0).collect();
    pk.sort_by_key(|c| c.1);
    pk.into_iter().map(|c| c.0.clone()).collect()
}

fn pk_where(pk: &[String]) -> String {
    pk.iter().enumerate().map(|(i, c)| format!("\"{c}\" = ?{}", i + 1)).collect::<Vec<_>>().join(" AND ")
}

async fn row_json(db: &SqlitePool, tbl: &str, cols: &[(String, i64, bool)], id: &str) -> AppResult<Option<Map<String, Value>>> {
    known(tbl)?;
    let pk = pk_cols(cols);
    let parts: Vec<&str> = id.split('|').collect();
    if parts.len() != pk.len() {
        return Ok(None);
    }
    let obj = cols.iter().map(|c| format!("'{0}', \"{0}\"", c.0)).collect::<Vec<_>>().join(", ");
    let sql = format!("SELECT json_object({obj}) FROM {tbl} WHERE {}", pk_where(&pk));
    let mut q = sqlx::query_scalar::<_, String>(&sql);
    for p in &parts {
        q = q.bind(*p);
    }
    Ok(q.fetch_optional(db).await?.map(|s| serde_json::from_str(&s)).transpose()?)
}

/// Every chat under a lock, its own or the one it hangs under, and those deleted a moment ago.
async fn locked_chats(c: &mut sqlx::SqliteConnection) -> AppResult<HashSet<String>> {
    let ids: Vec<String> = sqlx::query_scalar(&format!("{} SELECT id FROM locked", crate::chat_lock::HIDDEN_CTE)).fetch_all(c).await?;
    Ok(ids.into_iter().collect())
}

/// Of those, the ones under a lock: what came of them stays out too. What came of a deleted chat outlives it and goes over.
async fn under_lock(c: &mut sqlx::SqliteConnection) -> AppResult<HashSet<String>> {
    let ids: Vec<String> = sqlx::query_scalar(&format!("{} SELECT id FROM locked", crate::chat_lock::LOCKED_CTE)).fetch_all(c).await?;
    Ok(ids.into_iter().collect())
}

/// The chats a row belongs to or came from: its own, what a chat hangs under, and those of a memory.
fn chats_in<'a>(tbl: &str, id: &'a str, chat_id: Option<&'a str>, row: Option<&'a Map<String, Value>>) -> Vec<&'a str> {
    let of = |k: &str| -> Option<&'a str> { row.and_then(|r| r.get(k)).and_then(Value::as_str) };
    let own = match tbl {
        "chats" => [Some(id), of("parent_chat_id")],
        "memories" => [of("scope_id"), of("origin_chat_id")],
        _ => [of("chat_id"), None],
    };
    own.into_iter().chain([chat_id]).flatten().collect()
}

async fn to_changes(db: &SqlitePool, log: Vec<(i64, String, String, Option<String>, bool)>) -> AppResult<Vec<Change>> {
    Ok(page_of(db, log, usize::MAX).await?.0)
}

/// The changes these rows of the log stand for, up to about `room` bytes, and where it stopped if that was before the end.
async fn page_of(db: &SqlitePool, log: Vec<(i64, String, String, Option<String>, bool)>, room: usize) -> AppResult<(Vec<Change>, Option<i64>)> {
    let (hidden, locked) = {
        let mut c = db.acquire().await?;
        (locked_chats(&mut c).await?, under_lock(&mut c).await?)
    };
    let shut: HashSet<String> = sqlx::query_scalar("SELECT id FROM goals WHERE lead_chat_id IN (SELECT value FROM json_each(?1))").bind(serde_json::to_string(&locked)?).fetch_all(db).await?.into_iter().collect();
    let mut cols = HashMap::new();
    for t in TABLES {
        cols.insert(*t, columns(db, t).await?);
    }
    let mut out = Vec::new();
    let (end, mut weight) = (log.last().map(|l| l.0), 0);
    for (seq, tbl, id, chat_id, deleted) in log {
        if tbl == UNLOCKED && !hidden.contains(&id) {
            out.push(Change { seq, tbl, id, chat_id, deleted, row: None });
            continue;
        }
        let Some(c) = cols.get(tbl.as_str()) else { continue };
        let row = match if deleted { Ok(None) } else { row_json(db, &tbl, c, &id).await } {
            Err(AppError::Json(e)) => {
                tracing::warn!("sync: {tbl} {id} can't be read, so it is not sent: {e}"); // not None: that would delete it over there
                continue;
            }
            r => r?,
        };
        // A chat's own memory (scope 'chat') belongs to that chat: it is deleted with it.
        let chat_id = chat_id.or_else(|| {
            let r = row.as_ref().filter(|r| r.get("scope").and_then(Value::as_str) == Some("chat"))?;
            r.get("scope_id")?.as_str().map(str::to_string)
        });
        // Locked chats stay on their device: their rows are sealed with its keys.
        let own = if tbl == "chats" { Some(&id) } else { chat_id.as_ref() };
        if !deleted && (own.is_some_and(|c| hidden.contains(c)) || chats_in(&tbl, &id, chat_id.as_deref(), row.as_ref()).into_iter().any(|c| locked.contains(c))) {
            continue;
        }
        // Nor the goal one leads.
        if !deleted && (shut.contains(&id) || row.as_ref().and_then(|r| r.get("goal_id")).and_then(Value::as_str).is_some_and(|g| shut.contains(g))) {
            continue;
        }
        // Nor one encrypted since `locked` was read.
        if row.iter().flat_map(|r| r.values()).filter_map(Value::as_str).any(crate::chat_lock::seal::is_sealed) {
            continue;
        }
        let deleted = row.is_none();
        if tbl == "boards" {
            if let Some(r) = &row {
                if board_weight(db, &id, r).await? > board_max() {
                    continue;
                }
            }
        }
        let mut row = row;
        if let Some(Value::String(items)) = row.as_mut().filter(|_| tbl == "boards").and_then(|r| r.get_mut("items")) {
            // The other device may be an app from before pictures were kept beside a board: it gets them inline.
            *items = crate::commands::boards::inflate(db, &id, std::mem::take(items)).await?;
        }
        if let Some(r) = row.as_mut().filter(|_| tbl == "chats") {
            // Beside the row's own columns: an app from before it skips it.
            if sqlx::query_scalar::<_, i64>("SELECT 1 FROM asks_first WHERE chat_id = ?1 AND lasts = 1").bind(&id).fetch_optional(db).await?.is_some() {
                r.insert("asks_first".into(), json!(1));
            }
        }
        weight += row.iter().flat_map(|r| r.values()).filter_map(Value::as_str).map(str::len).sum::<usize>();
        out.push(Change { seq, tbl, id, chat_id, deleted, row });
        if weight >= room && Some(seq) != end {
            return Ok((out, Some(seq)));
        }
    }
    Ok((out, None))
}

/// A board's row on its way over: its pictures beside it go inline, so they weigh as they always did.
async fn board_weight(db: &SqlitePool, id: &str, row: &Map<String, Value>) -> AppResult<usize> {
    let beside = match row.get("items").and_then(Value::as_str) {
        Some(items) => crate::commands::boards::pictures_beside(db, id, items).await?,
        None => 0,
    };
    Ok(serde_json::to_string(row).map_or(0, |s| s.len()).saturating_add(beside))
}

/// The titles of the boards here that are too big to go over.
async fn too_big(db: &SqlitePool) -> AppResult<Vec<String>> {
    // A row is at most six times its text, so only the big ones are weighed.
    let maybe: Vec<(String, String)> = sqlx::query_as("SELECT id, title FROM boards WHERE (length(items) + length(pages)) * 6 + (SELECT IFNULL(SUM(length(data)), 0) * 2 FROM board_blobs WHERE board_id = boards.id) > ?1 ORDER BY title")
        .bind(i64::try_from(board_max()).unwrap_or(i64::MAX))
        .fetch_all(db)
        .await?;
    let mut big = vec![];
    for (id, title) in maybe {
        if let Some(row) = row_json(db, "boards", &columns(db, "boards").await?, &id).await? {
            if board_weight(db, &id, &row).await? > board_max() {
                big.push(title);
            }
        }
    }
    Ok(big)
}

fn mark_id(mark: &str) -> &str {
    mark.split(':').next().unwrap_or("")
}

/// Whether `there` was left right after `ours`: the computer took that push, and its answer never came.
fn follows(there: &str, ours: &str) -> bool {
    there.split_once(':').is_some_and(|(_, before)| !before.is_empty() && before == mark_id(ours))
}

/// Remember, in this data, what phone `origin` left at the end of its sync: put back to an earlier copy, it has an earlier one.
pub async fn set_mark(db: &SqlitePool, origin: &str, mark: &str) -> AppResult<()> {
    sqlx::query("INSERT INTO settings (key, value) VALUES ('sync_mark:' || ?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value").bind(origin).bind(mark).execute(db).await?;
    Ok(())
}

/// [`changes`] as phone `who` is answered.
pub async fn page_for(db: &SqlitePool, since: i64, exclude: Option<&str>, limit: i64, who: Option<&str>) -> AppResult<Page> {
    let mut page = changes(db, since, exclude, limit).await?;
    if let Some(who) = who {
        page.mark = Some(setting(db, &format!("sync_mark:{who}")).await.unwrap_or_default());
        if !page.more {
            page.too_big = too_big(db).await?;
        }
    }
    Ok(page)
}

/// Whether board `id` was changed here and is too big to go over: `peer` still has it as it was before that.
async fn unsent(db: &SqlitePool, id: &str, peer: &str) -> AppResult<bool> {
    let ours: Option<i64> = sqlx::query_scalar("SELECT 1 FROM sync_log WHERE tbl = 'boards' AND row_id = ?1 AND deleted = 0 AND origin IS NOT ?2").bind(id).bind(peer).fetch_optional(db).await?;
    if ours.is_none() {
        return Ok(false);
    }
    Ok(match row_json(db, "boards", &columns(db, "boards").await?, id).await? {
        Some(row) => board_weight(db, id, &row).await? > board_max(),
        None => false,
    })
}

/// This device's changes after `since`, leaving out the ones `exclude` wrote.
pub async fn changes(db: &SqlitePool, since: i64, exclude: Option<&str>, limit: i64) -> AppResult<Page> {
    let log: Vec<(i64, String, String, Option<String>, bool)> = sqlx::query_as(
        "SELECT seq, tbl, row_id, chat_id, deleted FROM sync_log
         WHERE seq > ?1 AND origin IS NOT ?2 ORDER BY seq LIMIT ?3",
    )
    .bind(since)
    // `IS NOT ''` keeps every origin, NULL included.
    .bind(exclude.unwrap_or(""))
    .bind(limit)
    .fetch_all(db)
    .await?;
    let more = log.len() as i64 == limit;
    let next = match log.last() {
        Some(l) => l.0,
        // Less than was asked for: this database was put back to an earlier copy, and the phone starts over.
        None => since.min(head(db).await?),
    };
    let (changes, cut) = page_of(db, log, if limit == i64::MAX { usize::MAX } else { PAGE_BYTES }).await?;
    Ok(Page { changes, next: cut.unwrap_or(next), more: more || cut.is_some(), now: crate::commands::now_ts(), schema: schema(), mark: None, too_big: vec![] })
}

/// What an app from before 0.23.13 skipped or lost when it was sent it: the archived chats, the pins, and what each branch
/// hangs under, as they are now.
pub async fn marks(db: &SqlitePool) -> AppResult<Page> {
    let log: Vec<(i64, String, String, Option<String>, bool)> = sqlx::query_as(
        "SELECT seq, tbl, row_id, chat_id, deleted FROM sync_log
          WHERE deleted = 0 AND (tbl = 'pins' OR (tbl = 'chats' AND row_id IN (SELECT id FROM chats WHERE archived_at IS NOT NULL OR parent_chat_id IS NOT NULL))) ORDER BY seq",
    )
    .fetch_all(db)
    .await?;
    Ok(Page { changes: to_changes(db, log).await?, next: 0, more: false, now: crate::commands::now_ts(), schema: schema(), mark: None, too_big: vec![] })
}

/// Logs this device's own again, for a computer that didn't know them until now.
async fn mark_again(db: &SqlitePool) -> AppResult<()> {
    sqlx::query("UPDATE chats SET archived_at = archived_at WHERE archived_at IS NOT NULL").execute(db).await?;
    sqlx::query("UPDATE pins SET pinned_at = pinned_at").execute(db).await?;
    Ok(())
}

/// A chat as it is now: its row and every message, as upserts.
pub async fn chat_rows(db: &SqlitePool, chat_id: &str) -> AppResult<Vec<Change>> {
    let mut log: Vec<(i64, String, String, Option<String>, bool)> =
        vec![(0, "chats".into(), chat_id.into(), Some(chat_id.into()), false)];
    let msgs: Vec<String> = sqlx::query_scalar("SELECT id FROM messages WHERE chat_id = ?1 ORDER BY created_at")
        .bind(chat_id)
        .fetch_all(db)
        .await?;
    log.extend(msgs.into_iter().map(|m| (0, "messages".into(), m, Some(chat_id.to_string()), false)));
    Ok(to_changes(db, log).await?.into_iter().filter(|c| !c.deleted).collect())
}

/// What the Settings line says when a sync fails: no URL or socket detail, and a refused token says to pair again.
fn error_text(e: &str) -> String {
    if e.contains("401") || e.contains("403") {
        "The computer no longer accepts this phone. Pair it again (Settings → Phone & remote).".into()
    } else if e.contains("couldn't connect") || e.contains("timed out") || e.contains("error sending request") {
        "Couldn't reach the computer. Check you're on the same network or Tailscale.".into()
    } else {
        format!("Couldn't sync with the computer: {e}")
    }
}

/// The lock on chat `root` is gone: log it, its branches and what came of them again. What was written while it was locked
/// was passed over by every sync since.
pub async fn unlocked(tx: &mut sqlx::SqliteConnection, root: &str) -> AppResult<()> {
    log_again(tx, root, false).await?;
    // Not by its chat: a goal's rows name it only through the goal.
    sqlx::query(&format!(
        "{} INSERT OR REPLACE INTO sync_log (tbl, row_id, chat_id) SELECT tbl, row_id, chat_id FROM sync_log
          WHERE deleted = 0 AND ((tbl = 'goals' AND row_id IN (SELECT id FROM goals WHERE lead_chat_id IN t))
             OR (tbl = 'goal_items' AND row_id IN (SELECT i.id FROM goal_items i JOIN goals g ON g.id = i.goal_id WHERE g.lead_chat_id IN t))
             OR (tbl = 'goal_cards' AND row_id IN (SELECT c.id FROM goal_cards c JOIN goals g ON g.id = c.goal_id WHERE g.lead_chat_id IN t)))
          ORDER BY seq",
        crate::chat_lock::seal::MEMBERS
    ))
    .bind(root)
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT OR REPLACE INTO sync_log (tbl, row_id) VALUES (?1, ?2)").bind(UNLOCKED).bind(root).execute(tx).await?;
    Ok(())
}

/// Logs chat `root` and what hangs under it again; `own`: only what was written on this device. Answers how many rows.
async fn log_again(tx: &mut sqlx::SqliteConnection, root: &str, own: bool) -> AppResult<u64> {
    let done = sqlx::query(&format!(
        "{} INSERT OR REPLACE INTO sync_log (tbl, row_id, chat_id) SELECT tbl, row_id, chat_id FROM sync_log
          WHERE deleted = 0 AND (origin IS NULL OR NOT ?2) AND (chat_id IN t OR (tbl = 'memories' AND row_id IN (SELECT id FROM memories WHERE (scope = 'chat' AND scope_id IN t) OR origin_chat_id IN t)))",
        crate::chat_lock::seal::MEMBERS
    ))
    .bind(root)
    .bind(own)
    .execute(tx)
    .await?;
    Ok(done.rows_affected())
}

async fn head(db: &SqlitePool) -> AppResult<i64> {
    Ok(sqlx::query_scalar::<_, Option<i64>>("SELECT MAX(seq) FROM sync_log").fetch_one(db).await?.unwrap_or(0))
}

type Q<'a> = sqlx::query::Query<'a, sqlx::Sqlite, sqlx::sqlite::SqliteArguments<'a>>;

fn bind_json<'a>(q: Q<'a>, v: &Value) -> Q<'a> {
    match v {
        Value::Null => q.bind(Option::<String>::None),
        Value::Bool(b) => q.bind(*b as i64),
        Value::Number(n) => match n.as_i64() {
            Some(i) => q.bind(i),
            None => q.bind(n.as_f64()),
        },
        Value::String(s) => q.bind(s.clone()),
        other => q.bind(other.to_string()),
    }
}

/// The messages and boards of a pull, on disk beside the database until all of it is here: in memory, a first sync took two and
/// a half times the library. The file has no name (on a phone), so nothing of it is left however the sync ends.
struct Aside {
    file: std::fs::File,
    /// The lines that were taken back into memory.
    back: HashSet<usize>,
    /// Its boards, and whether each was deleted.
    boards: Vec<(String, bool)>,
}

impl Aside {
    /// None: there is no place for one, and it all stays in memory.
    async fn new(db: &SqlitePool) -> Option<Aside> {
        let at: String = sqlx::query_scalar("SELECT file FROM pragma_database_list WHERE name = 'main'").fetch_one(db).await.ok()?;
        let dir = std::path::Path::new(&at).parent().filter(|_| !at.is_empty()).map_or_else(std::env::temp_dir, |d| d.to_path_buf());
        let path = dir.join(format!("sync-pull-{}.tmp", crate::commands::new_id()));
        let mut open = std::fs::OpenOptions::new();
        open.read(true).write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
        let file = open.open(&path).ok()?;
        std::fs::remove_file(&path).ok()?;
        Some(Aside { file, back: HashSet::new(), boards: vec![] })
    }

    /// Takes the messages and boards out of `page`.
    fn put(&mut self, page: &mut Vec<Change>) -> AppResult<()> {
        use std::io::Write;
        let mut to = std::io::BufWriter::new(&self.file);
        for c in page.extract_if(.., |c| matches!(c.tbl.as_str(), "messages" | "boards")) {
            if c.tbl == "boards" {
                self.boards.push((c.id.clone(), c.deleted));
            }
            serde_json::to_writer(&mut to, &c)?;
            to.write_all(b"\n")?;
        }
        Ok(to.flush()?)
    }

    fn rows(&self) -> AppResult<impl Iterator<Item = (usize, AppResult<Change>)> + '_> {
        use std::io::{BufRead, Seek};
        (&self.file).rewind()?;
        Ok(std::io::BufReader::new(&self.file).lines().enumerate().map(|(i, l)| (i, l.map_err(AppError::from).and_then(|l| Ok(serde_json::from_str(&l)?)))))
    }

    /// Those that `bear` on something here come back into memory.
    fn take_back(&mut self, bear: impl Fn(&Change) -> bool) -> AppResult<Vec<Change>> {
        let mut out = vec![];
        let mut back = HashSet::new();
        for (i, c) in self.rows()? {
            let c = c?;
            if bear(&c) {
                back.insert(i);
                out.push(c);
            }
        }
        self.boards.retain(|(id, _)| !out.iter().any(|c| c.tbl == "boards" && &c.id == id));
        self.back = back;
        Ok(out)
    }

    /// The rest of table `tbl` in the order it came, some rows at a time.
    fn parts<'a>(&'a self, tbl: &'a str) -> AppResult<impl Iterator<Item = AppResult<Vec<Change>>> + 'a> {
        let mut rows = self.rows()?.filter(|(i, _)| !self.back.contains(i)).map(|(_, c)| c).filter(move |c| c.as_ref().map_or(true, |c| c.tbl == tbl));
        Ok(std::iter::from_fn(move || {
            let (mut part, mut weight) = (vec![], 0);
            while part.len() < PART && weight < PAGE_BYTES {
                match rows.next() {
                    None => break,
                    Some(Err(e)) => return Some(Err(e)),
                    Some(Ok(c)) => {
                        weight += c.row.iter().flat_map(|r| r.values()).filter_map(Value::as_str).map(str::len).sum::<usize>();
                        part.push(c);
                    }
                }
            }
            (!part.is_empty()).then_some(Ok(part))
        }))
    }
}

/// Write changes as they are, in one transaction, logged as made by `origin`
/// (None: by this device, so they are pushed like its own). Returns how many
/// rows changed. Unknown tables and columns (a peer on another version) are
/// skipped.
pub async fn apply(db: &SqlitePool, changes: &[Change], origin: Option<&str>) -> AppResult<usize> {
    apply_since(db, changes, None, origin, None, &mut Default::default()).await
}

/// `apply`, refused whole when a board it would write was changed here after `seen` (the log's head
/// when the write was decided on): drawing done while a sync was running is not written over. On the phone any other row changed
/// here since is left as it is, and goes to the computer next. `aside`: more of what was pulled. `missed`: each locked chat it
/// passed changes over for, and the first one's `seq`.
async fn apply_since(db: &SqlitePool, changes: &[Change], aside: Option<&Aside>, origin: Option<&str>, seen: Option<i64>, missed: &mut HashMap<String, i64>) -> AppResult<usize> {
    let mut sorted: Vec<&Change> = changes.iter().filter(|c| TABLES.contains(&c.tbl.as_str())).collect();
    in_order(&mut sorted);
    // Each with the chat here whose lock it is under.
    let mut shut = HashMap::new();
    // Those the computer itself says are archived: a goal or an agent of it wrote there.
    let archived = |c: &&Change| origin == Some(COMPUTER) && c.tbl == "chats" && c.row.as_ref().and_then(|r| r.get("archived_at")).is_some_and(|a| !a.is_null());
    let away: HashSet<&str> = changes.iter().filter(archived).map(|c| c.id.as_str()).collect();
    let mut n = 0;
    let size = if seen.is_some() && origin == Some(COMPUTER) { PART } else { sorted.len().max(1) };
    let place = |tbl: &str| TABLES.iter().position(|t| *t == tbl);
    let mut rest = &sorted[..];
    // What is aside goes in right after the others of its table, for what hangs on it.
    for tbl in if aside.is_some() { &["messages", "boards", ""][..] } else { &[""] } {
        let (now, later) = rest.split_at(rest.partition_point(|c| tbl.is_empty() || place(&c.tbl) <= place(tbl)));
        rest = later;
        for part in now.chunks(size) {
            n += apply_part(db, part, &away, origin, seen, missed, &mut shut).await?;
            tokio::time::sleep(PAUSE).await;
        }
        let Some(aside) = aside.filter(|_| !tbl.is_empty()) else { continue };
        for part in aside.parts(tbl)? {
            n += apply_part(db, &part?.iter().collect::<Vec<_>>(), &away, origin, seen, missed, &mut shut).await?;
            tokio::time::sleep(PAUSE).await;
        }
    }
    Ok(n)
}

/// Some of the rows, in one transaction. `away`: the chats a message in them doesn't bring back.
async fn apply_part(db: &SqlitePool, part: &[&Change], away: &HashSet<&str>, origin: Option<&str>, seen: Option<i64>, missed: &mut HashMap<String, i64>, shut: &mut HashMap<String, String>) -> AppResult<usize> {
    let mut info: HashMap<String, (Vec<(String, i64, bool)>, Vec<(String, String)>)> = HashMap::new();
    for t in TABLES {
        let fks: Vec<(String, String)> =
            sqlx::query_as("SELECT \"from\", \"table\" FROM pragma_foreign_key_list(?1)").bind(*t).fetch_all(db).await?;
        info.insert(t.to_string(), (columns(db, t).await?, fks));
    }
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    shut.extend(under_lock(&mut *tx).await?.into_iter().map(|c| (c.clone(), c)));
    let hidden = locked_chats(&mut *tx).await?;
    // The triggers read this; inside our write transaction no other writer sees it.
    sqlx::query("UPDATE sync_meta SET origin = ?1 WHERE id = 1").bind(origin).execute(&mut *tx).await?;
    if let Some(seen) = seen {
        for c in part.iter().filter(|c| c.tbl == "boards" && !c.deleted) {
            let drawn: Option<i64> = sqlx::query_scalar("SELECT 1 FROM sync_log WHERE tbl = 'boards' AND row_id = ?1 AND seq > ?2 AND origin IS NOT ?3")
                .bind(c.id.as_str())
                .bind(seen)
                .bind(origin)
                .fetch_optional(&mut *tx)
                .await?;
            if drawn.is_some() {
                return Err(AppError::Other("a board was drawn on while syncing; it is taken in at the next sync".into()));
            }
        }
    }
    let newer: HashSet<(String, String)> = match seen.filter(|_| origin == Some(COMPUTER)) {
        Some(seen) => sqlx::query_as("SELECT tbl, row_id FROM sync_log WHERE seq > ?1 AND origin IS NOT ?2").bind(seen).bind(origin).fetch_all(&mut *tx).await?.into_iter().collect(),
        None => HashSet::new(),
    };
    let mut n = 0;
    let (mut gone, mut files) = (Vec::new(), Vec::new());
    // Chats another device's user wrote in, and when.
    let mut written: HashMap<String, i64> = HashMap::new();
    let touched: HashSet<&str> = part.iter().copied().filter(|c| !c.deleted && matches!(c.tbl.as_str(), "chats" | "messages")).filter_map(chat_of).collect();
    for &c in part {
        let (cols, fks) = &info[&c.tbl];
        let pk = pk_cols(cols);
        let parts: Vec<&str> = c.id.split('|').collect();
        if parts.len() != pk.len() {
            continue;
        }
        let tbl = &c.tbl;
        // A locked chat is changed and deleted on its own device alone.
        if !shut.is_empty() || !hidden.is_empty() {
            let mine: Option<(Option<String>, Option<String>)> = match tbl.as_str() {
                "memories" => sqlx::query_as("SELECT scope_id, origin_chat_id FROM memories WHERE id = ?1").bind(c.id.as_str()).fetch_optional(&mut *tx).await?,
                _ => None,
            };
            let mine: Vec<String> = mine.into_iter().flat_map(|(a, b)| [a, b]).flatten().collect();
            let under = mine.iter().map(String::as_str).chain(chats_in(tbl, &c.id, c.chat_id.as_deref(), c.row.as_ref())).find_map(|k| shut.get(k)).cloned().or_else(|| chat_of(c).filter(|k| hidden.contains(*k)).map(str::to_string));
            if let Some(lock) = under {
                if tbl == "chats" {
                    shut.insert(c.id.clone(), lock.clone()); // a branch of it: its messages stay out too
                }
                let first = missed.entry(lock).or_insert(c.seq);
                *first = c.seq.min(*first);
                continue;
            }
        }
        let row = match (&c.row, c.deleted) {
            (Some(r), false) => r,
            _ => {
                if tbl == "chats" {
                    files.extend(crate::commands::attachments::files_of(&mut tx, "id", &c.id).await?);
                }
                let sql = format!("DELETE FROM {tbl} WHERE {}", pk_where(&pk));
                let mut q = sqlx::query(&sql);
                for p in &parts {
                    q = q.bind(*p);
                }
                let there = q.execute(&mut *tx).await?.rows_affected() as usize;
                n += there;
                if tbl == "chats" {
                    if there > 0 {
                        gone.push(c.id.clone());
                    }
                    // Plans and a chat's own memories go with it (same rule as the chat).
                    for sql in ["DELETE FROM plans WHERE chat_id = ?1", "DELETE FROM memories WHERE scope = 'chat' AND scope_id = ?1"] {
                        n += sqlx::query(sql).bind(c.id.as_str()).execute(&mut *tx).await?.rows_affected() as usize;
                    }
                }
                continue;
            }
        };
        if newer.contains(&(c.tbl.clone(), c.id.clone())) {
            continue;
        }
        // A plan, pin or chat memory whose chat is not here (deleted) stays out.
        let owner = match tbl.as_str() {
            "plans" => row.get("chat_id").and_then(Value::as_str),
            "memories" if row.get("scope").and_then(Value::as_str) == Some("chat") => row.get("scope_id").and_then(Value::as_str),
            "pins" if row.get("kind").and_then(Value::as_str) == Some("chat") => row.get("id").and_then(Value::as_str),
            _ => None,
        };
        if let Some(o) = owner {
            if sqlx::query_scalar::<_, i64>("SELECT 1 FROM chats WHERE id = ?1").bind(o).fetch_optional(&mut *tx).await?.is_none() {
                continue;
            }
        }
        let sql = format!("SELECT 1 FROM {tbl} WHERE {}", pk_where(&pk));
        let mut q = sqlx::query_scalar::<_, i64>(&sql);
        for p in &parts {
            q = q.bind(*p);
        }
        let existing = q.fetch_optional(&mut *tx).await?.is_some();
        let mut names: Vec<&str> = Vec::new();
        let mut vals: Vec<Value> = Vec::new();
        let mut skip = false;
        for (name, _, notnull) in cols {
            let Some(v) = row.get(name) else { continue };
            // An app from before a side answer kept its zone's id sends none for a zone it lacks: ours stays.
            if tbl == "messages" && name == "zone_id" && v.is_null() && existing {
                continue;
            }
            if let Some((_, rt)) = fks.iter().find(|f| &f.0 == name) {
                let synced = TABLES.contains(&rt.as_str());
                let present = match v {
                    Value::String(s) => sqlx::query_scalar::<_, i64>(&format!("SELECT 1 FROM {rt} WHERE id = ?1"))
                        .bind(s)
                        .fetch_optional(&mut *tx)
                        .await?
                        .is_some(),
                    _ => false,
                };
                if !present && !(v.is_null() && synced) {
                    if *notnull {
                        skip = true; // e.g. a message whose chat is gone here
                        break;
                    }
                    // A zone or project this device lacks: keep its own link.
                    if existing {
                        continue;
                    }
                    names.push(name);
                    vals.push(Value::Null);
                    continue;
                }
            }
            names.push(name);
            vals.push(v.clone());
        }
        if skip || names.is_empty() {
            continue;
        }
        let mut set: Vec<String> = names
            .iter()
            .filter(|c| !pk.iter().any(|p| p == *c) && !(tbl == "boards" && **c == "drawn_at"))
            .map(|c| format!("\"{c}\" = excluded.\"{c}\""))
            .collect();
        if tbl == "boards" {
            // Nothing new on it: it keeps its place here. Left out by an older app, `excluded.drawn_at` is NULL: `updated_at`.
            set.push("drawn_at = CASE WHEN boards.items = excluded.items AND boards.pages = excluded.pages THEN COALESCE(boards.drawn_at, boards.updated_at) ELSE excluded.drawn_at END".into());
        }
        let conflict = if set.is_empty() { "DO NOTHING".to_string() } else { format!("DO UPDATE SET {}", set.join(", ")) };
        let sql = format!(
            "INSERT INTO {tbl} ({}) VALUES ({}) ON CONFLICT({}) {conflict}",
            names.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(", "),
            (1..=names.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", "),
            pk.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(", "),
        );
        // A board's pictures go beside it here, as they do on every save.
        let mut found = vec![];
        if tbl == "boards" {
            if let Some(Value::String(items)) = names.iter().position(|c| *c == "items").and_then(|i| vals.get_mut(i)) {
                if existing && row.get("item_kinds").is_none() {
                    // From an app before chat cards: it dropped the ones it couldn't draw, which stay.
                    let had: Option<String> = sqlx::query_scalar("SELECT items FROM boards WHERE id = ?1").bind(c.id.as_str()).fetch_optional(&mut *tx).await?;
                    if let Some(had) = had { *items = crate::commands::boards::keep_unknown(&had, std::mem::take(items), &Value::Null); }
                }
                let (stored, f) = crate::commands::boards::shelve_text(std::mem::take(items));
                (*items, found) = (stored, f);
            }
        }
        // Moved to another time there: it reminds here again, as one moved here does.
        if tbl == "reminders" {
            sqlx::query("DELETE FROM reminders_fired WHERE reminder_id = ?1 AND EXISTS (SELECT 1 FROM reminders WHERE id = ?1 AND due_at IS NOT ?2)")
                .bind(c.id.as_str())
                .bind(row.get("due_at").and_then(Value::as_i64))
                .execute(&mut *tx)
                .await?;
        }
        let mut q = sqlx::query(&sql);
        for v in &vals {
            q = bind_json(q, v);
        }
        n += q.execute(&mut *tx).await?.rows_affected() as usize;
        if let ("messages", false, Some("user"), Some(chat), Some(at)) = (tbl.as_str(), existing, row.get("role").and_then(Value::as_str), row.get("chat_id").and_then(Value::as_str), row.get("created_at").and_then(Value::as_i64)) {
            let last = written.entry(chat.to_string()).or_insert(at);
            *last = at.max(*last);
        }
        // 0, from an app before this one: a mark for one message, which may be over here.
        if tbl == "chats" && row.get("asks_first").and_then(Value::as_i64) == Some(1) {
            crate::triggers::restart::mark(&mut *tx, &c.id, true).await?;
        }
        if tbl == "boards" {
            let stored = names.iter().position(|c| *c == "items").and_then(|i| vals[i].as_str()).unwrap_or("");
            if let Err(e) = crate::commands::boards::keep_pictures(&mut tx, &c.id, stored, &found).await {
                tracing::warn!("sync: board {}: {e}", c.id);
            }
        }
    }
    sqlx::query("UPDATE sync_meta SET origin = NULL WHERE id = 1").execute(&mut *tx).await?;
    // Renamed on one side and written in on the other, the row that won is older than the newest message. Logged as this
    // device's own change: the other side gets it too, and a rename here that is still to be sent stays ours to send.
    for chat in touched {
        sqlx::query("UPDATE chats SET updated_at = m.at FROM (SELECT MAX(created_at) AS at FROM messages WHERE chat_id = ?1) AS m WHERE id = ?1 AND m.at > updated_at")
            .bind(chat)
            .execute(&mut *tx)
            .await?;
    }
    // A message brings an archived chat back, also when it was written on a device that doesn't know it is archived.
    for (chat, at) in written.iter().filter(|(c, _)| !away.contains(c.as_str())) {
        crate::archive::posted_at(&mut *tx, chat, origin != Some(COMPUTER), *at).await?;
    }
    tx.commit().await?;
    crate::commands::attachments::remove_unused(db, files, &gone).await;
    for id in &gone {
        crate::commands::chats::after_delete(db, id).await;
    }
    Ok(n)
}

/// The computer's side of a push: leave out the rows it changed itself after
/// the phone's pull (`since`), by the normal rules: a delete wins, otherwise the
/// later `updated_at` wins (the phone's stamp corrected by `skew_ms`, computer
/// minus phone), and a tie, or a row with no `updated_at`, stays the computer's.
/// The phone drops its copy and takes the computer's at its next pull.
/// A chat with a later half on each side is put together here ([`computers_halves`]).
/// A chat from an app without `edited_at` is held to it as well: that phone saw a rename here as no change at all.
pub async fn drop_stale(db: &SqlitePool, changes: Vec<Change>, since: i64, origin: &str, skew_ms: i64) -> AppResult<Vec<Change>> {
    let gone: HashSet<String> = sqlx::query_scalar(
        "SELECT row_id FROM sync_log WHERE tbl = 'chats' AND deleted = 1 AND seq > ?1 AND origin IS NOT ?2",
    )
    .bind(since)
    .bind(origin)
    .fetch_all(db)
    .await?
    .into_iter()
    .collect();
    let mut cols = HashMap::new();
    let mut out = Vec::new();
    for c in changes {
        if c.deleted {
            out.push(c);
            continue;
        }
        if chat_of(&c).is_some_and(|k| gone.contains(k)) {
            continue;
        }
        let ours: Option<bool> = sqlx::query_scalar("SELECT deleted FROM sync_log WHERE tbl = ?1 AND row_id = ?2 AND seq > ?3 AND origin IS NOT ?4")
            .bind(&c.tbl)
            .bind(&c.id)
            .bind(since)
            .bind(origin)
            .fetch_optional(db)
            .await?;
        if c.tbl == "chats" && ours != Some(true) {
            let mine = row_json(db, "chats", &columns(db, "chats").await?, &c.id).await?.filter(|m| m.get("lock_kind").is_none_or(Value::is_null));
            if let (Some(mine), Some(theirs)) = (mine, c.row.as_ref()) {
                match computers_halves(&mine, theirs, skew_ms) {
                    None => {}
                    Some((false, false)) => {
                        out.push(c);
                        continue;
                    }
                    // Logged as this computer's: the phone gets it at its next pull.
                    Some(which) => {
                        let row = join_chat(&mine, theirs, which);
                        apply(db, &[Change { row: Some(row), ..c }], None).await?;
                        continue;
                    }
                }
            }
        }
        let keep = match ours {
            None if c.tbl == "chats" && c.row.as_ref().is_some_and(|r| !r.contains_key("edited_at")) => {
                let edited: Option<i64> = sqlx::query_scalar("SELECT edited_at FROM chats WHERE id = ?1").bind(&c.id).fetch_optional(db).await?.flatten();
                let keep = edited.is_none_or(|e| updated(&c).is_some_and(|p| p + skew_ms > e));
                if !keep {
                    if c.row.as_ref().and_then(|r| r.get("asks_first")).and_then(Value::as_i64) == Some(1) {
                        crate::triggers::restart::mark(db, &c.id, true).await?;
                    }
                    // Its pull is past the rename already: logged again, so the next one brings it.
                    sqlx::query("UPDATE chats SET edited_at = edited_at WHERE id = ?1").bind(&c.id).execute(db).await?;
                }
                keep
            }
            None => true,
            Some(true) => false,
            Some(false) => {
                if !cols.contains_key(&c.tbl) {
                    cols.insert(c.tbl.clone(), columns(db, &c.tbl).await?);
                }
                let mine = row_json(db, &c.tbl, &cols[&c.tbl], &c.id).await?;
                let mine = mine.and_then(|r| stamp(&r));
                matches!((updated(&c), mine), (Some(p), Some(m)) if p + skew_ms > m)
            }
        };
        if keep {
            out.push(c);
        }
    }
    Ok(out)
}

/// A push from a phone: `drop_stale` (when it says where its pull ended), then `apply`.
pub async fn apply_push(db: &SqlitePool, changes: Vec<Change>, origin: &str, since: Option<i64>, skew_ms: i64) -> AppResult<usize> {
    // A phone never edits a goal, its plan or a template: only card answers come back.
    let (cards, changes): (Vec<Change>, Vec<Change>) = changes.into_iter().partition(|c| c.tbl == "goal_cards");
    let seen = head(db).await?;
    let changes = changes.into_iter().filter(|c| c.tbl != "goals" && c.tbl != "goal_items" && c.tbl != "goal_templates").collect();
    let mut changes = match since {
        // Boards first: `drop_stale` would drop an older-stamped one, strokes and all.
        Some(s) => drop_stale(db, copy_clashing_boards(db, changes, s, origin).await?, s, origin, skew_ms).await?,
        None => changes,
    };
    changes.extend(merge_cards(db, cards, skew_ms).await?);
    apply_since(db, &changes, None, Some(origin), Some(seen), &mut Default::default()).await
}

/// The origin of a copy that follows the phone's board until someone here changes it.
const FOLLOWS: &str = "follows";

/// A board drawn on here since the phone's pull is not written over by the phone's: that one is
/// kept beside it (logged as this computer's, so the phone gets it too), whichever stroke is later. So is one the phone drew
/// on without having this one, which is too big to send.
async fn copy_clashing_boards(db: &SqlitePool, changes: Vec<Change>, since: i64, origin: &str) -> AppResult<Vec<Change>> {
    let cols = columns(db, "boards").await?;
    let mut out = Vec::new();
    for c in changes {
        let (true, false, Some(theirs)) = (c.tbl == "boards", c.deleted, c.row.as_ref()) else {
            out.push(c);
            continue;
        };
        let changed: Option<i64> = sqlx::query_scalar("SELECT 1 FROM sync_log WHERE tbl = 'boards' AND row_id = ?1 AND seq > ?2 AND origin IS NOT ?3 AND deleted = 0")
            .bind(&c.id)
            .bind(since)
            .bind(origin)
            .fetch_optional(db)
            .await?;
        let big = unsent(db, &c.id, origin).await?;
        // A friend's board joined here is its host's: written over here, the next change there would take the phone's away.
        let hosted = crate::remote::joined::get(db, &c.id).await.is_some_and(|j| !j.ended);
        let mine = if changed.is_some() || big || hosted { row_json(db, "boards", &cols, &c.id).await? } else { None };
        if mine.is_none_or(|m| board_body(&m) == board_body(theirs)) {
            out.push(c);
            continue;
        }
        if big {
            // The phone goes on drawing on its old one: one copy follows it, not a new one at every sync.
            let one = copy_id(&c.id, origin, "big");
            let last: Option<Option<String>> = sqlx::query_scalar("SELECT origin FROM sync_log WHERE tbl = 'boards' AND row_id = ?1").bind(&one).fetch_optional(db).await?;
            if last.is_none_or(|o| o.as_deref() == Some(FOLLOWS)) {
                apply(db, &[copy_of(theirs.clone(), one, "from phone")], Some(FOLLOWS)).await?;
                continue;
            }
        }
        let new = copy_id(&c.id, origin, &updated(&c).unwrap_or(0).to_string());
        if !exists(db, "boards", &new).await? {
            apply(db, &[copy_of(theirs.clone(), new, "from phone")], None).await?;
        }
        if hosted {
            sqlx::query("UPDATE boards SET updated_at = updated_at WHERE id = ?1").bind(&c.id).execute(db).await?; // logged again: the phone gets the host's back
        }
    }
    Ok(out)
}

/// What of a board a hand can change.
fn board_body(row: &serde_json::Map<String, Value>) -> Vec<Option<&Value>> {
    ["title", "items", "pages", "paper", "paper_color", "touch", "pressure"].iter().map(|k| row.get(*k)).collect()
}

/// A board's row as a new board of its own, its title saying where it came from.
fn copy_of(mut row: serde_json::Map<String, Value>, id: String, from: &str) -> Change {
    let title = row.get("title").and_then(Value::as_str).unwrap_or("Board").to_string();
    row.insert("id".into(), json!(id));
    row.insert("title".into(), json!(format!("{title} ({from})")));
    row.insert("updated_at".into(), json!(crate::commands::now_ts()));
    row.insert("drawn_at".into(), Value::Null);
    Change { seq: 0, tbl: "boards".into(), id, chat_id: None, deleted: false, row: Some(row) }
}

/// Split into pushes of about `max` bytes; a row bigger than that goes alone.
fn batches(out: &[Change], max: usize) -> Vec<Vec<Change>> {
    let mut all: Vec<Vec<Change>> = Vec::new();
    let mut size = 0;
    for c in out {
        let n = serde_json::to_string(c).map(|s| s.len()).unwrap_or(0);
        if all.last().is_none() || size + n > max {
            all.push(Vec::new());
            size = 0;
        }
        all.last_mut().unwrap().push(c.clone());
        size += n;
    }
    all
}

fn updated(c: &Change) -> Option<i64> {
    stamp(c.row.as_ref()?)
}

/// When a row last changed: a chat's rename or setting stamps `edited_at` and leaves `updated_at`.
fn stamp(row: &Map<String, Value>) -> Option<i64> {
    let at = row.get("updated_at")?.as_i64()?;
    Some(row.get("edited_at").and_then(Value::as_i64).map_or(at, |e| e.max(at)))
}

/// What a chat's `edited_at` speaks for. The rest of its row goes by `updated_at`.
const CHAT_EDITS: [&str; 14] = [
    "title", "zone_id", "project_id", "project_context_enabled", "knowledge_enabled", "perspective_mode", "zone_layout", "smart_routing", "plan_mode",
    "plan_entry", "spend_limit", "rolling_context_tokens", "edited_at", "archived_at",
];

/// Whether the computer's name and settings of a chat are the later ones, and whether the rest of its row is (`skew_ms`: its
/// clock minus the phone's; a tie goes to the computer). A half no one changed goes with the other. None when neither
/// did, or a side is an app from before `edited_at`: then the later row wins whole.
fn computers_halves(computer: &Map<String, Value>, phone: &Map<String, Value>, skew_ms: i64) -> Option<(bool, bool)> {
    if !computer.contains_key("edited_at") || !phone.contains_key("edited_at") {
        return None;
    }
    let later = |k: &str| match (computer.get(k).and_then(Value::as_i64), phone.get(k).and_then(Value::as_i64)) {
        (c, p) if c == p => None,
        (Some(c), Some(p)) => Some(c - skew_ms >= p),
        (c, _) => Some(c.is_some()),
    };
    match (later("edited_at"), later("updated_at")) {
        (None, None) => None,
        (edits, rest) => Some((edits.or(rest)?, rest.or(edits)?)),
    }
}

/// A chat's row put together from both sides' ([`computers_halves`]).
fn join_chat(computer: &Map<String, Value>, phone: &Map<String, Value>, (edits, rest): (bool, bool)) -> Map<String, Value> {
    let side = |computers: bool| if computers { computer } else { phone };
    let mut row = side(rest).clone();
    row.extend(CHAT_EDITS.iter().filter_map(|k| Some((k.to_string(), side(edits).get(*k)?.clone()))));
    if [computer, phone].iter().any(|r| r.get("asks_first").and_then(Value::as_i64) == Some(1)) {
        row.insert("asks_first".into(), json!(1));
    }
    row
}

/// The goal a change belongs to, for the "goals-changed" event.
pub fn goal_of(c: &Change) -> Option<String> {
    match c.tbl.as_str() {
        "goals" => Some(c.id.clone()),
        "goal_items" | "goal_cards" => c.row.as_ref()?.get("goal_id")?.as_str().map(str::to_string),
        _ => None,
    }
}

fn answered(c: &Change) -> Option<i64> {
    c.row.as_ref()?.get("answered_at")?.as_i64()
}

/// The columns a phone may change on a goal card: the user's answer. Nothing else of a goal comes back.
const ANSWER: [&str; 5] = ["rating", "ticked", "comment", "answered_at", "fed_back_at"];

/// A phone's card answers, ready to apply: only cards that exist here and that the phone answered, and only the answer
/// columns (the rest of the row stays the computer's). A card answered here after the phone's pull wins
/// when its answer is not older (the phone's stamp corrected by `skew_ms`, computer minus phone); a tie stays the computer's,
/// and so does the same answer sent again.
/// The answer is stored as `answer_card` does, with `fed_back_at` cleared so the next check-in carries it to the lead.
pub async fn merge_cards(db: &SqlitePool, cards: Vec<Change>, skew_ms: i64) -> AppResult<Vec<Change>> {
    let cols = columns(db, "goal_cards").await?;
    let mut out = Vec::new();
    for c in cards {
        let (Some(theirs), false) = (answered(&c), c.deleted) else { continue };
        let Some(mut row) = row_json(db, "goal_cards", &cols, &c.id).await? else { continue };
        let phone = c.row.as_ref().unwrap();
        // The same answer, not only the same time: by a clock that is behind, a later one can carry the time of the one here.
        let again = ["rating", "ticked", "comment", "answered_at"].iter().all(|k| row.get(*k) == phone.get(*k));
        if again || row.get("answered_at").and_then(Value::as_i64).is_some_and(|mine| mine >= theirs + skew_ms) {
            continue;
        }
        for k in ANSWER {
            row.insert(k.into(), phone.get(k).cloned().unwrap_or(Value::Null));
        }
        row.insert("fed_back_at".into(), Value::Null);
        out.push(Change { row: Some(row), ..c });
    }
    Ok(out)
}

fn chat_of(c: &Change) -> Option<&str> {
    if c.tbl == "chats" { Some(&c.id) } else { c.chat_id.as_deref() }
}

/// [`computers_halves`] of a chat changed on both sides.
fn halves(remote: &Change, local: &Change, skew_ms: i64) -> Option<(bool, bool)> {
    if remote.tbl != "chats" {
        return None;
    }
    computers_halves(remote.row.as_ref()?, local.row.as_ref()?, skew_ms)
}

/// The chats where each side has the later half, put together.
fn joined(remote: &[Change], local: &[Change], skew_ms: i64) -> Vec<Change> {
    let mine: HashMap<&str, &Change> = local.iter().filter(|c| c.tbl == "chats").map(|c| (c.id.as_str(), c)).collect();
    remote
        .iter()
        .filter(|r| r.tbl == "chats")
        .filter_map(|r| {
            let l = mine.get(r.id.as_str())?;
            let which = halves(r, l, skew_ms).filter(|(edits, rest)| edits != rest)?;
            Some(Change { row: Some(join_chat(r.row.as_ref()?, l.row.as_ref()?, which)), ..r.clone() })
        })
        .collect()
}

/// Which of the computer's changes the phone takes, given its own unsynced
/// ones; and the chats whose messages changed on both sides. `skew_ms` is the
/// computer's clock minus the phone's.
pub fn resolve(remote: Vec<Change>, local: &[Change], skew_ms: i64) -> (Vec<Change>, Vec<String>) {
    let mine: HashMap<(&str, &str), &Change> = local.iter().map(|c| ((c.tbl.as_str(), c.id.as_str()), c)).collect();
    let deleted_here: HashSet<&str> = local.iter().filter(|c| c.deleted && c.tbl == "chats").map(|c| c.id.as_str()).collect();
    let deleted_there: HashSet<String> = remote.iter().filter(|c| c.deleted && c.tbl == "chats").map(|c| c.id.clone()).collect();
    let msg_chats = |cs: &[Change]| -> HashSet<String> {
        cs.iter().filter(|c| c.tbl == "messages").filter_map(|c| c.chat_id.clone()).collect()
    };
    let mut both: Vec<String> = msg_chats(&remote)
        .intersection(&msg_chats(local))
        .filter(|c| !deleted_here.contains(c.as_str()) && !deleted_there.contains(*c))
        .cloned()
        .collect();
    both.sort();
    let take = remote
        .into_iter()
        .filter(|r| {
            if r.deleted {
                return true; // a delete wins
            }
            if chat_of(r).is_some_and(|c| deleted_here.contains(c)) {
                return false; // deleted here: do not bring it back
            }
            if r.tbl == "messages" && r.chat_id.as_ref().is_some_and(|c| both.contains(c)) {
                return false; // taken whole when the branch is made
            }
            match mine.get(&(r.tbl.as_str(), r.id.as_str())) {
                Some(l) if l.deleted => false,
                // A card answered on the phone and not yet synced: the later answer wins, and a card without one never overwrites it.
                Some(l) if r.tbl == "goal_cards" => match (answered(r), answered(l)) {
                    (_, None) => true,
                    (None, Some(_)) => false,
                    (Some(ra), Some(la)) => ra - skew_ms > la,
                },
                Some(l) => match (halves(r, l, skew_ms), updated(r), updated(l)) {
                    (Some((edits, rest)), ..) => edits && rest, // one of each is put together by `joined`
                    (None, Some(ru), Some(lu)) => ru - skew_ms >= lu,
                    _ => true,
                },
                None => true,
            }
        })
        .collect();
    (take, both)
}

/// Boards changed on both sides to different content (a change the same on both is no clash).
fn board_clashes(remote: &[Change], local: &[Change]) -> Vec<String> {
    let body = |c: &Change| c.row.as_ref().map(|r| board_body(r).into_iter().map(|v| v.cloned()).collect::<Vec<_>>());
    let mut v: Vec<String> = remote
        .iter()
        .filter(|r| r.tbl == "boards" && !r.deleted)
        .filter(|r| local.iter().any(|l| l.tbl == "boards" && l.id == r.id && !l.deleted && body(l) != body(r)))
        .map(|r| r.id.clone())
        .collect();
    v.sort();
    v
}

/// A copy's id from what it copies, this phone and the version it clashed with, so a sync that
/// failed after making the copy and is retried finds the copy there instead of making a second.
fn copy_id(original: &str, me: &str, version: &str) -> String {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(format!("{original}|{me}|{version}"));
    let hex: String = h.iter().take(16).map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

async fn exists(db: &SqlitePool, tbl: &str, id: &str) -> AppResult<bool> {
    Ok(sqlx::query_scalar::<_, i64>(&format!("SELECT 1 FROM {tbl} WHERE id = ?1")).bind(id).fetch_optional(db).await?.is_some())
}

/// The phone's version of a clashing board becomes a copy (logged as ours, so it is pushed).
/// `version` is the computer's `updated_at` it clashed with.
async fn board_copy(db: &SqlitePool, id: &str, me: &str, version: &str) -> AppResult<()> {
    let cols = columns(db, "boards").await?;
    let Some(row) = row_json(db, "boards", &cols, id).await? else { return Ok(()) };
    // By this device's version too: drawn on since a pass that failed, it is copied again, not taken as kept.
    let mine = row.get("updated_at").and_then(Value::as_i64).unwrap_or(0);
    let new = copy_id(id, me, &format!("{version}:{mine}"));
    if exists(db, "boards", &new).await? {
        return Ok(()); // made by a pass that failed later
    }
    apply(db, &[copy_of(row, new, "this phone")], None).await?;
    Ok(())
}

/// The computer, as the phone sees it. `Db` stands in for it in tests.
pub enum Peer {
    Http { base: String, token: String, http: reqwest::Client },
    #[cfg(test)]
    Db(SqlitePool),
}

impl Peer {
    /// `all`: with what this phone sent itself.
    async fn pull(&self, since: i64, me: &str, chat: Option<&str>, all: bool) -> AppResult<Page> {
        let exclude = if all { "" } else { me };
        match self {
            Peer::Http { base, token, http } => {
                let mut req = http.get(format!("{base}/api/sync/changes")).timeout(WAIT).bearer_auth(token);
                req = match chat {
                    Some(c) => req.query(&[("chat", c)]),
                    None => req.query(&[("since", since.to_string()), ("exclude", exclude.into()), ("limit", PAGE.to_string()), ("phone", me.into())]),
                };
                let res = crate::error::no_web_page(req.send().await?, "Your computer").await?;
                if !res.status().is_success() {
                    return Err(AppError::Other(format!("the computer answered {}", res.status())));
                }
                Ok(res.json().await?)
            }
            #[cfg(test)]
            Peer::Db(db) => match chat {
                Some(c) => Ok(Page { changes: chat_rows(db, c).await?, next: 0, more: false, now: crate::commands::now_ts(), schema: schema(), mark: None, too_big: vec![] }),
                None => page_for(db, since, Some(exclude), PAGE, Some(me)).await,
            },
        }
    }

    /// The computer's [`marks`].
    async fn marks(&self) -> AppResult<Vec<Change>> {
        match self {
            Peer::Http { base, token, http } => {
                let res = http.get(format!("{base}/api/sync/changes")).query(&[("marks", "1")]).timeout(WAIT).bearer_auth(token).send().await?;
                let res = crate::error::no_web_page(res, "Your computer").await?;
                if !res.status().is_success() {
                    return Err(AppError::Other(format!("the computer answered {}", res.status())));
                }
                Ok(res.json::<Page>().await?.changes)
            }
            #[cfg(test)]
            Peer::Db(db) => Ok(marks(db).await?.changes),
        }
    }

    /// `mark`: with the last of a sync's, what [`set_mark`] keeps.
    async fn push(&self, me: &str, changes: &[Change], since: i64, skew_ms: i64, mark: Option<&str>) -> AppResult<()> {
        match self {
            Peer::Http { base, token, http } => {
                let res = http
                    .post(format!("{base}/api/sync/apply"))
                    .timeout(WAIT)
                    .bearer_auth(token)
                    .json(&json!({ "origin": me, "changes": changes, "since": since, "skewMs": skew_ms, "mark": mark }))
                    .send()
                    .await?;
                // Taken for the computer's yes, what this phone changed was never sent again.
                let res = crate::error::no_web_page(res, "Your computer").await?;
                if !res.status().is_success() {
                    return Err(AppError::Other(format!("the computer refused the changes ({})", res.status())));
                }
                Ok(())
            }
            #[cfg(test)]
            Peer::Db(db) => {
                apply_push(db, changes.to_vec(), me, Some(since), skew_ms).await?;
                match mark {
                    Some(m) => set_mark(db, me, m).await,
                    None => Ok(()),
                }
            }
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SyncState {
    /// This phone's id on the computer these two count for: paired again, or with another one, it starts over.
    pub peer: Option<String>,
    pub remote_seq: i64,
    pub local_seq: i64,
    pub last_ok: Option<i64>,
    pub last_attempt: Option<i64>,
    pub last_error: Option<String>,
    pub pulled: usize,
    pub pushed: usize,
    pub branched: usize,
    /// This phone's and the computer's [`schema`] at the last sync: after an update of either, both send their [`marks`] again.
    pub schemas: (i64, i64),
    /// Chats locked on this phone that the computer has changed since, and the `seq` of the first change passed over: they
    /// are asked for again once the lock is gone. None: a phone from before 0.23.13, which kept no count.
    pub missed: Option<HashMap<String, i64>>,
    /// What this phone left on the computer at the end of the last sync ([`set_mark`]).
    pub mark: Option<String>,
    /// The computer's data went back to an earlier copy, and what it lost is still to be looked for. How far this phone's
    /// own changes had been sent by then.
    pub went_back: Option<i64>,
    /// What only this phone has since then, as "table|id" (a chat with its messages). It stays out of the sync.
    pub held: BTreeSet<String>,
    /// The user has not said yet whether to give it back.
    pub ask: bool,
    /// They said yes.
    pub give: bool,
    /// The computer's boards that are too big to send.
    pub too_big: Vec<String>,
    /// Boards the last pull wrote or deleted here, so open windows reload them.
    #[serde(skip)]
    pub boards: Vec<(String, bool)>,
    /// Goals the last pull wrote here (their ids), so open goal pages reload.
    #[serde(skip)]
    pub goals: Vec<String>,
}

impl SyncState {
    fn start_over(&mut self) {
        *self = SyncState { last_attempt: self.last_attempt, ..Default::default() };
    }

    /// Start over with a computer that went back: what was held back before still is.
    fn went_back(&mut self) {
        let sent = self.went_back.unwrap_or(0).max(self.local_seq);
        *self = SyncState { last_attempt: self.last_attempt, went_back: Some(sent), held: std::mem::take(&mut self.held), ask: self.ask || self.give, ..Default::default() };
    }

    fn holds(&self, c: &Change) -> bool {
        !self.held.is_empty() && (self.held.contains(&key(c)) || hangs(c).iter().any(|chat| self.held.contains(&format!("chats|{chat}"))))
    }
}

fn key(c: &Change) -> String {
    format!("{}|{}", c.tbl, c.id)
}

/// What the computer had, or was sent (this phone's own up to `sent`), and does not have any more or has an older version of,
/// now that its data went back. A message counts as its chat. `remote` is all it has. Not a goal: those are the computer's alone.
async fn lost(db: &SqlitePool, remote: &[Change], sent: i64) -> AppResult<BTreeSet<String>> {
    let there: HashMap<(&str, &str), &Change> = remote.iter().map(|c| ((c.tbl.as_str(), c.id.as_str()), c)).collect();
    let deleted = |c: &Change| chat_of(c).is_some_and(|k| there.get(&("chats", k)).is_some_and(|t| t.deleted));
    let mut lost = BTreeSet::new();
    let mut since = 0;
    loop {
        let log: Vec<(i64, String, String, Option<String>, bool)> = sqlx::query_as(
            "SELECT seq, tbl, row_id, chat_id, deleted FROM sync_log
              WHERE seq > ?1 AND deleted = 0 AND (origin = ?2 OR seq <= ?3) AND tbl NOT LIKE 'goal%' ORDER BY seq LIMIT ?4",
        )
        .bind(since)
        .bind(COMPUTER)
        .bind(sent)
        .bind(PAGE)
        .fetch_all(db)
        .await?;
        let Some(last) = log.last() else { return Ok(lost) };
        since = last.0;
        for c in to_changes(db, log).await?.iter().filter(|c| !c.deleted && !deleted(c)) {
            let is = match there.get(&(c.tbl.as_str(), c.id.as_str())) {
                None => true,
                Some(t) if t.deleted || same(t, c) => false,
                Some(t) => match c.tbl.as_str() {
                    "messages" => true,
                    "boards" => c.row.as_ref().map(board_body) != t.row.as_ref().map(board_body),
                    _ => updated(c) > updated(t),
                },
            };
            if is {
                lost.insert(match (c.tbl.as_str(), &c.chat_id) {
                    ("messages", Some(chat)) => format!("chats|{chat}"),
                    _ => key(c),
                });
            }
        }
    }
}

/// Logs what `held` names again as this device's own, so it goes to the computer. Answers which of it came from there.
async fn take_back(db: &SqlitePool, held: &BTreeSet<String>) -> AppResult<HashSet<String>> {
    let held = json!(held).to_string();
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let theirs: Vec<String> = sqlx::query_scalar("SELECT tbl || '|' || row_id FROM sync_log WHERE origin = ?1 AND tbl || '|' || row_id IN (SELECT value FROM json_each(?2))")
        .bind(COMPUTER)
        .bind(&held)
        .fetch_all(&mut *tx)
        .await?;
    sqlx::query(
        "WITH RECURSIVE t(id) AS (SELECT substr(value, 7) FROM json_each(?1) WHERE value LIKE 'chats|%' UNION SELECT c.id FROM chats c JOIN t ON c.parent_chat_id = t.id)
         INSERT OR REPLACE INTO sync_log (tbl, row_id, chat_id) SELECT tbl, row_id, chat_id FROM sync_log
          WHERE deleted = 0 AND tbl NOT LIKE 'goal%' AND (tbl || '|' || row_id IN (SELECT value FROM json_each(?1)) OR chat_id IN t
             OR (tbl = 'memories' AND row_id IN (SELECT id FROM memories WHERE (scope = 'chat' AND scope_id IN t) OR origin_chat_id IN t))) ORDER BY seq",
    )
    .bind(&held)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(theirs.into_iter().collect())
}

/// One sync. `me` is this phone's id on the computer. Updates `st` in place.
pub async fn sync_with(db: &SqlitePool, peer: &Peer, me: &str, st: &mut SyncState) -> AppResult<()> {
    if st.peer.as_deref().is_some_and(|p| p != me) {
        st.start_over();
    }
    st.peer = Some(me.into());
    let locked = locked_chats(&mut *db.acquire().await?).await?;
    let mut missed = st.missed.clone().unwrap_or_else(|| locked.iter().map(|c| (c.clone(), 1)).collect());
    let open: HashMap<String, i64> = missed.iter().filter(|(c, _)| !locked.contains(*c)).map(|(c, s)| (c.clone(), *s)).collect();
    missed.retain(|c, _| locked.contains(c));
    // Pull everything first: a chat row can sort after its messages across pages.
    let mut remote = Vec::new();
    // Everything the computer has, to see what it lost or to put that together with what it has now.
    let all = st.went_back.is_some() || st.give;
    let mut since = if all { 0 } else { open.values().map(|s| s - 1).fold(st.remote_seq, i64::min) };
    let (mut skew, mut theirs, mut mark);
    let mut aside = if all || !open.is_empty() || !st.held.is_empty() { None } else { Aside::new(db).await };
    loop {
        let sent = crate::commands::now_ts();
        let mut page = peer.pull(since, me, None, all).await?;
        // Its data went back to an earlier copy: fewer changes than before, an older app (which opens only data from before
        // the update; 0: before 0.23.13), or, updated again since, not what this phone left there last.
        if page.next < since || page.schema < st.schemas.1 || matches!((&st.mark, &page.mark), (Some(ours), Some(there)) if ours != there && !follows(there, ours)) {
            st.went_back();
            return Box::pin(sync_with(db, peer, me, st)).await;
        }
        skew = match peer {
            // One clock. Measured, a slow page on a busy machine reads as a clock hundreds of ms ahead, and the
            // tests' edits are only that far apart.
            #[cfg(test)]
            Peer::Db(_) => tests::SKEW.get(),
            _ => page.now - (sent + crate::commands::now_ts()) / 2,
        };
        (theirs, mark) = (page.schema, page.mark);
        st.too_big = page.too_big;
        if let Some(aside) = &mut aside {
            aside.put(&mut page.changes)?;
        }
        remote.extend(page.changes);
        since = page.next;
        if !page.more {
            break;
        }
    }
    let mut open: HashSet<String> = open.into_keys().collect();
    for c in remote.iter().filter(|c| c.tbl == UNLOCKED) {
        // The computer refused what was written here while it was locked there: it is sent again.
        if log_again(&mut *db.acquire().await?, &c.id, true).await? > 0 {
            open.insert(c.id.clone());
        }
    }
    let opened = with_branches(open, &remote);
    if let Some(sent) = st.went_back {
        let lost = lost(db, &remote, sent).await?;
        st.ask |= !lost.is_subset(&st.held);
        st.held.extend(lost);
        // What was deleted here before is there again: it may be why the copy was put back, so it isn't deleted a second time.
        sqlx::query("DELETE FROM sync_log WHERE deleted = 1 AND origin IS NULL AND seq <= ?1").bind(sent).execute(db).await?;
        st.went_back = None;
    }
    // Deleted here since: that goes over as ever.
    if !st.held.is_empty() {
        let gone: Vec<String> = sqlx::query_scalar("SELECT tbl || '|' || row_id FROM sync_log WHERE deleted = 1").fetch_all(db).await?;
        for k in &gone {
            st.held.remove(k);
        }
        st.ask &= !st.held.is_empty();
    }
    // The computer's own that this phone has a later version of, by the computer's own clock: it was not changed there since.
    let older = if st.give { take_back(db, &st.held).await? } else { HashSet::new() };
    let whole_there: Vec<Change> = if all { remote.iter().filter(|c| matches!(c.tbl.as_str(), "chats" | "messages") && !c.deleted).cloned().collect() } else { vec![] };
    let had = st.remote_seq;
    let gave = st.give;
    only_missed(&mut remote, &opened, |c| c.seq > had || (gave && st.holds(c)));
    let schemas = (schema(), theirs);
    if st.schemas != schemas && theirs > 0 {
        mark_again(db).await?;
        let had: HashSet<(String, String)> = remote.iter().map(|c| (c.tbl.clone(), c.id.clone())).collect();
        remote.extend(peer.marks().await?.into_iter().filter(|c| !had.contains(&(c.tbl.clone(), c.id.clone()))));
    }
    let seen = head(db).await?;
    let mut mine = changes(db, st.local_seq, Some(COMPUTER), i64::MAX).await?.changes;
    if !st.give {
        remote.retain(|c| !st.holds(c));
        mine.retain(|c| !st.holds(c));
    }
    if let Some(aside) = &mut aside {
        // Whatever this phone has changed itself, or is asked for again, is decided on below. Nothing here bears on the rest.
        let chats: HashSet<&str> = mine.iter().filter_map(chat_of).chain(opened.iter().map(String::as_str)).collect();
        let boards: HashSet<String> = sqlx::query_scalar("SELECT row_id FROM sync_log WHERE tbl = 'boards' AND origin IS NOT ?1").bind(COMPUTER).fetch_all(db).await?.into_iter().collect();
        remote.extend(aside.take_back(|c| if c.tbl == "boards" { boards.contains(&c.id) } else { chat_of(c).is_none_or(|k| chats.contains(k)) })?);
    }
    // Written in on both sides, or a lock taken off, which logs the whole chat again: only what the other side doesn't have
    // counts. The rest is a push it took in without this phone hearing so, or was there all along.
    // shortcut: a message of this phone's that only the computer changed while locked looks like both wrote, and makes a copy; to
    // tell them apart a push has to answer what it refused.
    let written = |cs: &[Change]| -> HashSet<String> { cs.iter().filter(|c| c.tbl == "messages").filter_map(|c| c.chat_id.clone()).collect() };
    let dead: HashSet<String> = remote.iter().chain(&mine).filter(|c| c.deleted && c.tbl == "chats").map(|c| c.id.clone()).collect();
    let (there, here) = (written(&remote), written(&mine));
    let (mut whole, mut ours) = (HashMap::new(), HashMap::new());
    for chat in there.iter().filter(|c| (opened.contains(*c) || here.contains(*c)) && !dead.contains(*c)) {
        let there = if all { whole_there.iter().filter(|c| chat_of(c) == Some(chat)).cloned().collect() } else { peer.pull(0, me, Some(chat), false).await?.changes };
        whole.insert(chat.clone(), there);
        ours.insert(chat.clone(), chat_rows(db, chat).await?);
    }
    // The same answer, but the computer knows which zone gave it beside the chat's own: taken, and no reason for a copy.
    let side: Vec<Change>;
    {
        let (theirs, ours) = (by_id(&whole), by_id(&ours));
        let gone: HashSet<String> = remote.iter().filter(|c| c.deleted && c.tbl == "messages" && c.chat_id.as_ref().is_some_and(|k| opened.contains(k) && whole.contains_key(k))).map(|c| c.id.clone()).collect();
        let old = |m: &Change, side: &HashMap<&str, &Change>| {
            let has = side.get(m.id.as_str());
            m.tbl == "messages" && m.chat_id.as_ref().is_some_and(|k| whole.contains_key(k)) && if m.deleted { has.is_none() } else { has.is_some_and(|c| same(c, m)) }
        };
        let zoned = |m: &Change| m.row.as_ref().is_some_and(|r| r.get("zone_id").is_some_and(Value::is_string));
        side = remote.iter().filter(|m| zoned(m) && old(m, &ours) && !zoned(ours[m.id.as_str()])).cloned().collect();
        mine.retain(|m| !old(m, &theirs) && (m.deleted || !gone.contains(&m.id)));
        remote.retain(|m| !old(m, &ours));
    }
    // A row the computer holds just as this phone does, after pairing again, stays this phone's: taken, it would be
    // logged as the computer's and never go to another computer. Which way a tie fell hung on a millisecond of skew.
    {
        let here: HashMap<(&str, &str), &Change> = mine.iter().filter(|c| !c.deleted).map(|c| ((c.tbl.as_str(), c.id.as_str()), c)).collect();
        remote.retain(|r| r.deleted || here.get(&(r.tbl.as_str(), r.id.as_str())).is_none_or(|m| !same(r, m) && !(older.contains(&key(r)) && updated(r) < updated(m))));
    }
    let mut clashes = board_clashes(&remote, &mine);
    for c in remote.iter().filter(|c| c.tbl == "boards" && !c.deleted) {
        if !clashes.contains(&c.id) && unsent(db, &c.id, COMPUTER).await? {
            clashes.push(c.id.clone());
        }
    }
    let mut halves = joined(&remote, &mine, skew);
    let (rest, forced): (Vec<Change>, Vec<Change>) = remote.into_iter().partition(|c| !(c.tbl == "boards" && clashes.contains(&c.id)));
    let (mut take, both) = resolve(rest, &mine, skew);
    halves.retain(|c| !both.contains(&c.id)); // those become a branch
    drop(mine);
    for id in &clashes {
        let version = forced.iter().find(|c| &c.id == id).and_then(updated).unwrap_or(0);
        board_copy(db, id, me, &version.to_string()).await?;
    }
    take.extend(forced);
    take.extend(side);
    st.boards = take.iter().filter(|c| c.tbl == "boards").map(|c| (c.id.clone(), c.deleted)).chain(aside.iter().flat_map(|a| a.boards.clone())).collect();
    st.goals = take.iter().filter_map(goal_of).collect();
    for chat in &both {
        let theirs = whole.remove(chat).unwrap_or_default();
        branch(db, chat, &theirs, me).await?;
    }
    // Logged as ours: the computer gets them too. First, as a message that comes in below can bring one of them back.
    st.pulled = apply(db, &halves, None).await?;
    st.pulled += apply_since(db, &take, aside.as_ref(), Some(COMPUTER), Some(seen), &mut missed).await?;
    st.branched = both.len() + clashes.len();
    let news = st.remote_seq != since;
    st.remote_seq = since;
    st.missed = Some(missed);

    let page = changes(db, st.local_seq, Some(COMPUTER), i64::MAX).await?;
    let mut out = page.changes;
    out.retain(|c| st.give || !st.holds(c));
    in_order(&mut out);
    // The route's body limit is raised, so a huge row goes in a push of its own.
    let mut chunks = batches(&out, 1_000_000);
    let mark = mark.filter(|_| news || !out.is_empty() || st.mark.is_none()).map(|_| format!("{}:{}", crate::commands::new_id(), st.mark.as_deref().map_or("", mark_id)));
    if chunks.is_empty() && mark.is_some() {
        chunks.push(vec![]);
    }
    for (i, chunk) in chunks.iter().enumerate() {
        peer.push(me, chunk, since, skew, mark.as_deref().filter(|_| i + 1 == chunks.len())).await?;
    }
    if mark.is_some() {
        st.mark = mark;
    }
    if st.give {
        (st.give, st.ask) = (false, false);
        st.held.clear();
    }
    st.pushed = out.len();
    st.local_seq = page.next;
    st.schemas = schemas;
    Ok(())
}

/// These chats and the branches of them that came along.
fn with_branches(mut chats: HashSet<String>, remote: &[Change]) -> HashSet<String> {
    loop {
        let more: Vec<String> = remote.iter().filter(|c| c.tbl == "chats" && !chats.contains(&c.id) && !chats.is_disjoint(&hangs(c))).map(|c| c.id.clone()).collect();
        if more.is_empty() {
            return chats;
        }
        chats.extend(more);
    }
}

fn hangs(c: &Change) -> HashSet<String> {
    chats_in(&c.tbl, &c.id, c.chat_id.as_deref(), c.row.as_ref()).into_iter().map(str::to_string).collect()
}

/// Of what was pulled before (not `new`), only what belongs to the chats that were locked then. One the computer deleted
/// meanwhile is left as it is here: a locked chat is deleted on its own device alone.
fn only_missed(remote: &mut Vec<Change>, opened: &HashSet<String>, new: impl Fn(&Change) -> bool) {
    let gone: HashSet<String> = remote.iter().filter(|c| c.tbl == "chats" && c.deleted).map(|c| c.id.clone()).collect();
    remote.retain(|c| new(c) || { let of = hangs(c); !of.is_disjoint(opened) && of.is_disjoint(&gone) });
}

fn by_id(chats: &HashMap<String, Vec<Change>>) -> HashMap<&str, &Change> {
    chats.values().flatten().filter(|c| c.tbl == "messages").map(|c| (c.id.as_str(), c)).collect()
}

/// The same row, by the columns both sides know. A zone only one of them has is left empty on the other by an older app ([`apply`]).
fn same(a: &Change, b: &Change) -> bool {
    matches!((&a.row, &b.row), (Some(a), Some(b)) if a.iter().all(|(k, v)| b.get(k).is_none_or(|w| w == v || (k == "zone_id" && (w.is_null() || v.is_null())))))
}

/// A chat changed on both sides: copy this device's version into a branch
/// (logged as ours, so it is pushed), then make the chat the computer's.
async fn branch(db: &SqlitePool, chat: &str, theirs: &[Change], me: &str) -> AppResult<()> {
    if theirs.is_empty() {
        return Err(AppError::Other("a chat was deleted or locked on the computer while syncing; the next sync takes that in".into()));
    }
    let ours = chat_rows(db, chat).await?;
    // By this device's version too: written in since a pass that failed, it is copied again, not taken as kept.
    let version = [theirs, &ours].map(|side| format!("{}{}", side.iter().filter_map(updated).max().unwrap_or(0), side.len())).join(":");
    let new_chat = copy_id(chat, me, &version);
    let kept = ours.iter().filter(|c| c.tbl == "messages").all(|m| theirs.iter().any(|t| t.id == m.id && same(t, m)));
    let made = kept || exists(db, "chats", &new_chat).await?; // by a pass that failed later: do not copy again, still reset
    let their_ids: HashSet<&str> = theirs.iter().map(|c| c.id.as_str()).collect();
    let fork_at = ours.iter().rev().find(|c| c.tbl == "messages" && their_ids.contains(c.id.as_str())).map(|c| c.id.clone());
    let now = crate::commands::now_ts();
    let copy: Vec<Change> = ours
        .iter()
        .filter_map(|c| {
            let mut row = c.row.clone()?;
            let id = if c.tbl == "chats" {
                let title = row.get("title").and_then(|t| t.as_str()).unwrap_or("Chat").to_string();
                row.insert("title".into(), json!(format!("{title} (this phone)")));
                row.insert("parent_chat_id".into(), json!(chat));
                row.insert("branched_from_message_id".into(), json!(fork_at));
                row.insert("updated_at".into(), json!(now));
                new_chat.clone()
            } else {
                row.insert("chat_id".into(), json!(new_chat));
                copy_id(&c.id, me, &new_chat)
            };
            row.insert("id".into(), json!(id));
            Some(Change { seq: c.seq, tbl: c.tbl.clone(), id, chat_id: Some(new_chat.clone()), deleted: false, row: Some(row) })
        })
        .collect();
    if !made {
        apply(db, &copy, None).await?;
    }
    let mut reset: Vec<Change> = ours
        .iter()
        .filter(|c| c.tbl == "messages" && !their_ids.contains(c.id.as_str()))
        .map(|c| Change { row: None, deleted: true, ..c.clone() })
        .collect();
    reset.extend(theirs.iter().cloned());
    apply(db, &reset, Some(COMPUTER)).await?;
    Ok(())
}

// ── Running it on the phone ─────────────────────────────────────────────────

static RUNNING: AtomicBool = AtomicBool::new(false);
/// A kick that arrived while a sync was running: one more pass picks up what it missed.
static AGAIN: AtomicBool = AtomicBool::new(false);

/// While it lives a sync is running. Dropped however that ends: an API caller that hangs up drops the sync with it.
struct Running;
impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

async fn setting(db: &SqlitePool, key: &str) -> Option<String> {
    sqlx::query_scalar("SELECT value FROM settings WHERE key = ?1").bind(key).fetch_optional(db).await.ok().flatten()
}

async fn save_state(db: &SqlitePool, st: &SyncState) {
    let _ = sqlx::query("INSERT INTO settings (key, value) VALUES ('sync_state', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
        .bind(serde_json::to_string(st).unwrap_or_default())
        .execute(db)
        .await;
}

async fn load_state(db: &SqlitePool) -> SyncState {
    setting(db, "sync_state").await.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// The paired computer (`sync_peer`: {baseUrl, token, id}, written by the
/// phone's window from its saved connection), or why this device does not sync.
async fn gate(db: &SqlitePool) -> Result<(String, String, String), String> {
    if !crate::util::on_phone() {
        return Err("Only a phone syncs, with the computer it is paired with.".into());
    }
    if crate::limit_resume::app_setting(db, "phoneSync").await == Value::Bool(false) {
        return Err("Sync is off.".into());
    }
    if setting(db, "phone_mode").await.as_deref() == Some("computer") {
        return Err("Connected to the computer, so there is nothing to sync.".into());
    }
    let peer: Option<Value> = setting(db, "sync_peer").await.and_then(|s| serde_json::from_str(&s).ok());
    let field = |k: &str| peer.as_ref().and_then(|p| p.get(k)).and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(str::to_string);
    match (field("baseUrl"), field("token"), field("id")) {
        (Some(b), Some(t), Some(i)) => Ok((b.trim_end_matches('/').to_string(), t, i)),
        _ => Err("No paired computer.".into()),
    }
}

/// Returns once this phone no longer syncs with `paired`: the computer was forgotten or another one chosen, or sync switched
/// off. What runs then is dropped where it is, as when the app closes; what is half written is taken back by its transaction.
async fn called_off(db: &SqlitePool, paired: &(String, String, String)) {
    while gate(db).await.as_ref() == Ok(paired) {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
}

/// What Settings → Phone & remote shows: the state, whether a sync is running,
/// and `blocked` (why it does not sync) when it cannot.
pub async fn status(db: &SqlitePool) -> Value {
    let st = load_state(db).await;
    let mut v = serde_json::to_value(&st).unwrap_or_default();
    let said = setting(db, GIVE_BACK).await;
    let count = |t: &str| st.held.iter().filter(|k| k.starts_with(t)).count();
    let (chats, boards) = (count("chats|"), count("boards|"));
    let locked = crate::chat_lock::LOCKED_CTE;
    let names: Vec<String> = sqlx::query_scalar(&format!(
        "{locked} SELECT title FROM (SELECT title, updated_at FROM chats WHERE 'chats|' || id IN (SELECT value FROM json_each(?1)) AND id NOT IN (SELECT id FROM locked)
           UNION ALL SELECT title, updated_at FROM boards WHERE 'boards|' || id IN (SELECT value FROM json_each(?1))) ORDER BY updated_at DESC LIMIT 3"
    ))
    .bind(json!(st.held).to_string())
    .fetch_all(db)
    .await
    .unwrap_or_default();
    v["held"] = json!({ "chats": chats, "boards": boards, "other": st.held.len() - chats - boards, "names": names });
    v["ask"] = json!(st.ask && said.is_none());
    v["give"] = json!(st.give || said.as_deref() == Some("true"));
    v["tooBig"] = json!({ "here": too_big(db).await.unwrap_or_default(), "there": st.too_big });
    v["running"] = json!(RUNNING.load(Ordering::SeqCst));
    v["blocked"] = json!(gate(db).await.err());
    v
}

/// The setting that holds the user's answer until a sync has done it: "true" (give back) or "false" (keep it only here).
const GIVE_BACK: &str = "sync_give_back";

/// The user's answer about what only this phone still has, after the computer went back to an earlier copy of its data.
#[tauri::command(root = "crate")]
pub async fn sync_give_back(app: tauri::AppHandle, state: tauri::State<'_, crate::state::AppState>, give: bool) -> AppResult<Value> {
    if crate::chat_lock::by_agent() {
        return Err(AppError::Invalid("only the user gives the computer back what it lost, in Settings → Phone & remote on the phone".into()));
    }
    answer(&state.db, give).await?;
    Ok(run_now(&app).await)
}

async fn answer(db: &SqlitePool, give: bool) -> AppResult<()> {
    if load_state(db).await.held.is_empty() {
        return Err(AppError::Invalid("there is nothing to give back".into()));
    }
    sqlx::query("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value").bind(GIVE_BACK).bind(give.to_string()).execute(db).await?;
    Ok(())
}

/// Take the user's answer into the state. The setting goes once the state that has it is saved.
async fn take_answer(db: &SqlitePool, st: &mut SyncState) -> Option<String> {
    let said = setting(db, GIVE_BACK).await;
    if let Some(said) = &said {
        (st.ask, st.give) = (false, said == "true" && !st.held.is_empty());
    }
    said
}

/// Sync now, unless one is running or this device does not sync. Never errors:
/// a failure is recorded in the status.
pub async fn run_now(app: &tauri::AppHandle) -> Value {
    use tauri::Manager;
    run_quietly(app).await;
    match app.try_state::<crate::state::AppState>() {
        Some(state) => status(&state.db).await,
        None => json!({}),
    }
}

/// [`run_now`] with nobody to read the status, which weighs every big board: each is read whole, several times its size.
async fn run_quietly(app: &tauri::AppHandle) {
    use tauri::{Emitter, Manager};
    let Some(state) = app.try_state::<crate::state::AppState>() else { return };
    let db = state.db.clone();
    if let Ok(paired) = gate(&db).await {
        let (base, token, me) = paired.clone();
        if RUNNING.swap(true, Ordering::SeqCst) {
            AGAIN.store(true, Ordering::SeqCst);
        } else {
            let running = Running;
            let mut st = load_state(&db).await;
            st.last_attempt = Some(crate::commands::now_ts());
            let said = take_answer(&db, &mut st).await;
            let peer = Peer::Http { base, token, http: crate::state::awake_http(&state.http) };
            let done = tokio::select! {
                done = sync_with(&db, &peer, &me, &mut st) => done.map_err(Some),
                _ = called_off(&db, &paired) => Err(None),
            };
            match done {
                Ok(()) => {
                    st.last_ok = st.last_attempt;
                    st.last_error = None;
                }
                Err(Some(e)) => st.last_error = Some(error_text(&e.to_string())),
                Err(None) => {}
            }
            save_state(&db, &st).await;
            if said.is_some() {
                // Unless they answered otherwise meanwhile.
                let _ = sqlx::query("DELETE FROM settings WHERE key = ?1 AND value = ?2").bind(GIVE_BACK).bind(said).execute(&db).await;
            }
            drop(running);
            if st.pulled + st.branched > 0 {
                let _ = app.emit("chats-changed", json!({ "synced": true }));
            }
            for id in &st.goals {
                let _ = app.emit("goals-changed", json!({ "id": id }));
            }
            for (id, deleted) in &st.boards {
                let _ = app.emit("boards-changed", json!({ "id": id, "deleted": deleted, "source": "sync" }));
            }
            if st.branched > 0 {
                let _ = app.emit("boards-changed", json!({ "id": "", "deleted": false, "source": "sync" }));
            }
            let _ = app.emit("sync-status", json!({}));
            if AGAIN.swap(false, Ordering::SeqCst) && st.last_error.is_none() {
                kick(app);
            }
        }
    }
}

/// Sync in the background (start, reconnect, after a turn). Never blocks.
pub fn kick(app: &tauri::AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        run_quietly(&app).await;
    });
}

#[tauri::command(root = "crate")]
pub async fn sync_now(app: tauri::AppHandle) -> AppResult<Value> {
    Ok(run_now(&app).await)
}

#[tauri::command(root = "crate")]
pub async fn sync_status(state: tauri::State<'_, crate::state::AppState>) -> AppResult<Value> {
    Ok(status(&state.db).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// How far the computer's clock is ahead of the phone's, in ms.
        pub static SKEW: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
    }

    async fn pool() -> SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::query("PRAGMA foreign_keys = ON").execute(&pool).await.unwrap();
        crate::db::MIGRATOR.run(&pool).await.unwrap();
        pool
    }

    async fn chat(db: &SqlitePool, id: &str, t: i64) {
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES (?1, ?1, ?2, ?2)").bind(id).bind(t).execute(db).await.unwrap();
    }
    async fn msg(db: &SqlitePool, id: &str, chat: &str, t: i64) {
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, ?2, 'user', ?1, ?3)")
            .bind(id).bind(chat).bind(t).execute(db).await.unwrap();
    }
    async fn ids(db: &SqlitePool, sql: &str) -> Vec<String> {
        let mut v: Vec<String> = sqlx::query_scalar(sql).fetch_all(db).await.unwrap();
        v.sort();
        v
    }
    async fn run(phone: &SqlitePool, computer: &SqlitePool, st: &mut SyncState) {
        sync_with(phone, &Peer::Db(computer.clone()), "phone1", st).await.unwrap();
    }

    /// The phone's clock is ten minutes behind, then ten ahead; both write in turn. Sync carries the times as they are.
    #[tokio::test]
    async fn two_devices_that_write_in_turn_read_the_same_order() {
        for skew in [-600_000, 600_000] {
            let (p, c) = (pool().await, pool().await);
            let mut st = SyncState::default();
            chat(&c, "x", 1).await;
            for (i, id) in ["m0", "m1", "m2", "m3", "m4", "m5"].into_iter().enumerate() {
                let (db, clock) = if i % 2 == 0 { (&c, 0) } else { (&p, skew) };
                let now = 1_000_000_000 + i as i64 * 1000 + clock;
                msg(db, id, "x", crate::commands::message_time(db, "x", now).await.unwrap()).await;
                run(&p, &c, &mut st).await;
            }
            run(&p, &c, &mut st).await;
            let rows = |db: SqlitePool| async move { sqlx::query_as::<_, (String, i64)>("SELECT id, created_at FROM messages WHERE chat_id = 'x' ORDER BY created_at").fetch_all(&db).await.unwrap() };
            let (on_phone, on_computer) = (rows(p).await, rows(c).await);
            assert_eq!(on_phone, on_computer);
            assert_eq!(on_phone.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["m0", "m1", "m2", "m3", "m4", "m5"], "{skew}");
        }
    }

    #[tokio::test]
    async fn a_pin_reaches_the_other_device_and_so_does_unpinning() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        chat(&c, "cc", 1).await;
        crate::pins::set(&c, "chat", "cc", true).await.unwrap();
        run(&p, &c, &mut st).await;
        assert_eq!(ids(&p, "SELECT kind || '|' || id FROM pins").await, vec!["chat|cc"]);
        crate::pins::set(&p, "chat", "cc", false).await.unwrap();
        run(&p, &c, &mut st).await;
        assert!(ids(&c, "SELECT id FROM pins").await.is_empty());
        assert_eq!(ids(&c, "SELECT id FROM chats").await, vec!["cc"], "only the pin went");
        run(&p, &c, &mut st).await;
        assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back");
    }

    /// Forget what an app from before 0.23.13 would not have kept, as if its peer had written it: no sync hears of it.
    async fn as_older(db: &SqlitePool, peer: &str) {
        sqlx::query("UPDATE sync_meta SET origin = ?1").bind(peer).execute(db).await.unwrap();
        sqlx::raw_sql("UPDATE chats SET archived_at = NULL, edited_at = NULL; DELETE FROM pins; DELETE FROM sync_log WHERE tbl = 'pins'; UPDATE sync_meta SET origin = NULL").execute(db).await.unwrap();
    }
    async fn marked(db: &SqlitePool) -> (Vec<String>, Vec<String>) {
        (ids(db, "SELECT id FROM chats WHERE archived_at IS NOT NULL").await, ids(db, "SELECT kind || '|' || id FROM pins").await)
    }

    #[tokio::test]
    async fn an_update_of_either_side_brings_the_archived_chats_and_pins_the_older_one_skipped() {
        for older_is_the_phone in [true, false] {
            let (p, c) = (pool().await, pool().await);
            let mut st = SyncState::default();
            for id in ["put", "pin", "plain"] {
                chat(&c, id, 1).await;
            }
            board(&c, "b", "[1]", 1).await;
            run(&p, &c, &mut st).await;
            let (newer, older, name) = if older_is_the_phone { (&c, &p, COMPUTER) } else { (&p, &c, "phone1") };
            crate::archive::set_chat(newer, "put", true).await.unwrap();
            crate::pins::set(newer, "chat", "pin", true).await.unwrap();
            crate::pins::set(newer, "board", "b", true).await.unwrap();
            run(&p, &c, &mut st).await;
            as_older(older, name).await;
            // While it is old, its rows say nothing of what it doesn't know, and that stays as it is.
            let mut row = chat_rows(older, "put").await.unwrap();
            for k in ["archived_at", "edited_at"] {
                row[0].row.as_mut().unwrap().remove(k);
            }
            row[0].row.as_mut().unwrap().insert("title".into(), json!("renamed there"));
            row.push(Change { seq: 9, tbl: "from_the_future".into(), id: "x".into(), chat_id: None, deleted: false, row: Some(Default::default()) });
            row[0].row.as_mut().unwrap().insert("a_new_column".into(), json!(1));
            apply(newer, &row, Some(if older_is_the_phone { "phone1" } else { COMPUTER })).await.unwrap();
            let want = (vec!["put".to_string()], vec!["board|b".to_string(), "chat|pin".to_string()]);
            assert_eq!(marked(newer).await, want);

            // Updated: a sync after that has them on both, and the next ones nothing to do.
            st.schemas = if older_is_the_phone { (0, 0) } else { (schema(), 0) };
            run(&p, &c, &mut st).await;
            assert_eq!((marked(&p).await, marked(&c).await), (want.clone(), want.clone()), "older: phone {older_is_the_phone}");
            run(&p, &c, &mut st).await;
            run(&p, &c, &mut st).await;
            assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back");
            // Brought back and unpinned on one side is so on both, and no later sync undoes it.
            crate::archive::set_chat(&p, "put", false).await.unwrap();
            crate::pins::set(&c, "chat", "pin", false).await.unwrap();
            run(&p, &c, &mut st).await;
            st.schemas = (0, 0);
            run(&p, &c, &mut st).await;
            let want = (vec![], vec!["board|b".to_string()]);
            assert_eq!((marked(&p).await, marked(&c).await), (want.clone(), want));
        }
    }

    #[tokio::test]
    async fn a_message_from_the_other_device_brings_an_archived_chat_back() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        sqlx::query("INSERT INTO projects (id, name, created_at, updated_at) VALUES ('pr', 'P', 0, 0)").execute(&c).await.unwrap();
        for id in ["a", "filed", "worked", "before"] {
            chat(&c, id, 1).await;
        }
        sqlx::query("UPDATE chats SET project_id = 'pr' WHERE id = 'filed'").execute(&c).await.unwrap();
        run(&p, &c, &mut st).await;
        let now = crate::commands::now_ts();
        for id in ["a", "worked", "before"] {
            crate::archive::set_chat(&c, id, true).await.unwrap();
        }
        crate::archive::set_project(&c, "pr", true).await.unwrap();
        // The phone hadn't heard of it; "before" was written in earlier than it was archived.
        for (id, at) in [("a", now + 9000), ("filed", now + 9000), ("before", now - 9000)] {
            msg(&p, &format!("m-{id}"), id, at).await;
        }
        run(&p, &c, &mut st).await;
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            assert_eq!(marked(db).await.0, ["before", "worked"]);
            assert_eq!(ids(db, "SELECT id FROM messages").await, ["m-a", "m-before", "m-filed"]);
        }
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT COUNT(archived_at) FROM projects").fetch_one(&c).await.unwrap(), 0, "its project too");
        // An agent of the computer wrote in one that is archived there: it stays so.
        msg(&c, "m-agent", "worked", now + 9000).await;
        sqlx::query("UPDATE chats SET updated_at = ?1 WHERE id = 'worked'").bind(now + 9000).execute(&c).await.unwrap();
        run(&p, &c, &mut st).await;
        assert_eq!(marked(&p).await.0, ["before", "worked"]);
        // Archived on the phone while the computer was written in.
        crate::archive::set_chat(&p, "a", true).await.unwrap();
        msg(&c, "m-later", "a", now + 90_000).await;
        run(&p, &c, &mut st).await;
        run(&p, &c, &mut st).await;
        assert_eq!((marked(&p).await.0, marked(&c).await.0), (vec!["before".to_string(), "worked".into()], vec!["before".to_string(), "worked".into()]));
    }

    #[tokio::test]
    async fn a_locked_chat_and_what_hangs_under_it_stay_as_they_are_on_their_device() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        chat(&c, "root", 1).await;
        chat(&c, "free", 1).await;
        msg(&c, "m0", "root", 1).await;
        memory(&c, "chats", "chat", Some("root"), 1).await;
        run(&p, &c, &mut st).await;
        sqlx::raw_sql(
            "UPDATE chats SET lock_kind = 'chat', lock_hash = 'h', lock_public = 'pub', lock_secret = 'sec', sealed_title = 's', title = 'Locked chat' WHERE id = 'root';
             INSERT INTO chats (id, title, parent_chat_id, created_at, updated_at) VALUES ('branch', 'b', 'root', 2, 2);
             INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m1', 'branch', 'user', 'x', 2);
             INSERT INTO memories (id, scope, content, origin_chat_id, created_at, updated_at) VALUES ('from', 'global', 'x', 'branch', 2, 2);
             INSERT INTO pins (kind, id, pinned_at) VALUES ('chat', 'root', 1), ('chat', 'branch', 1), ('chat', 'free', 1);",
        )
        .execute(&c)
        .await
        .unwrap();
        run(&p, &c, &mut st).await;
        assert_eq!(ids(&p, "SELECT id FROM chats").await, ["free", "root"]);
        assert_eq!(ids(&p, "SELECT id FROM messages").await, ["m0"]);
        assert_eq!(ids(&p, "SELECT id FROM memories").await, ["chats"]);
        assert_eq!(ids(&p, "SELECT id FROM pins").await, ["free"]);

        // The phone still has it from before: renamed, written in, branched, a message and its memory changed there.
        let all = "SELECT group_concat(quote(id) || quote(title) || quote(lock_kind) || quote(lock_secret) || quote(sealed_title), ';') FROM chats";
        let was: String = sqlx::query_scalar(all).fetch_one(&c).await.unwrap();
        crate::archive::set_chat(&p, "root", true).await.unwrap();
        sqlx::query("UPDATE chats SET title = 'mine', updated_at = 99 WHERE id = 'root'").execute(&p).await.unwrap();
        msg(&p, "m2", "root", 9).await;
        sqlx::raw_sql("INSERT INTO chats (id, title, parent_chat_id, created_at, updated_at) VALUES ('pb', 'b', 'root', 2, 2); UPDATE memories SET content = 'other'; DELETE FROM messages WHERE id = 'm0'").execute(&p).await.unwrap();
        msg(&p, "m3", "pb", 9).await;
        run(&p, &c, &mut st).await;
        assert_eq!(sqlx::query_scalar::<_, String>(all).fetch_one(&c).await.unwrap(), was);
        assert_eq!(ids(&c, "SELECT id FROM messages").await, ["m0", "m1"]);
        assert_eq!(ids(&c, "SELECT content FROM memories WHERE id = 'chats'").await, ["chats"]);
        // Deleted there: here it needs its password.
        sqlx::query("DELETE FROM chats WHERE id IN ('pb', 'root')").execute(&p).await.unwrap();
        run(&p, &c, &mut st).await;
        assert_eq!(ids(&c, "SELECT id FROM chats").await, ["branch", "free", "root"]);

        // The lock is gone: all of it goes over, also what was written meanwhile.
        sqlx::query("UPDATE chats SET lock_kind = NULL, lock_hash = NULL, lock_public = NULL, lock_secret = NULL, sealed_title = NULL WHERE id = 'root'").execute(&c).await.unwrap();
        unlocked(&mut *c.acquire().await.unwrap(), "root").await.unwrap();
        run(&p, &c, &mut st).await;
        for (sql, want) in [("SELECT id FROM chats", vec!["branch", "free", "root"]), ("SELECT id FROM memories", vec!["chats", "from"]), ("SELECT id FROM pins", vec!["branch", "free", "root"])] {
            assert_eq!(ids(&p, sql).await, want);
        }
        assert_eq!(ids(&p, "SELECT id FROM messages").await, ["m0", "m1"]);
        run(&p, &c, &mut st).await;
        assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back");
    }

    #[tokio::test]
    async fn what_the_computer_wrote_in_a_chat_locked_on_the_phone_arrives_once_it_is_unlocked() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        chat(&c, "root", 1).await;
        chat(&c, "free", 1).await;
        msg(&c, "m0", "root", 1).await;
        msg(&c, "old", "root", 1).await;
        run(&p, &c, &mut st).await;
        let lock = |on: bool| if on { "UPDATE chats SET lock_kind = 'chat', lock_hash = 'h', lock_public = 'pub', lock_secret = 'sec' WHERE id = 'root'" } else { "UPDATE chats SET lock_kind = NULL, lock_hash = NULL, lock_public = NULL, lock_secret = NULL WHERE id = 'root'" };
        sqlx::query(lock(true)).execute(&p).await.unwrap();
        msg(&c, "m1", "root", 5).await;
        sqlx::raw_sql("DELETE FROM messages WHERE id = 'old'; INSERT INTO chats (id, title, parent_chat_id, created_at, updated_at) VALUES ('branch', 'b', 'root', 6, 6)").execute(&c).await.unwrap();
        msg(&c, "mb", "branch", 6).await;
        run(&p, &c, &mut st).await;
        msg(&c, "m2", "root", 7).await;
        msg(&c, "f", "free", 7).await;
        run(&p, &c, &mut st).await;
        assert_eq!(ids(&p, "SELECT id FROM messages").await, ["f", "m0", "old"], "locked: left as it was");
        assert_eq!(ids(&p, "SELECT id FROM chats").await, ["free", "root"]);

        sqlx::query(lock(false)).execute(&p).await.unwrap();
        unlocked(&mut *p.acquire().await.unwrap(), "root").await.unwrap();
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            assert_eq!(ids(db, "SELECT id FROM messages").await, ["f", "m0", "m1", "m2", "mb"]);
            assert_eq!(ids(db, "SELECT id FROM chats").await, ["branch", "free", "root"], "and no copy: nothing was written here meanwhile");
        }
        run(&p, &c, &mut st).await;
        run(&p, &c, &mut st).await;
        assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back");

        // Written in on both while it was locked: the phone's own is kept beside it, as ever.
        sqlx::query(lock(true)).execute(&p).await.unwrap();
        msg(&c, "m3", "root", 8).await;
        msg(&p, "mine", "root", 8).await;
        run(&p, &c, &mut st).await;
        sqlx::query(lock(false)).execute(&p).await.unwrap();
        unlocked(&mut *p.acquire().await.unwrap(), "root").await.unwrap();
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            assert_eq!(ids(db, "SELECT id FROM messages WHERE chat_id = 'root'").await, ["m0", "m1", "m2", "m3"]);
            assert_eq!(ids(db, "SELECT content FROM messages WHERE chat_id IN (SELECT id FROM chats WHERE title LIKE '%(this phone)')").await, ["m0", "m1", "m2", "mine"]);
        }

        // Deleted on the computer while it was locked here: the one here is not taken away by its unlocking.
        sqlx::query(lock(true)).execute(&p).await.unwrap();
        sqlx::query("DELETE FROM chats WHERE id = 'root'").execute(&c).await.unwrap();
        run(&p, &c, &mut st).await;
        sqlx::query(lock(false)).execute(&p).await.unwrap();
        unlocked(&mut *p.acquire().await.unwrap(), "root").await.unwrap();
        run(&p, &c, &mut st).await;
        assert_eq!(ids(&p, "SELECT id FROM messages WHERE chat_id = 'root'").await, ["m0", "m1", "m2", "m3"]);
    }

    #[tokio::test]
    async fn what_the_phone_wrote_in_a_chat_locked_on_the_computer_arrives_once_it_is_unlocked() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        chat(&c, "root", 1).await;
        msg(&c, "m0", "root", 1).await;
        run(&p, &c, &mut st).await;
        async fn lock(c: &SqlitePool, on: bool) {
            let mut c = c.acquire().await.unwrap();
            let v = if on { "'chat'" } else { "NULL" };
            sqlx::query(&format!("UPDATE chats SET lock_kind = {v}, lock_hash = {v} WHERE id = 'root'")).execute(&mut *c).await.unwrap();
            if !on { unlocked(&mut c, "root").await.unwrap(); }
        }
        const HERE: &str = "SELECT id || content FROM messages WHERE chat_id = 'root'";
        const COPY: &str = "SELECT content FROM messages WHERE chat_id IN (SELECT id FROM chats WHERE title LIKE '%(this phone)')";
        lock(&c, true).await;
        msg(&p, "mine", "root", 5).await;
        sqlx::raw_sql("INSERT INTO chats (id, title, parent_chat_id, created_at, updated_at) VALUES ('branch', 'b', 'root', 6, 6)").execute(&p).await.unwrap();
        msg(&p, "mb", "branch", 6).await;
        run(&p, &c, &mut st).await;
        run(&p, &c, &mut st).await;
        assert_eq!((ids(&c, "SELECT id || content FROM messages").await, ids(&c, "SELECT id FROM chats").await), (vec!["m0m0".into()], vec!["root".into()]), "locked: nothing of the phone's comes in");

        // Written in on the phone alone: into the chat itself.
        lock(&c, false).await;
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            assert_eq!(ids(db, "SELECT id FROM messages").await, ["m0", "mb", "mine"]);
            assert_eq!(ids(db, "SELECT id FROM chats").await, ["branch", "root"], "and no copy");
        }
        run(&p, &c, &mut st).await;
        run(&p, &c, &mut st).await;
        assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back");

        // On the computer alone: no copy either, also of a message it changed.
        lock(&c, true).await;
        msg(&c, "m1", "root", 7).await;
        sqlx::query("UPDATE messages SET content = 'said better' WHERE id = 'm0'").execute(&c).await.unwrap();
        run(&p, &c, &mut st).await;
        assert_eq!(ids(&p, HERE).await, ["m0m0", "minemine"], "locked: nothing of it leaves");
        lock(&c, false).await;
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            assert_eq!(ids(db, HERE).await, ["m0said better", "m1m1", "minemine"]);
            assert!(ids(db, COPY).await.is_empty());
        }

        // On both: the phone's is kept beside it.
        lock(&c, true).await;
        msg(&c, "m2", "root", 8).await;
        msg(&p, "mine2", "root", 8).await;
        sqlx::query("UPDATE messages SET content = 'changed' WHERE id = 'm0'").execute(&p).await.unwrap();
        run(&p, &c, &mut st).await;
        assert_eq!(ids(&c, HERE).await, ["m0said better", "m1m1", "m2m2", "minemine"], "locked: nothing of it changes");
        lock(&c, false).await;
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            assert_eq!(ids(db, HERE).await, ["m0said better", "m1m1", "m2m2", "minemine"]);
            assert_eq!(ids(db, COPY).await, ["changed", "m1", "mine", "mine2"]);
        }

        // Deleted on the phone while it is locked: it stays, then and after. Locked again before the phone heard: it hears nothing.
        lock(&c, true).await;
        sqlx::query("DELETE FROM chats WHERE id = 'root'").execute(&p).await.unwrap();
        run(&p, &c, &mut st).await;
        lock(&c, false).await;
        lock(&c, true).await;
        let heard = changes(&c, st.remote_seq, Some("phone1"), 100).await.unwrap().changes;
        assert!(!heard.iter().any(|c| c.id == "root" || c.chat_id.as_deref() == Some("root")), "{heard:?}");
        lock(&c, false).await;
        run(&p, &c, &mut st).await;
        assert_eq!(ids(&c, HERE).await.len(), 4);
    }

    #[tokio::test]
    async fn a_notebooks_card_lasts_through_an_app_that_cannot_draw_it() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        let card = r#"{"t":"notebook","id":"k","notebook":"nb","keep":{"title":"Meeting"},"x":1,"y":2,"w":300,"h":128}"#;
        board(&c, "b", &format!(r#"[{{"t":"text","s":"a"}},{card}]"#), 1).await;
        run(&p, &c, &mut st).await;
        assert!(ids(&p, "SELECT items FROM boards").await[0].contains(card));
        // 0.23.11 on the phone: its board saves without the card, naming the kinds it knows.
        let b = crate::commands::boards::get(&p, "b").await.unwrap();
        crate::commands::boards::update(&p, "b", &json!({ "items": [{"t":"text","s":"b"}], "baseRev": b.updated_at, "knows": ["chat", "goal", "widget", "window", "auto"] })).await.unwrap();
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            let items: Value = serde_json::from_str(&ids(db, "SELECT items FROM boards").await[0]).unwrap();
            assert_eq!((items[0]["s"].as_str(), items[1]["keep"]["title"].as_str(), items.as_array().unwrap().len()), (Some("b"), Some("Meeting"), 2));
        }
        // An app from before any card, which sends its row without `item_kinds`.
        let mut row = changes(&p, 0, None, 99).await.unwrap().changes.into_iter().find(|c| c.tbl == "boards").unwrap();
        let r = row.row.as_mut().unwrap();
        r.remove("item_kinds");
        r.insert("items".into(), json!(r#"[{"t":"text","s":"c"}]"#));
        apply(&c, &[row], Some("phone1")).await.unwrap();
        let items = ids(&c, "SELECT items FROM boards").await;
        assert!(items[0].contains(r#""s":"c""#) && items[0].contains("Meeting"));
        run(&p, &c, &mut st).await;
        run(&p, &c, &mut st).await;
        assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back");
    }

    #[tokio::test]
    async fn a_chat_deleted_on_the_other_device_leaves_no_log_or_schedule_here() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        chat(&c, "x", 1).await;
        crate::events::record(&c, "x", None, None, "turn_start", "", None).await;
        sqlx::query("INSERT INTO triggers (id, name, kind, prompt, chat_id, as_schedule, created_at, updated_at) VALUES ('s', 'S', 'schedule', 'go', 'x', 1, 0, 0)").execute(&c).await.unwrap();
        crate::pins::set(&c, "chat", "x", true).await.unwrap();
        run(&p, &c, &mut st).await;
        sqlx::query("DELETE FROM chats WHERE id = 'x'").execute(&p).await.unwrap();
        run(&p, &c, &mut st).await;
        for t in ["chats", "session_events", "triggers", "pins"] {
            assert_eq!(sqlx::query_scalar::<_, i64>(&format!("SELECT COUNT(*) FROM {t}")).fetch_one(&c).await.unwrap(), 0, "{t}");
        }
        run(&p, &c, &mut st).await;
        assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back");
    }

    #[tokio::test]
    async fn both_sides_see_both_and_resync_is_idempotent() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        chat(&p, "pc", 1).await;
        msg(&p, "pm", "pc", 1).await;
        chat(&c, "cc", 1).await;
        msg(&c, "cm", "cc", 1).await;
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            assert_eq!(ids(db, "SELECT id FROM chats").await, vec!["cc", "pc"]);
            assert_eq!(ids(db, "SELECT id FROM messages").await, vec!["cm", "pm"]);
        }
        let head_c = head(&c).await.unwrap();
        run(&p, &c, &mut st).await;
        run(&p, &c, &mut st).await;
        assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back");
        assert_eq!(head(&c).await.unwrap(), head_c);
        assert_eq!(ids(&p, "SELECT id FROM messages").await, vec!["cm", "pm"]);
    }

    #[tokio::test]
    async fn a_chat_that_asks_first_does_on_both_devices_and_no_sync_ends_it() {
        use crate::triggers::restart::{ask_always, asks_how};
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        chat(&c, "x", 1).await;
        ask_always(&c, "x").await.unwrap();
        run(&p, &c, &mut st).await;
        assert_eq!(asks_how(&p, "x").await, Some("always"));
        // Written to on a device that doesn't know of it (an older app).
        sqlx::query("DELETE FROM asks_first").execute(&p).await.unwrap();
        sqlx::query("UPDATE chats SET title = 'new', updated_at = 9 WHERE id = 'x'").execute(&p).await.unwrap();
        run(&p, &c, &mut st).await;
        assert_eq!((ids(&c, "SELECT title FROM chats").await, asks_how(&c, "x").await), (vec!["new".to_string()], Some("always")));
    }

    #[tokio::test]
    async fn a_mark_for_one_message_stays_with_its_device() {
        use crate::triggers::restart::{ask_for_now, asks_how};
        let (p, c) = (pool().await, pool().await);
        chat(&c, "x", 1).await;
        ask_for_now(&c, "x").await.unwrap();
        run(&p, &c, &mut SyncState::default()).await;
        assert_eq!((asks_how(&p, "x").await, asks_how(&c, "x").await), (None, Some("now")));
        // Cleared here by the user's own message; an older app still sends its copy of the mark.
        let mut old = chat_rows(&c, "x").await.unwrap();
        old[0].row.as_mut().unwrap().insert("asks_first".into(), json!(0));
        sqlx::query("DELETE FROM asks_first").execute(&c).await.unwrap();
        apply(&c, &old, Some("phone")).await.unwrap();
        assert_eq!(asks_how(&c, "x").await, None);
    }

    #[tokio::test]
    async fn delete_beats_edit_and_stays_deleted() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        chat(&c, "x", 1).await;
        chat(&c, "y", 1).await;
        run(&p, &c, &mut st).await;
        // Phone deletes x while the computer adds to it; computer deletes y while the phone adds.
        sqlx::query("DELETE FROM chats WHERE id = 'x'").execute(&p).await.unwrap();
        msg(&c, "late", "x", 2).await;
        sqlx::query("DELETE FROM chats WHERE id = 'y'").execute(&c).await.unwrap();
        msg(&p, "late2", "y", 2).await;
        run(&p, &c, &mut st).await;
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            assert!(ids(db, "SELECT id FROM chats").await.is_empty());
            assert!(ids(db, "SELECT id FROM messages").await.is_empty());
        }
    }

    #[tokio::test]
    async fn a_chat_edited_on_both_sides_keeps_both_branches() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        chat(&c, "k", 1).await;
        msg(&c, "m0", "k", 1).await;
        run(&p, &c, &mut st).await;
        msg(&c, "from-computer", "k", 2).await;
        msg(&p, "from-phone", "k", 2).await;
        run(&p, &c, &mut st).await;
        assert_eq!(st.branched, 1);
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            assert_eq!(ids(db, "SELECT id FROM messages WHERE chat_id = 'k'").await, vec!["from-computer", "m0"]);
            let branch: Vec<(String, String, Option<String>)> =
                sqlx::query_as("SELECT id, title, branched_from_message_id FROM chats WHERE parent_chat_id = 'k'").fetch_all(db).await.unwrap();
            assert_eq!(branch.len(), 1);
            assert_eq!(branch[0].1, "k (this phone)");
            assert_eq!(branch[0].2.as_deref(), Some("m0"));
            let contents = ids(db, &format!("SELECT content FROM messages WHERE chat_id = '{}'", branch[0].0)).await;
            assert_eq!(contents, vec!["from-phone", "m0"]);
        }
        assert_eq!(ids(&p, "SELECT id FROM chats").await, ids(&c, "SELECT id FROM chats").await);
    }

    #[tokio::test]
    async fn later_edit_wins_with_skew_corrected() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        chat(&c, "t", 1).await;
        run(&p, &c, &mut st).await;
        sqlx::query("UPDATE chats SET title = 'phone', updated_at = 2000 WHERE id = 't'").execute(&p).await.unwrap();
        sqlx::query("UPDATE chats SET title = 'computer', updated_at = 3000 WHERE id = 't'").execute(&c).await.unwrap();
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            assert_eq!(ids(db, "SELECT title FROM chats").await, vec!["computer"]);
        }
    }

    /// A rename stamps `edited_at` only, and still beats an older change on the other side.
    #[tokio::test]
    async fn a_later_rename_wins_without_moving_the_chat() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        chat(&c, "t", 1).await;
        run(&p, &c, &mut st).await;
        sqlx::query("UPDATE chats SET title = 'computer', edited_at = 2000 WHERE id = 't'").execute(&c).await.unwrap();
        sqlx::query("UPDATE chats SET title = 'phone', edited_at = 3000 WHERE id = 't'").execute(&p).await.unwrap();
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            assert_eq!(ids(db, "SELECT title FROM chats").await, vec!["phone"]);
            assert_eq!(ids(db, "SELECT CAST(updated_at AS TEXT) FROM chats").await, vec!["1"]);
        }
    }

    async fn place(db: &SqlitePool) -> (String, i64) {
        sqlx::query_as("SELECT title, updated_at FROM chats WHERE id = 't'").fetch_one(db).await.unwrap()
    }

    /// Renamed on one side, written in on the other: the name is kept and the chat stands where its newest message puts it, on both.
    #[tokio::test]
    async fn a_renamed_chat_takes_the_place_of_its_newest_message() {
        for renamed_on_the_phone in [false, true] {
            let (p, c) = (pool().await, pool().await);
            let mut st = SyncState::default();
            chat(&c, "t", 1).await;
            run(&p, &c, &mut st).await;
            let (renamer, writer) = if renamed_on_the_phone { (&p, &c) } else { (&c, &p) };
            msg(writer, "m", "t", 2000).await;
            sqlx::query("UPDATE chats SET updated_at = 2000 WHERE id = 't'").execute(writer).await.unwrap();
            sqlx::query("UPDATE chats SET title = 'new', edited_at = 3000 WHERE id = 't'").execute(renamer).await.unwrap();
            run(&p, &c, &mut st).await;
            for db in [&p, &c] {
                assert_eq!(place(db).await, ("new".into(), 2000), "phone renamed: {renamed_on_the_phone}");
            }
            // The row the phone sends says so itself: a computer from before this writes it as it is.
            let sent = changes(&p, 0, Some(COMPUTER), i64::MAX).await.unwrap().changes;
            let row = sent.iter().find(|c| c.tbl == "chats").unwrap().row.clone().unwrap();
            assert_eq!((row["title"].clone(), row["updated_at"].clone()), (json!("new"), json!(2000)));
            run(&p, &c, &mut st).await;
            run(&p, &c, &mut st).await;
            assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back");
        }
    }

    /// Renamed first on one side, written in later on the other: both the name and the writing stay, on both, whatever the
    /// clocks say, and also when the phone is an app that sends its own row whole or the rename comes in after its pull.
    #[tokio::test]
    async fn a_rename_stays_beside_a_later_message_on_the_other_device() {
        let all = || async {
            let (p, c) = (pool().await, pool().await);
            let mut st = SyncState::default();
            chat(&c, "t", 1).await;
            run(&p, &c, &mut st).await;
            (p, c, st)
        };
        let rename = "UPDATE chats SET title = 'new', spend_limit = 70, edited_at = 2000 WHERE id = 't'";
        let write = |db: SqlitePool| async move {
            msg(&db, "m", "t", 3000).await;
            sqlx::query("UPDATE chats SET updated_at = 3000, context_summary = 'so far' WHERE id = 't'").execute(&db).await.unwrap();
        };
        let is = |db: SqlitePool| async move { sqlx::query_as::<_, (String, i64, Option<i64>, Option<String>)>("SELECT title, updated_at, spend_limit, context_summary FROM chats WHERE id = 't'").fetch_one(&db).await.unwrap() };
        let want = ("new".to_string(), 3000, Some(70), Some("so far".to_string()));

        for renamed_on_the_phone in [false, true] {
            let (p, c, mut st) = all().await;
            let (renamer, writer) = if renamed_on_the_phone { (&p, &c) } else { (&c, &p) };
            write(writer.clone()).await;
            sqlx::query(rename).execute(renamer).await.unwrap();
            run(&p, &c, &mut st).await;
            for db in [&p, &c] {
                assert_eq!(is(db.clone()).await, want, "phone renamed: {renamed_on_the_phone}");
                assert_eq!(ids(db, "SELECT id FROM messages").await, ["m"]);
            }
            run(&p, &c, &mut st).await;
            run(&p, &c, &mut st).await;
            assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back");
        }

        // The computer puts it together itself: its rename is before the phone's pull (that phone sends its row whole), or after it.
        for after_the_pull in [false, true] {
            let (p, c, mut st) = all().await;
            write(p.clone()).await;
            let mut pulled = st.remote_seq;
            sqlx::query(rename).execute(&c).await.unwrap();
            if !after_the_pull {
                pulled = head(&c).await.unwrap();
            }
            let sent = changes(&p, st.local_seq, Some(COMPUTER), i64::MAX).await.unwrap();
            apply_push(&c, sent.changes, "phone1", Some(pulled), 0).await.unwrap();
            assert_eq!(is(c.clone()).await, want, "after the pull: {after_the_pull}");
            (st.remote_seq, st.local_seq) = (pulled, sent.next);
            run(&p, &c, &mut st).await;
            assert_eq!(is(p.clone()).await, want, "after the pull: {after_the_pull}");
        }
    }

    /// Whether the model may plan by itself, set on one side while the other writes: kept on both.
    #[tokio::test]
    async fn a_chats_plan_setting_stays_beside_a_message_on_the_other_device() {
        for set_on_the_phone in [false, true] {
            let (p, c) = (pool().await, pool().await);
            let mut st = SyncState::default();
            chat(&c, "t", 1).await;
            run(&p, &c, &mut st).await;
            let (setter, writer) = if set_on_the_phone { (&p, &c) } else { (&c, &p) };
            assert!(crate::plans::set_plan_entry(setter, "t", Some("manual")).await.unwrap());
            msg(writer, "m", "t", 3000).await;
            sqlx::query("UPDATE chats SET updated_at = 3000 WHERE id = 't'").execute(writer).await.unwrap();
            run(&p, &c, &mut st).await;
            for db in [&p, &c] {
                assert_eq!(ids(db, "SELECT plan_entry || updated_at FROM chats").await, ["manual3000"], "set on the phone: {set_on_the_phone}");
            }
        }
    }

    /// Changed on both sides, each half is the later one; the phone's clock is corrected, and an app from before `edited_at` goes by whole rows.
    #[test]
    fn a_chats_halves_go_by_their_own_times() {
        let row = |edited: Option<i64>, updated: i64| json!({ "edited_at": edited, "updated_at": updated }).as_object().unwrap().clone();
        let of = |c: (Option<i64>, i64), p: (Option<i64>, i64), skew| computers_halves(&row(c.0, c.1), &row(p.0, p.1), skew);
        assert_eq!(of((Some(5), 1), (None, 9), 0), Some((true, false)));
        assert_eq!(of((None, 9), (Some(5), 1), 0), Some((false, true)));
        assert_eq!(of((Some(5), 9), (Some(5), 9), 3), None, "as they were");
        assert_eq!(of((Some(5), 9), (Some(5), 8), 0), Some((true, true)), "a half no one changed goes with the other");
        assert_eq!(of((Some(7), 9), (Some(5), 9), 0), Some((true, true)));
        assert_eq!(of((Some(105), 1), (Some(6), 9), 100), Some((false, false)), "the computer's clock is 100 ahead");
        assert_eq!(of((Some(106), 1), (Some(6), 9), 100), Some((true, false)), "a tie is the computer's");
        let mut old = row(None, 1);
        old.remove("edited_at");
        assert_eq!(computers_halves(&row(Some(5), 1), &old, 0), None);
    }

    /// A phone on an app from before `edited_at` compares `updated_at` alone, so it keeps and sends its own row.
    #[tokio::test]
    async fn an_older_phone_keeps_the_computers_later_rename() {
        for (wrote, skew, want) in [(true, 0, ("computer", 2000)), (false, 0, ("computer", 1)), (true, 1500, ("phone", 2000))] {
            let (p, c) = (pool().await, pool().await);
            let mut st = SyncState::default();
            chat(&c, "t", 1).await;
            run(&p, &c, &mut st).await;
            sqlx::query("UPDATE chats SET title = 'phone', updated_at = 2000 WHERE id = 't'").execute(&p).await.unwrap();
            if wrote {
                msg(&p, "m", "t", 2000).await;
            }
            sqlx::query("UPDATE chats SET title = 'computer', edited_at = 3000 WHERE id = 't'").execute(&c).await.unwrap();
            let pulled = head(&c).await.unwrap();
            let mut sent = changes(&p, st.local_seq, Some(COMPUTER), i64::MAX).await.unwrap().changes;
            for r in sent.iter_mut().filter(|c| c.tbl == "chats").filter_map(|c| c.row.as_mut()) {
                r.remove("edited_at");
                r.insert("asks_first".into(), json!(1));
            }
            apply_push(&c, sent, "phone1", Some(pulled), skew).await.unwrap();
            assert_eq!(place(&c).await, (want.0.to_string(), want.1), "{wrote} {skew}");
            assert_eq!(crate::triggers::restart::asks_how(&c, "t").await, Some("always"));
            let back = changes(&c, pulled, Some("phone1"), i64::MAX).await.unwrap().changes;
            assert_eq!(back.iter().any(|c| c.tbl == "chats"), want.0 == "computer", "the phone hears the name at its next pull");
        }
    }

    async fn memory(db: &SqlitePool, id: &str, scope: &str, scope_id: Option<&str>, t: i64) {
        sqlx::query("INSERT INTO memories (id, scope, scope_id, content, created_at, updated_at) VALUES (?1, ?2, ?3, ?1, ?4, ?4)")
            .bind(id).bind(scope).bind(scope_id).bind(t).execute(db).await.unwrap();
    }
    async fn plan(db: &SqlitePool, id: &str, chat: &str, t: i64) {
        sqlx::query("INSERT INTO plans (id, chat_id, steps, created_at, updated_at) VALUES (?1, ?2, '[]', ?3, ?3)")
            .bind(id).bind(chat).bind(t).execute(db).await.unwrap();
    }

    #[tokio::test]
    async fn a_computer_edit_after_the_pull_is_not_overwritten_by_the_push() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        chat(&c, "a", 1).await;
        chat(&c, "b", 1).await;
        chat(&c, "d", 1).await;
        memory(&c, "mem", "global", None, 1).await;
        run(&p, &c, &mut st).await;
        let since = st.remote_seq;
        // The phone edits four rows; the computer then edits three of them (and deletes d) before the push lands.
        sqlx::query("UPDATE chats SET title = 'phone-a', updated_at = 2000 WHERE id = 'a'").execute(&p).await.unwrap();
        sqlx::query("UPDATE chats SET title = 'phone-b', updated_at = 9000 WHERE id = 'b'").execute(&p).await.unwrap();
        sqlx::query("UPDATE chats SET title = 'phone-d', updated_at = 9000 WHERE id = 'd'").execute(&p).await.unwrap();
        sqlx::query("UPDATE memories SET content = 'phone-mem', updated_at = 2000 WHERE id = 'mem'").execute(&p).await.unwrap();
        sqlx::query("UPDATE chats SET title = 'computer-a', updated_at = 3000 WHERE id = 'a'").execute(&c).await.unwrap();
        sqlx::query("UPDATE chats SET title = 'computer-b', updated_at = 3000 WHERE id = 'b'").execute(&c).await.unwrap();
        sqlx::query("DELETE FROM chats WHERE id = 'd'").execute(&c).await.unwrap();
        let pushed = changes(&p, st.local_seq, Some(COMPUTER), i64::MAX).await.unwrap().changes;
        apply_push(&c, pushed, "phone1", Some(since), 0).await.unwrap();
        assert_eq!(ids(&c, "SELECT title FROM chats").await, vec!["computer-a", "phone-b"], "later stamp wins, d stays deleted");
        assert_eq!(ids(&c, "SELECT content FROM memories").await, vec!["phone-mem"], "untouched on the computer: the phone's edit lands");
        // A skewed clock is corrected: the phone's 2000 is 2500 computer time against the computer's 3000, so the computer still wins; at 1500 skew it loses.
        let (p2, c2) = (pool().await, pool().await);
        let mut st2 = SyncState::default();
        chat(&c2, "t", 1).await;
        run(&p2, &c2, &mut st2).await;
        sqlx::query("UPDATE chats SET title = 'phone', updated_at = 2000 WHERE id = 't'").execute(&p2).await.unwrap();
        sqlx::query("UPDATE chats SET title = 'computer', updated_at = 3000 WHERE id = 't'").execute(&c2).await.unwrap();
        let pushed = changes(&p2, st2.local_seq, Some(COMPUTER), i64::MAX).await.unwrap().changes;
        apply_push(&c2, pushed.clone(), "phone1", Some(st2.remote_seq), 500).await.unwrap();
        assert_eq!(ids(&c2, "SELECT title FROM chats").await, vec!["computer"]);
        apply_push(&c2, pushed, "phone1", Some(st2.remote_seq), 1500).await.unwrap();
        assert_eq!(ids(&c2, "SELECT title FROM chats").await, vec!["phone"]);
        // The phone then converges on the computer's version at its next sync.
        run(&p2, &c2, &mut st2).await;
        assert_eq!(ids(&p2, "SELECT title FROM chats").await, ids(&c2, "SELECT title FROM chats").await);
    }

    #[tokio::test]
    async fn plans_and_chat_memories_go_with_a_deleted_chat() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        chat(&c, "x", 1).await;
        chat(&c, "y", 1).await;
        plan(&c, "px", "x", 1).await;
        plan(&c, "py", "y", 1).await;
        memory(&c, "mx", "chat", Some("x"), 1).await;
        memory(&c, "my", "chat", Some("y"), 1).await;
        memory(&c, "mg", "global", None, 1).await;
        run(&p, &c, &mut st).await;
        assert_eq!(ids(&p, "SELECT id FROM plans").await, vec!["px", "py"]);
        // Each side deletes only the chat row; the plan and chat memory must follow on the other device.
        sqlx::query("DELETE FROM chats WHERE id = 'x'").execute(&p).await.unwrap();
        sqlx::query("DELETE FROM chats WHERE id = 'y'").execute(&c).await.unwrap();
        // The computer also edits x's memory meanwhile: the delete still wins.
        sqlx::query("UPDATE memories SET content = 'late', updated_at = 9 WHERE id = 'mx'").execute(&c).await.unwrap();
        run(&p, &c, &mut st).await;
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            assert!(ids(db, "SELECT id FROM chats").await.is_empty());
        }
        assert!(ids(&c, "SELECT id FROM plans WHERE chat_id = 'x'").await.is_empty());
        assert!(ids(&p, "SELECT id FROM plans WHERE chat_id = 'y'").await.is_empty());
        assert_eq!(ids(&c, "SELECT id FROM memories").await, vec!["mg", "my"]);
        assert_eq!(ids(&p, "SELECT id FROM memories").await, vec!["mg", "mx"]);
    }

    #[test]
    fn pushes_are_batched_by_size_and_a_huge_row_goes_alone() {
        let big = |id: &str, n: usize| {
            let mut c = row("memories", id, 1);
            c.row.as_mut().unwrap().insert("content".into(), json!("x".repeat(n)));
            c
        };
        let rows = vec![big("a", 300), big("b", 300), big("huge", 5_000), big("c", 300)];
        let b = batches(&rows, 1_000);
        let shape: Vec<Vec<&str>> = b.iter().map(|g| g.iter().map(|c| c.id.as_str()).collect()).collect();
        assert_eq!(shape, vec![vec!["a", "b"], vec!["huge"], vec!["c"]]);
        assert!(batches(&[], 10).is_empty());
    }

    async fn board(db: &SqlitePool, id: &str, items: &str, t: i64) {
        sqlx::query("INSERT INTO boards (id, title, items, pages, created_at, updated_at) VALUES (?1, ?1, ?2, '[]', ?3, ?3)")
            .bind(id).bind(items).bind(t).execute(db).await.unwrap();
    }

    #[tokio::test]
    async fn boards_sync_both_ways_and_a_delete_wins() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        board(&p, "pb", "[1]", 1).await;
        board(&c, "cb", "[2]", 1).await;
        board(&c, "gone", "[3]", 1).await;
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            assert_eq!(ids(db, "SELECT id FROM boards").await, vec!["cb", "gone", "pb"]);
        }
        // Phone deletes `gone` while the computer edits it; the delete wins on both.
        sqlx::query("DELETE FROM boards WHERE id = 'gone'").execute(&p).await.unwrap();
        sqlx::query("UPDATE boards SET items = '[4]', updated_at = 9 WHERE id = 'gone'").execute(&c).await.unwrap();
        // A one-sided edit just arrives.
        sqlx::query("UPDATE boards SET items = '[5]', updated_at = 9 WHERE id = 'cb'").execute(&c).await.unwrap();
        run(&p, &c, &mut st).await;
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            assert_eq!(ids(db, "SELECT id FROM boards").await, vec!["cb", "pb"]);
            assert_eq!(ids(db, "SELECT items FROM boards WHERE id = 'cb'").await, vec!["[5]"]);
        }
        assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back");
    }

    /// Board `b`: its name, what is on it, its revision and its time in the lists.
    async fn listed(db: &SqlitePool) -> (String, String, i64, i64) {
        sqlx::query_as("SELECT title, items, updated_at, COALESCE(drawn_at, updated_at) FROM boards WHERE id = 'b'").fetch_one(db).await.unwrap()
    }
    async fn edit_board(db: &SqlitePool, body: Value) -> i64 {
        crate::commands::boards::update(db, "b", &body).await.unwrap().updated_at
    }
    fn note() -> Value { json!([{ "t": "note", "x": 0, "y": 0, "w": 9, "h": 9, "s": "hi", "bg": "#fff" }]) }

    #[tokio::test]
    async fn a_board_renamed_on_either_device_has_its_new_name_and_its_place_on_both() {
        for on_the_phone in [false, true] {
            let (p, c) = (pool().await, pool().await);
            let mut st = SyncState::default();
            board(&c, "b", "[]", 5).await;
            run(&p, &c, &mut st).await;
            let here = if on_the_phone { &p } else { &c };
            let rev = edit_board(here, json!({ "title": "new" })).await;
            run(&p, &c, &mut st).await;
            for db in [&p, &c] { assert_eq!(listed(db).await, ("new".into(), "[]".into(), rev, 5)); }
            // Drawn on, then renamed before the next sync: up it goes, to when it was drawn on.
            let drawn = edit_board(here, json!({ "items": note() })).await;
            let rev = edit_board(here, json!({ "title": "newer" })).await;
            run(&p, &c, &mut st).await;
            for db in [&p, &c] { assert_eq!(listed(db).await, ("newer".into(), note().to_string(), rev, drawn)); }
            run(&p, &c, &mut st).await;
            run(&p, &c, &mut st).await;
            assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back");
        }
    }

    /// Both kept, as two drawings are: the computer's stays the board and the phone's is a new one beside it.
    #[tokio::test]
    async fn a_board_renamed_on_one_device_and_drawn_on_at_the_other_keeps_both() {
        for renamed_on_the_phone in [false, true] {
            let (p, c) = (pool().await, pool().await);
            let mut st = SyncState::default();
            board(&c, "b", "[]", 5).await;
            run(&p, &c, &mut st).await;
            let (renamer, drawer) = if renamed_on_the_phone { (&p, &c) } else { (&c, &p) };
            edit_board(renamer, json!({ "title": "new" })).await;
            let drawn = edit_board(drawer, json!({ "items": note() })).await;
            run(&p, &c, &mut st).await;
            run(&p, &c, &mut st).await;
            let (kept, copy) = if renamed_on_the_phone { (("b", note().to_string(), drawn), "new (this phone)[]".to_string()) } else { (("new", "[]".to_string(), 5), format!("b (this phone){}", note())) };
            for db in [&p, &c] {
                let (title, items, _, at) = listed(db).await;
                assert_eq!((title.as_str(), items, at), kept, "renamed on the phone: {renamed_on_the_phone}");
                assert_eq!(ids(db, "SELECT title || items FROM boards WHERE id != 'b' AND drawn_at IS NULL").await, vec![copy.clone()]);
            }
            assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back");
        }
    }

    /// A sync with a phone on 0.23.11: what it sends has no `drawn_at`, and it keeps none of what it gets.
    async fn run_older(p: &SqlitePool, c: &SqlitePool, st: &mut SyncState) {
        let mut sent = changes(p, st.local_seq, Some(COMPUTER), i64::MAX).await.unwrap().changes;
        for r in sent.iter_mut().filter_map(|c| c.row.as_mut()) { r.remove("drawn_at"); }
        apply_push(c, sent, "phone1", Some(st.remote_seq), 0).await.unwrap();
        st.local_seq = head(p).await.unwrap();
        run(p, c, st).await;
        sqlx::raw_sql("UPDATE sync_meta SET origin = 'computer'; UPDATE boards SET drawn_at = NULL; UPDATE sync_meta SET origin = NULL").execute(p).await.unwrap();
    }

    /// 0.23.11 doesn't know `drawn_at`: it leaves it out of what it sends and skips it in what it gets.
    #[tokio::test]
    async fn a_phone_from_before_drawn_at_neither_resets_nor_moves_a_board() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        board(&c, "b", "[]", 5).await;
        run_older(&p, &c, &mut st).await;
        edit_board(&c, json!({ "title": "computer's" })).await;
        run_older(&p, &c, &mut st).await;
        assert_eq!(ids(&p, "SELECT title FROM boards").await, vec!["computer's"], "the older phone gets the name");
        let mut now = crate::commands::now_ts() + 1000;
        for (set, moves) in [("title = 'phone''s'", false), ("paper = 'grid'", false), ("items = '[1]'", true), ("title = 'again'", false)] {
            now += 1000;
            let was = listed(&c).await.3;
            sqlx::query(&format!("UPDATE boards SET {set}, updated_at = ?1")).bind(now).execute(&p).await.unwrap();
            run_older(&p, &c, &mut st).await;
            let is = listed(&c).await;
            assert_eq!((is.2, is.3), (now, if moves { now } else { was }), "{set}");
            run_older(&p, &c, &mut st).await;
            assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back: {set}");
        }
        assert_eq!((listed(&c).await.0, listed(&c).await.1), ("again".into(), "[1]".into()));
        // Updated, it has each board where it stood there. A rename on either side then moves it on neither.
        let there = now;
        let here = listed(&c).await.3;
        for on in [&p, &c] {
            edit_board(on, json!({ "title": "last" })).await;
            run(&p, &c, &mut st).await;
            assert_eq!((listed(&p).await.3, listed(&c).await.3), (there, here));
        }
        // Drawn on, they agree again.
        edit_board(&p, json!({ "items": note() })).await;
        run(&p, &c, &mut st).await;
        assert_eq!(listed(&p).await, listed(&c).await);
    }

    #[tokio::test]
    async fn a_board_drawn_on_at_the_computer_during_a_sync_is_not_written_over_by_the_push() {
        // Whichever stroke has the later stamp, both drawings are still there.
        for (phone_t, computer_t) in [(2000, 3000), (9000, 3000)] {
            let (p, c) = (pool().await, pool().await);
            let mut st = SyncState::default();
            board(&c, "b", "[0]", 1).await;
            run(&p, &c, &mut st).await;
            let since = st.remote_seq;
            sqlx::query("UPDATE boards SET items = '[\"phone\"]', updated_at = ?1").bind(phone_t).execute(&p).await.unwrap();
            sqlx::query("UPDATE boards SET items = '[\"computer\"]', updated_at = ?1").bind(computer_t).execute(&c).await.unwrap();
            let pushed = changes(&p, st.local_seq, Some(COMPUTER), i64::MAX).await.unwrap().changes;
            apply_push(&c, pushed.clone(), "phone1", Some(since), 0).await.unwrap();
            apply_push(&c, pushed, "phone1", Some(since), 0).await.unwrap(); // a push sent twice makes one copy
            assert_eq!(ids(&c, "SELECT items FROM boards").await, vec!["[\"computer\"]", "[\"phone\"]"]);
            st.local_seq = head(&p).await.unwrap(); // what a sync that pushed would have noted
            run(&p, &c, &mut st).await;
            assert_eq!(ids(&p, "SELECT items FROM boards").await, vec!["[\"computer\"]", "[\"phone\"]"], "and the phone gets both");
        }
    }

    #[tokio::test]
    async fn a_board_drawn_on_at_the_phone_during_a_sync_is_not_written_over_by_the_pull() {
        let p = pool().await;
        board(&p, "b", "[0]", 1).await;
        let seen = head(&p).await.unwrap(); // what the sync decided from
        sqlx::query("UPDATE boards SET items = '[\"drawn meanwhile\"]', updated_at = 5").execute(&p).await.unwrap();
        let row = json!({ "id": "b", "title": "b", "items": "[\"computer\"]", "pages": "[]", "created_at": 1, "updated_at": 9 });
        let take = vec![Change { seq: 1, tbl: "boards".into(), id: "b".into(), chat_id: None, deleted: false, row: row.as_object().cloned() }];
        assert!(apply_since(&p, &take, None, Some(COMPUTER), Some(seen), &mut Default::default()).await.is_err());
        assert_eq!(ids(&p, "SELECT items FROM boards").await, vec!["[\"drawn meanwhile\"]"]);
        apply_since(&p, &take, None, Some(COMPUTER), Some(head(&p).await.unwrap()), &mut Default::default()).await.unwrap();
        assert_eq!(ids(&p, "SELECT items FROM boards").await, vec!["[\"computer\"]"]);
    }

    #[tokio::test]
    async fn a_retry_after_a_failed_sync_makes_no_second_copy() {
        let p = pool().await;
        // Boards: the same clash handled twice (the first pass failed after the copy).
        board(&p, "b", "[\"phone\"]", 5).await;
        board_copy(&p, "b", "phone1", "3").await.unwrap();
        board_copy(&p, "b", "phone1", "3").await.unwrap();
        assert_eq!(ids(&p, "SELECT id FROM boards WHERE id != 'b'").await.len(), 1);
        // Drawn on again before the retry: that goes into a copy too, not only what the first one holds.
        sqlx::query("UPDATE boards SET items = '[\"more\"]', updated_at = 6 WHERE id = 'b'").execute(&p).await.unwrap();
        board_copy(&p, "b", "phone1", "3").await.unwrap();
        assert_eq!(ids(&p, "SELECT items FROM boards WHERE id != 'b'").await, vec!["[\"more\"]", "[\"phone\"]"]);
        // Chats: same again, and the second pass still resets the chat.
        chat(&p, "k", 1).await;
        msg(&p, "m0", "k", 1).await;
        msg(&p, "from-phone", "k", 2).await;
        let theirs = vec![Change { seq: 1, tbl: "messages".into(), id: "from-computer".into(), chat_id: Some("k".into()), deleted: true, row: None }];
        branch(&p, "k", &theirs, "phone1").await.unwrap();
        let after_first = ids(&p, "SELECT id FROM messages").await;
        branch(&p, "k", &theirs, "phone1").await.unwrap();
        assert_eq!(ids(&p, "SELECT id FROM messages").await, after_first);
        assert_eq!(ids(&p, "SELECT id FROM chats WHERE parent_chat_id = 'k'").await.len(), 1);
    }

    #[tokio::test]
    async fn a_board_edited_on_both_sides_keeps_the_computers_and_copies_the_phones() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        board(&c, "b", "[0]", 1).await;
        run(&p, &c, &mut st).await;
        sqlx::query("UPDATE boards SET items = '[\"phone\"]', updated_at = 5 WHERE id = 'b'").execute(&p).await.unwrap();
        sqlx::query("UPDATE boards SET items = '[\"computer\"]', updated_at = 3 WHERE id = 'b'").execute(&c).await.unwrap();
        run(&p, &c, &mut st).await;
        assert_eq!(st.branched, 1);
        run(&p, &c, &mut st).await;
        assert_eq!(st.pulled + st.pushed, 0);
        for db in [&p, &c] {
            assert_eq!(ids(db, "SELECT items FROM boards WHERE id = 'b'").await, vec!["[\"computer\"]"]);
            assert_eq!(ids(db, "SELECT title || items FROM boards WHERE id != 'b'").await, vec!["b (this phone)[\"phone\"]"]);
        }
        // The same change on both sides is no clash.
        sqlx::query("UPDATE boards SET items = '[7]', updated_at = 20 WHERE id = 'b'").execute(&p).await.unwrap();
        sqlx::query("UPDATE boards SET items = '[7]', updated_at = 21 WHERE id = 'b'").execute(&c).await.unwrap();
        run(&p, &c, &mut st).await;
        assert_eq!(st.branched, 0);
    }

    #[tokio::test]
    async fn a_boards_pictures_travel_inline_and_are_kept_beside_it_on_arrival() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        let pic = format!("data:image/png;base64,{}", "Q".repeat(50_000));
        let items = json!([{ "t": "image", "x": 0, "y": 0, "w": 1, "h": 1, "src": pic }, { "t": "stroke", "c": "ink", "w": 2, "p": [0, 0, 0.5] }]);
        let b = crate::commands::boards::create(&p, &json!({ "title": "Pics", "items": items })).await.unwrap();
        // What goes over the wire has the picture inline: an older app on the other end can show it.
        let page = changes(&p, 0, None, 100).await.unwrap();
        let row = page.changes.iter().find(|ch| ch.tbl == "boards").unwrap().row.as_ref().unwrap();
        assert!(row["items"].as_str().unwrap().contains(&pic));
        run(&p, &c, &mut st).await;
        let kept: String = sqlx::query_scalar("SELECT items FROM boards WHERE id = ?").bind(&b.id).fetch_one(&c).await.unwrap();
        assert!(kept.contains("blob:") && kept.len() < 1000, "beside the board on the computer too: {kept}");
        assert_eq!(ids(&c, "SELECT hash FROM board_blobs").await.len(), 1);
        assert_eq!(crate::commands::boards::get(&c, &b.id).await.unwrap().items.unwrap(), items);
        // Nothing comes back: the move on arrival was the other device's own write.
        run(&p, &c, &mut st).await;
        assert_eq!(st.pulled + st.pushed, 0);
    }

    #[tokio::test]
    async fn board_versions_and_audio_stay_put_and_a_huge_board_is_not_sent() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        board(&p, "b", "[1]", 1).await;
        sqlx::query("INSERT INTO board_versions (id, board_id, created_at, items) VALUES ('v', 'b', 1, '[]')").execute(&p).await.unwrap();
        sqlx::query("INSERT INTO board_audio (board_id, mime, ms, src, created_at) VALUES ('b', 'audio/webm', 1, 'x', 1)").execute(&p).await.unwrap();
        board(&p, "huge", &"x".repeat(board_max() + 1), 1).await;
        board(&p, "full", &"\"".repeat(crate::commands::boards::MAX_STROKES_BYTES), 1).await; // the most a board may hold, all of it doubled on the way
        run(&p, &c, &mut st).await;
        assert_eq!(ids(&c, "SELECT id FROM boards ORDER BY id").await, vec!["b", "full"]);
        assert!(ids(&c, "SELECT id FROM board_versions").await.is_empty());
        assert!(ids(&c, "SELECT board_id FROM board_audio").await.is_empty());
    }

    #[tokio::test]
    async fn a_board_whose_pictures_beside_it_are_huge_is_not_sent() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        let h = "a".repeat(64);
        board(&p, "pics", &format!("[{{\"t\":\"image\",\"x\":0,\"y\":0,\"w\":1,\"h\":1,\"src\":\"blob:{h}\"}}]"), 1).await;
        sqlx::query("INSERT INTO board_blobs (board_id, hash, data) VALUES ('pics', ?1, ?2)").bind(&h).bind("Q".repeat(board_max() + 1)).execute(&p).await.unwrap();
        board(&p, "small", "[1]", 1).await;
        run(&p, &c, &mut st).await;
        assert_eq!(ids(&c, "SELECT id FROM boards ORDER BY id").await, vec!["small"]);
    }

    fn row(tbl: &str, id: &str, updated: i64) -> Change {
        let mut m = Map::new();
        m.insert("id".into(), json!(id));
        m.insert("updated_at".into(), json!(updated));
        Change { seq: 1, tbl: tbl.into(), id: id.into(), chat_id: None, deleted: false, row: Some(m) }
    }

    #[test]
    fn clock_skew_is_corrected_before_comparing() {
        // The computer's clock runs 10 s fast: its edit stamped 105 s happened at 95 s phone time.
        let remote = vec![row("memories", "m", 105_000)];
        let local = [row("memories", "m", 100_000)];
        assert!(resolve(remote.clone(), &local, 10_000).0.is_empty(), "the phone's later edit wins");
        assert_eq!(resolve(remote, &local, 0).0.len(), 1, "without skew the computer's stamp is later");
    }

    #[test]
    fn a_delete_wins_both_ways() {
        let mut gone = row("memories", "m", 1);
        gone.deleted = true;
        gone.row = None;
        assert_eq!(resolve(vec![gone.clone()], &[row("memories", "m", 9)], 0).0.len(), 1);
        assert!(resolve(vec![row("memories", "m", 9)], &[gone], 0).0.is_empty());
    }

    #[test]
    fn error_text_hides_urls_and_names_a_refused_token() {
        let t = error_text("the computer answered 401 Unauthorized");
        assert!(t.contains("Pair it again"));
        let u = error_text("http error: couldn't connect to http://x:9/api/sync/changes?since=3: Connection refused");
        assert!(u.contains("same network") && !u.contains("http"));
    }

    async fn goal_with_card(db: &SqlitePool) {
        sqlx::query("INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, created_at, updated_at) VALUES ('g', 'G', 'd', '/x', 'main', 'goal/g', 1, 1)")
            .execute(db).await.unwrap();
        sqlx::query("INSERT INTO goal_cards (id, goal_id, kind, title, created_at) VALUES ('c', 'g', 'item', 'Card', 1)").execute(db).await.unwrap();
    }
    async fn answer(db: &SqlitePool, rating: i64, at: i64) {
        sqlx::query("UPDATE goal_cards SET rating = ?1, ticked = 1, comment = 'c', answered_at = ?2 WHERE id = 'c'").bind(rating).bind(at).execute(db).await.unwrap();
    }

    #[tokio::test]
    async fn a_card_answered_on_the_phone_reaches_the_computer_and_is_fed_back() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        goal_with_card(&c).await;
        run(&p, &c, &mut st).await;
        assert_eq!(ids(&p, "SELECT id FROM goal_cards").await, vec!["c"]);
        sqlx::query("UPDATE goal_cards SET fed_back_at = 5 WHERE id = 'c'").execute(&c).await.unwrap();
        answer(&p, 8, 100).await;
        // The phone also edits the goal itself: that must not come back.
        sqlx::query("UPDATE goals SET title = 'hacked' WHERE id = 'g'").execute(&p).await.unwrap();
        run(&p, &c, &mut st).await;
        let row: (Option<i64>, bool, Option<i64>) = sqlx::query_as("SELECT rating, ticked, fed_back_at FROM goal_cards WHERE id = 'c'").fetch_one(&c).await.unwrap();
        assert_eq!(row, (Some(8), true, None), "stored as answer_card does: fed_back_at cleared");
        assert_eq!(ids(&c, "SELECT title FROM goals").await, vec!["G"]);
    }

    #[tokio::test]
    async fn a_card_answered_on_the_computer_meanwhile_wins_when_later() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        goal_with_card(&c).await;
        run(&p, &c, &mut st).await;
        answer(&p, 3, 100).await;
        answer(&c, 9, 200).await;
        run(&p, &c, &mut st).await;
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            let r: Option<i64> = sqlx::query_scalar("SELECT rating FROM goal_cards WHERE id = 'c'").fetch_one(db).await.unwrap();
            assert_eq!(r, Some(9));
        }
        // And a later phone answer beats an earlier computer one.
        answer(&c, 2, 300).await;
        run(&p, &c, &mut st).await;
        answer(&p, 7, 400).await;
        answer(&c, 1, 350).await;
        run(&p, &c, &mut st).await;
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            let r: Option<i64> = sqlx::query_scalar("SELECT rating FROM goal_cards WHERE id = 'c'").fetch_one(db).await.unwrap();
            assert_eq!(r, Some(7));
        }
    }

    /// A chat's log row can be older than its parent's: it still hangs under it on the other device.
    #[tokio::test]
    async fn a_branch_older_in_the_log_than_its_parent_stays_a_branch() {
        for on_the_phone in [false, true] {
            let (p, c) = (pool().await, pool().await);
            let mut st = SyncState::default();
            let from = if on_the_phone { &p } else { &c };
            for id in ["root", "kid", "grandkid"] {
                chat(from, id, 1).await;
            }
            sqlx::raw_sql("UPDATE chats SET parent_chat_id = 'kid' WHERE id = 'grandkid'; UPDATE chats SET parent_chat_id = 'root' WHERE id = 'kid'; UPDATE chats SET updated_at = 5 WHERE id = 'root'").execute(from).await.unwrap();
            run(&p, &c, &mut st).await;
            for db in [&p, &c] {
                assert_eq!(ids(db, "SELECT id || ' < ' || COALESCE(parent_chat_id, '') FROM chats").await, ["grandkid < kid", "kid < root", "root < "], "written on the phone: {on_the_phone}");
            }
        }
    }

    /// The other device has it as it was before it grew: drawn on there, that is a board beside it, not one over it.
    #[tokio::test]
    async fn a_board_too_big_to_send_is_not_written_over_by_the_other_devices_old_copy() {
        for big_on_the_phone in [false, true] {
            let (p, c) = (pool().await, pool().await);
            let mut st = SyncState::default();
            board(&c, "b", "[0]", 1).await;
            run(&p, &c, &mut st).await;
            let (big, other) = if big_on_the_phone { (&p, &c) } else { (&c, &p) };
            let h = "a".repeat(64);
            let full = format!(r#"[{{"t":"image","x":0,"y":0,"w":1,"h":1,"src":"blob:{h}"}}]"#);
            sqlx::query("INSERT INTO board_blobs (board_id, hash, data) VALUES ('b', ?1, ?2)").bind(&h).bind("Q".repeat(board_max() + 1)).execute(big).await.unwrap();
            sqlx::query("UPDATE boards SET items = ?1, updated_at = 2").bind(&full).execute(big).await.unwrap();
            run(&p, &c, &mut st).await;
            assert_eq!(ids(other, "SELECT items FROM boards").await, ["[0]"], "not sent");
            for (n, drawn) in [(3, "[\"one\"]"), (4, "[\"two\"]")] {
                sqlx::query("UPDATE boards SET items = ?1, updated_at = ?2 WHERE id = 'b'").bind(drawn).bind(n).execute(other).await.unwrap();
                run(&p, &c, &mut st).await;
                run(&p, &c, &mut st).await;
                assert_eq!(ids(big, "SELECT items FROM boards").await, [drawn.to_string(), full.clone()], "big on the phone: {big_on_the_phone}");
            }
            run(&p, &c, &mut st).await;
            assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back");
        }
    }

    /// A board joined from a friend is the host's: what the phone drew on its copy would go at the host's next change.
    #[tokio::test]
    async fn what_the_phone_draws_on_a_joined_board_is_kept_beside_it() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        board(&c, "b", "[1]", 1).await;
        sqlx::query("INSERT INTO joined_boards (board_id, host, guest_id, name, created_at) VALUES ('b', 'http://127.0.0.1:1', 'g', 'me', 1)").execute(&c).await.unwrap();
        run(&p, &c, &mut st).await;
        sqlx::query("UPDATE boards SET items = '[\"phone\"]', updated_at = 9").execute(&p).await.unwrap();
        run(&p, &c, &mut st).await;
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            assert_eq!(ids(db, "SELECT items FROM boards").await, ["[\"phone\"]", "[1]"]);
            assert_eq!(ids(db, "SELECT items FROM boards WHERE id = 'b'").await, ["[1]"], "the host's stays the board");
        }
        run(&p, &c, &mut st).await;
        assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back");
    }

    /// A push that arrived, though the phone never heard so: the same words are on both sides, which is no clash.
    #[tokio::test]
    async fn a_sync_cut_off_after_its_push_makes_no_copy_of_the_chat() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        chat(&c, "k", 1).await;
        msg(&c, "m0", "k", 1).await;
        run(&p, &c, &mut st).await;
        msg(&p, "mine", "k", 2).await;
        let sent = changes(&p, st.local_seq, Some(COMPUTER), i64::MAX).await.unwrap().changes;
        apply_push(&c, sent, "phone1", Some(st.remote_seq), 0).await.unwrap();
        msg(&c, "answer", "k", 3).await;
        run(&p, &c, &mut st).await;
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            assert_eq!(ids(db, "SELECT id FROM chats").await, ["k"], "no copy");
            assert_eq!(ids(db, "SELECT id FROM messages").await, ["answer", "m0", "mine"]);
        }
    }

    /// A phone whose clock is five minutes off, either way: a row has the same times on both devices, however often it goes over,
    /// and a push whose answer got lost is still known for the same words. So times are compared with the skew, never moved by it.
    #[tokio::test]
    async fn a_phones_wrong_clock_moves_no_row_and_doubles_nothing() {
        for skew in [300_000, -300_000] {
            SKEW.set(skew);
            let (p, c) = (pool().await, pool().await);
            let mut st = SyncState::default();
            let phone = |at: i64| at - skew; // what its clock says then
            chat(&c, "k", 1_000_000).await;
            msg(&c, "m0", "k", 1_000_000).await;
            run(&p, &c, &mut st).await;
            msg(&p, "mine", "k", phone(1_060_000)).await;
            let sent = changes(&p, st.local_seq, Some(COMPUTER), i64::MAX).await.unwrap().changes;
            apply_push(&c, sent, "phone1", Some(st.remote_seq), skew).await.unwrap();
            msg(&c, "answer", "k", 1_120_000).await;
            for round in 0..4 {
                run(&p, &c, &mut st).await;
                let rows = "SELECT id || ' ' || content || ' ' || created_at FROM messages";
                assert_eq!(ids(&p, rows).await, ids(&c, rows).await);
                assert!(ids(&c, rows).await.contains(&format!("mine {} {}", if round > 1 { "edited" } else { "mine" }, phone(1_060_000))));
                assert_eq!(ids(&p, "SELECT id || ' ' || updated_at FROM chats").await, ids(&c, "SELECT id || ' ' || updated_at FROM chats").await);
                assert_eq!(ids(&c, "SELECT id FROM chats").await, ["k"], "no copy");
                if round == 1 {
                    sqlx::query("UPDATE messages SET content = 'edited' WHERE id = 'mine'").execute(&c).await.unwrap();
                }
            }
            run(&p, &c, &mut st).await;
            assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back");
        }
        SKEW.set(0);
    }

    /// What a user attaches is in the message itself, so it goes along whole, both ways. Its second copy on disk stays.
    #[tokio::test]
    async fn what_was_attached_to_a_message_goes_with_it() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        let page = "A".repeat(3 << 20);
        let content = |who: &str| json!([
            { "type": "text", "text": who },
            { "type": "image_url", "image_url": { "url": "data:image/png;base64,iVBOR" } },
            { "type": "hidden_text", "text": "[Attached PDF: plan.pdf — 1 pages follow as images]" },
            { "type": "hidden_image", "image_url": { "url": format!("data:image/jpeg;base64,{page}") } },
            { "type": "hidden_text", "text": "File: notes.txt\n```\nwalrus\n```" },
        ]).to_string();
        for (db, id) in [(&p, "phone"), (&c, "computer")] {
            chat(db, id, 1).await;
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, ?1, 'user', ?2, 1)").bind(id).bind(content(id)).execute(db).await.unwrap();
            sqlx::query("INSERT INTO attachments (id, chat_id, file_name, file_type, storage_path, created_at) VALUES (?1, ?1, 'plan.pdf', 'pdf', '/plan', 1)").bind(id).execute(db).await.unwrap();
        }
        run(&p, &c, &mut st).await;
        for (db, own) in [(&p, "phone"), (&c, "computer")] {
            for id in ["phone", "computer"] {
                let got: String = sqlx::query_scalar("SELECT content FROM messages WHERE id = ?1").bind(id).fetch_one(db).await.unwrap();
                assert!(got == content(id), "{id} on the {own}");
            }
            assert_eq!(ids(db, "SELECT id FROM attachments").await, [own]);
        }
    }

    /// The zone that wrote an answer is on one device only: the answer is still the same one.
    #[tokio::test]
    async fn an_answer_by_a_zone_the_other_device_lacks_is_the_same_answer() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        chat(&c, "k", 1).await;
        run(&p, &c, &mut st).await;
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Z', 'm', 1, 1)").execute(&p).await.unwrap();
        msg(&p, "said", "k", 2).await;
        sqlx::query("UPDATE messages SET zone_id = 'z' WHERE id = 'said'").execute(&p).await.unwrap();
        let sent = changes(&p, st.local_seq, Some(COMPUTER), i64::MAX).await.unwrap().changes;
        apply_push(&c, sent, "phone1", Some(st.remote_seq), 0).await.unwrap();
        msg(&c, "next", "k", 3).await;
        run(&p, &c, &mut st).await;
        assert_eq!(ids(&p, "SELECT id FROM chats").await, ["k"], "no copy");
        assert_eq!(ids(&p, "SELECT zone_id FROM messages WHERE id = 'said'").await, ["z"]);
        assert_eq!(ids(&c, "SELECT zone_id FROM messages WHERE id = 'said'").await, ["z"], "beside the chat's own there too");

        // From an app that knows no such zone and says so.
        let mut old = changes(&p, 0, None, i64::MAX).await.unwrap().changes.into_iter().find(|m| m.id == "said").unwrap();
        old.row.as_mut().unwrap().insert("zone_id".into(), Value::Null);
        apply_push(&c, vec![old], "phone0", None, 0).await.unwrap();
        assert_eq!(ids(&c, "SELECT zone_id FROM messages WHERE id = 'said'").await, ["z"]);
    }

    /// Migration 801 on one device: the other learns whose the answer was, also when both wrote in the chat, and no copy is made.
    #[tokio::test]
    async fn an_answer_put_back_beside_the_chats_own_is_so_on_the_other_device() {
        for (on_phone, written) in [(false, false), (false, true), (true, false), (true, true)] {
            let (p, c) = (pool().await, pool().await);
            let mut st = SyncState::default();
            chat(&c, "k", 1).await;
            msg(&c, "said", "k", 2).await;
            run(&p, &c, &mut st).await;
            let (here, there) = if on_phone { (&p, &c) } else { (&c, &p) };
            sqlx::query("UPDATE messages SET zone_id = 'gone' WHERE id = 'said'").execute(here).await.unwrap();
            if written {
                msg(there, "next", "k", 3).await;
            }
            for _ in 0..2 {
                run(&p, &c, &mut st).await;
                for db in [&p, &c] {
                    assert_eq!(ids(db, "SELECT zone_id FROM messages WHERE id = 'said'").await, ["gone"], "on the phone: {on_phone}, written in: {written}");
                    assert_eq!(ids(db, "SELECT id FROM chats").await, ["k"], "no copy");
                    assert_eq!(ids(db, "SELECT id FROM messages").await.len(), 1 + usize::from(written));
                }
            }
            // An app from before says it is the chat's own: ours stays.
            let mut old = changes(there, 0, None, i64::MAX).await.unwrap().changes.into_iter().find(|m| m.id == "said").unwrap();
            old.row.as_mut().unwrap().insert("zone_id".into(), Value::Null);
            apply(here, &[old], Some("old")).await.unwrap();
            assert_eq!(ids(here, "SELECT zone_id FROM messages WHERE id = 'said'").await, ["gone"]);
        }
    }

    /// Written on after a sync that stopped half way through making the copy: that goes into a copy as well.
    #[tokio::test]
    async fn words_written_before_a_retry_are_in_the_copy_too() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        chat(&c, "k", 1).await;
        run(&p, &c, &mut st).await;
        msg(&p, "one", "k", 2).await;
        msg(&c, "theirs", "k", 2).await;
        // The app was closed between the copy and the rest.
        let theirs = chat_rows(&c, "k").await.unwrap();
        sqlx::raw_sql("CREATE TRIGGER stop BEFORE DELETE ON messages BEGIN SELECT RAISE(ABORT, 'closed'); END").execute(&p).await.unwrap();
        assert!(branch(&p, "k", &theirs, "phone1").await.is_err());
        sqlx::raw_sql("DROP TRIGGER stop").execute(&p).await.unwrap();
        msg(&p, "two", "k", 3).await;
        run(&p, &c, &mut st).await;
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            let all = ids(db, "SELECT content FROM messages").await;
            assert!(["one", "two", "theirs"].iter().all(|w| all.contains(&w.to_string())), "{all:?}");
        }
    }

    /// The chat went, or was locked, between the computer's two answers: what is here is not emptied for it.
    #[tokio::test]
    async fn a_chat_gone_from_the_computer_while_syncing_keeps_its_words_here() {
        let p = pool().await;
        chat(&p, "k", 1).await;
        msg(&p, "mine", "k", 1).await;
        let _ = branch(&p, "k", &[], "phone1").await;
        assert_eq!(ids(&p, "SELECT id FROM messages WHERE chat_id = 'k'").await, ["mine"]);
        assert_eq!(ids(&p, "SELECT id FROM chats").await, ["k"]);
    }

    #[tokio::test]
    async fn a_phone_paired_again_gets_all_of_a_new_computer_and_nothing_twice_of_the_old_one() {
        let (p, c, other) = (pool().await, pool().await, pool().await);
        let mut st = SyncState::default();
        chat(&c, "k", 1).await;
        msg(&c, "m0", "k", 1).await;
        run(&p, &c, &mut st).await;
        msg(&p, "mine", "k", 2).await;
        chat(&p, "phones", 2).await;
        run(&p, &c, &mut st).await;
        msg(&c, "answer", "k", 3).await;
        run(&p, &c, &mut st).await;
        // The same computer, under a new id: everything it has is here.
        sync_with(&p, &Peer::Db(c.clone()), "phone2", &mut st).await.unwrap();
        sync_with(&p, &Peer::Db(c.clone()), "phone2", &mut st).await.unwrap();
        for db in [&p, &c] {
            assert_eq!(ids(db, "SELECT id FROM chats").await, ["k", "phones"]);
            assert_eq!(ids(db, "SELECT id FROM messages").await, ["answer", "m0", "mine"]);
        }
        assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back");
        // Another one, whose own log starts at 1 as well.
        chat(&other, "others", 1).await;
        sync_with(&p, &Peer::Db(other.clone()), "phone3", &mut st).await.unwrap();
        assert_eq!(ids(&p, "SELECT id FROM chats").await, ["k", "others", "phones"]);
        assert!(ids(&other, "SELECT id FROM chats").await.contains(&"phones".to_string()));
    }

    /// A database in a file, which can be copied (`VACUUM INTO` can't from memory).
    async fn on_disk(dir: &tempfile::TempDir, from: Option<&SqlitePool>) -> SqlitePool {
        let file = dir.path().join(uuid::Uuid::new_v4().to_string());
        if let Some(db) = from {
            sqlx::query("VACUUM INTO ?1").bind(file.display().to_string()).execute(db).await.unwrap();
        }
        let opts = sqlx::sqlite::SqliteConnectOptions::new().filename(&file).create_if_missing(true).foreign_keys(true);
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect_with(opts).await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        db
    }

    const CHATS: &str = "SELECT id FROM chats";
    const MESSAGES: &str = "SELECT id FROM messages";

    /// A phone and a computer in step; the computer's data as it was before "since", "m1" and the later drawing; and the phone's state.
    async fn went_back() -> (SqlitePool, SqlitePool, SyncState, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let (p, c) = (pool().await, on_disk(&dir, None).await);
        let mut st = SyncState::default();
        chat(&c, "k", 1).await;
        chat(&c, "other", 1).await;
        msg(&c, "m0", "k", 1).await;
        sqlx::raw_sql("INSERT INTO boards (id, title, items, created_at, updated_at) VALUES ('b', 'Plan', '[\"old\"]', 1, 1); INSERT INTO memories (id, scope, content, created_at, updated_at) VALUES ('mem', 'global', 'old', 1, 1)").execute(&c).await.unwrap();
        chat(&p, "phones", 1).await;
        run(&p, &c, &mut st).await;
        let earlier = on_disk(&dir, Some(&c)).await;
        chat(&c, "since", 2).await;
        msg(&c, "s1", "since", 2).await;
        msg(&c, "m1", "k", 2).await;
        sqlx::raw_sql("UPDATE boards SET items = '[\"new\"]', updated_at = 9; UPDATE memories SET content = 'new', updated_at = 9; UPDATE chats SET updated_at = 2 WHERE id = 'k'").execute(&c).await.unwrap();
        run(&p, &c, &mut st).await;
        msg(&p, "p1", "since", 3).await; // the phone's own, sent and lost there too
        run(&p, &c, &mut st).await;
        assert!(st.held.is_empty() && !st.ask && st.went_back.is_none());
        (p, earlier, st, dir)
    }

    /// Before the answer nothing newer goes over or is written over, also by the older app's own later rows; the rest syncs on.
    #[tokio::test]
    async fn what_a_computer_that_went_back_lost_waits_for_the_users_yes() {
        let (p, c, mut st, _dir) = went_back().await;
        for i in 0..30 {
            chat(&c, &format!("new{i}"), 5).await; // used since: its log is longer than it was
        }
        msg(&p, "p2", "since", 4).await;
        chat(&p, "phones2", 4).await;
        for _ in 0..2 {
            run(&p, &c, &mut st).await;
            assert!(st.ask);
            assert_eq!(st.held.iter().map(String::as_str).collect::<Vec<_>>(), ["boards|b", "chats|k", "chats|since", "memories|mem"]);
            assert_eq!(ids(&c, MESSAGES).await, ["m0"]);
            assert_eq!(ids(&p, MESSAGES).await, ["m0", "m1", "p1", "p2", "s1"]);
            assert_eq!(ids(&p, "SELECT items FROM boards UNION SELECT content FROM memories").await, ["[\"new\"]", "new"]);
            assert!(!ids(&c, CHATS).await.contains(&"since".into()));
            assert!(ids(&c, CHATS).await.contains(&"phones2".into()) && ids(&p, CHATS).await.contains(&"new29".into()));
        }
        // Yes. Only the phone had anything newer in these, so nothing is doubled.
        (st.give, st.ask) = (true, false);
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            assert_eq!(ids(db, MESSAGES).await, ["m0", "m1", "p1", "p2", "s1"]);
            assert_eq!(ids(db, CHATS).await.len(), 35);
            assert_eq!(ids(db, "SELECT items FROM boards UNION SELECT content FROM memories").await, ["[\"new\"]", "new"]);
        }
        assert_eq!(st.branched, 0);
        for _ in 0..2 {
            run(&p, &c, &mut st).await; // the first brings a chat's time up to its last message's
        }
        assert_eq!((st.pulled + st.pushed + st.branched, st.held.len(), st.ask, st.give), (0, 0, false, false), "nothing echoes back");
    }

    /// Written in on both sides after it went back: both are kept, on both devices.
    #[tokio::test]
    async fn giving_back_keeps_both_where_both_wrote() {
        let (p, c, mut st, _dir) = went_back().await;
        msg(&c, "after", "k", 20).await;
        sqlx::raw_sql("UPDATE boards SET items = '[\"after\"]', updated_at = 20").execute(&c).await.unwrap();
        run(&p, &c, &mut st).await;
        assert!(st.ask && ids(&p, MESSAGES).await.iter().all(|m| m != "after"));
        (st.give, st.ask) = (true, false);
        for _ in 0..3 {
            run(&p, &c, &mut st).await;
        }
        for db in [&p, &c] {
            assert_eq!(ids(db, "SELECT id FROM messages WHERE chat_id = 'k'").await, ["after", "m0"]);
            assert_eq!(ids(db, "SELECT m.content FROM messages m JOIN chats c ON c.id = m.chat_id WHERE c.title = 'k (this phone)'").await, ["m0", "m1"]);
            assert_eq!(ids(db, "SELECT title || items FROM boards").await, ["Plan (this phone)[\"new\"]", "Plan[\"after\"]"]);
        }
        assert_eq!(st.pulled + st.pushed + st.branched, 0);
    }

    /// No: it stays on the phone alone, whatever is written in it, until they say otherwise.
    #[tokio::test]
    async fn what_the_user_keeps_on_the_phone_stays_there() {
        let (p, c, mut st, _dir) = went_back().await;
        run(&p, &c, &mut st).await;
        save_state(&p, &st).await;
        super::answer(&p, false).await.unwrap();
        let mut st = load_state(&p).await;
        assert_eq!(take_answer(&p, &mut st).await.as_deref(), Some("false"));
        msg(&p, "p3", "since", 5).await;
        msg(&c, "c3", "k", 5).await;
        chat(&c, "more", 5).await;
        run(&p, &c, &mut st).await;
        assert!(!st.ask && !st.held.is_empty());
        assert_eq!((ids(&c, MESSAGES).await, ids(&p, "SELECT id FROM chats WHERE id = 'more'").await.len()), (vec!["c3".to_string(), "m0".into()], 1));
        // Deleted on the phone: that goes over as ever.
        sqlx::query("DELETE FROM chats WHERE id = 'k'").execute(&p).await.unwrap();
        run(&p, &c, &mut st).await;
        assert!(!ids(&c, CHATS).await.contains(&"k".into()));
        st.give = true;
        run(&p, &c, &mut st).await;
        assert_eq!(ids(&c, MESSAGES).await, ["p1", "p3", "s1"]);
        assert!(super::answer(&pool().await, true).await.is_err(), "nothing to give back");
    }

    /// Back a version and updated again before the two met: as new an app as before, and a longer log.
    #[tokio::test]
    async fn a_computer_that_went_back_and_was_updated_again_is_noticed() {
        let (p, c, mut st, _dir) = went_back().await;
        for i in 0..30 {
            chat(&c, &format!("new{i}"), 5).await;
        }
        assert!(head(&c).await.unwrap() > st.remote_seq && schema() == st.schemas.1);
        run(&p, &c, &mut st).await;
        assert!(st.ask);
        // One from before the marks can't be told so, and is not asked for one.
        let mut old = SyncState { mark: None, ..st.clone() };
        old.went_back = None;
        run(&p, &c, &mut old).await;
        assert!(old.mark.is_some());
    }

    /// An older app on the computer: it says so itself, and what it lost still waits.
    #[tokio::test]
    async fn a_computer_with_an_older_app_is_noticed() {
        let (p, c, mut st, _dir) = went_back().await;
        for i in 0..30 {
            chat(&c, &format!("new{i}"), 5).await;
        }
        (st.mark, st.schemas.1) = (None, st.schemas.1 + 1);
        run(&p, &c, &mut st).await;
        assert!(st.ask && st.held.contains("chats|since"));
    }

    /// The copy was put back for a chat deleted since: the phone's old delete doesn't take it again.
    #[tokio::test]
    async fn a_chat_that_came_back_with_the_earlier_copy_stays() {
        let (p, c, mut st, _dir) = went_back().await;
        let mut now = st.clone();
        now.held.clear();
        sqlx::query("DELETE FROM chats WHERE id = 'other'").execute(&p).await.unwrap();
        let (seq, sent) = (now.remote_seq, on_disk(&_dir, Some(&c)).await);
        // Sent to the computer as it was, before it went back.
        set_mark(&sent, "phone1", now.mark.as_deref().unwrap()).await.unwrap();
        now.remote_seq = head(&sent).await.unwrap();
        run(&p, &sent, &mut now).await;
        assert!(!ids(&sent, CHATS).await.contains(&"other".into()));
        now.remote_seq = seq;
        st = now;
        run(&p, &c, &mut st).await;
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            assert!(ids(db, CHATS).await.contains(&"other".into()));
        }
    }

    /// Its database was put back from an earlier copy: its log is shorter than what this phone has read.
    #[tokio::test]
    async fn a_computer_put_back_to_an_earlier_copy_is_read_from_the_start() {
        let (p, c, earlier) = (pool().await, pool().await, pool().await);
        let mut st = SyncState::default();
        for db in [&c, &earlier] {
            chat(db, "k", 1).await;
        }
        for i in 0..9 {
            msg(&c, &format!("m{i}"), "k", i).await;
        }
        chat(&p, "phones", 1).await;
        run(&p, &c, &mut st).await;
        chat(&earlier, "new", 5).await;
        run(&p, &earlier, &mut st).await;
        assert!(ids(&p, "SELECT id FROM chats").await.contains(&"new".to_string()));
        assert_eq!(ids(&earlier, "SELECT id FROM chats").await, ["k", "new"], "the phone's own waits for the user's yes");
        (st.ask, st.give) = (false, true);
        run(&p, &earlier, &mut st).await;
        assert_eq!(ids(&earlier, "SELECT id FROM chats").await, ["k", "new", "phones"]);
        run(&p, &earlier, &mut st).await;
        assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back");
    }

    /// Changed here while the sync ran: the other side's older row doesn't go over it.
    #[tokio::test]
    async fn what_changes_here_during_a_sync_is_not_written_over() {
        let p = pool().await;
        memory(&p, "m", "global", None, 1).await;
        let seen = head(&p).await.unwrap();
        sqlx::query("UPDATE memories SET content = 'said meanwhile', updated_at = 5").execute(&p).await.unwrap();
        let mut theirs = row("memories", "m", 3);
        theirs.row.as_mut().unwrap().extend(json!({ "scope": "global", "content": "theirs", "created_at": 1 }).as_object().unwrap().clone());
        apply_since(&p, &[theirs.clone()], None, Some(COMPUTER), Some(seen), &mut Default::default()).await.unwrap();
        assert_eq!(ids(&p, "SELECT content FROM memories").await, ["said meanwhile"]);
        apply_since(&p, &[theirs], None, Some(COMPUTER), Some(head(&p).await.unwrap()), &mut Default::default()).await.unwrap();
        assert_eq!(ids(&p, "SELECT content FROM memories").await, ["theirs"]);
    }

    /// A row that can't be read is not a deleted one.
    #[tokio::test]
    async fn a_row_that_cannot_be_read_is_not_deleted_on_the_other_device() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        board(&c, "b", "[1]", 1).await;
        chat(&c, "k", 1).await;
        run(&p, &c, &mut st).await;
        sqlx::query("UPDATE boards SET unit_scale = 9e999").execute(&c).await.unwrap();
        chat(&c, "k2", 1).await;
        run(&p, &c, &mut st).await;
        assert_eq!(ids(&p, "SELECT id FROM boards").await, ["b"]);
        assert_eq!(ids(&p, "SELECT id FROM chats").await, ["k", "k2"], "and the rest goes on");
    }

    /// A chat encrypted after the page was begun: what is encrypted stays here, the rest goes.
    #[tokio::test]
    async fn an_encrypted_value_is_never_sent() {
        let c = pool().await;
        chat(&c, "free", 1).await;
        msg(&c, "plain", "free", 1).await;
        msg(&c, "shut", "free", 2).await;
        sqlx::query("UPDATE messages SET content = 'mzenc:v1:AAAA' WHERE id = 'shut'").execute(&c).await.unwrap();
        let page = changes(&c, 0, None, PAGE).await.unwrap();
        let sent: Vec<&str> = page.changes.iter().filter(|c| c.tbl == "messages").map(|c| c.id.as_str()).collect();
        assert_eq!(sent, ["plain"], "nor is it sent as deleted");
        assert!(!serde_json::to_string(&page).unwrap().contains("mzenc"));
    }

    #[tokio::test]
    async fn a_page_of_big_boards_is_cut_short_and_nothing_is_left_out() {
        let c = pool().await;
        for i in 0..6 {
            board(&c, &format!("b{i}"), &format!("[\"{}\"]", "x".repeat(6 << 20)), 1).await;
        }
        let (mut since, mut got, mut pages) = (0, Vec::new(), 0);
        loop {
            let page = changes(&c, since, None, PAGE).await.unwrap();
            assert!(serde_json::to_string(&page).unwrap().len() < 24 << 20);
            got.extend(page.changes.iter().map(|c| c.id.clone()));
            since = page.next;
            pages += 1;
            if !page.more { break; }
        }
        assert_eq!(got, ["b0", "b1", "b2", "b3", "b4", "b5"]);
        assert!(pages > 1);
    }

    /// A computer that takes the call and never answers.
    #[tokio::test]
    async fn a_computer_that_never_answers_ends_the_sync() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let peer = Peer::Http { base, token: "t".into(), http: reqwest::Client::new() };
        let ended = tokio::time::timeout(std::time::Duration::from_secs(20), peer.pull(0, "phone1", None, false)).await;
        assert!(ended.expect("still waiting").is_err());
    }

    /// Taken for the computer's yes, what the phone had changed was counted as sent.
    #[tokio::test]
    async fn a_hotels_page_is_not_the_computers_yes() {
        let base = crate::error::bad_net::behind(crate::error::bad_net::Net::Hotel).await;
        let peer = Peer::Http { base, token: "t".into(), http: reqwest::Client::new() };
        for e in [peer.push("phone1", &[], 0, 0, None).await.err(), peer.pull(0, "phone1", None, false).await.err(), peer.marks().await.err()] {
            assert!(error_text(&e.expect("taken for an answer").to_string()).contains("sign in to it first"));
        }
    }

    /// The same answer sent again (a sync cut off after it) is not new to the goal's lead.
    #[tokio::test]
    async fn a_card_answer_sent_twice_is_told_once() {
        let c = pool().await;
        goal_with_card(&c).await;
        let mut sent = changes(&c, 0, None, 99).await.unwrap().changes.into_iter().find(|r| r.tbl == "goal_cards").unwrap();
        sent.row.as_mut().unwrap().extend(json!({ "rating": 8, "ticked": 1, "answered_at": 100 }).as_object().unwrap().clone());
        apply_push(&c, vec![sent.clone()], "phone1", Some(99), 50).await.unwrap();
        sqlx::query("UPDATE goal_cards SET fed_back_at = 200").execute(&c).await.unwrap();
        apply_push(&c, vec![sent], "phone1", Some(99), 50).await.unwrap();
        assert_eq!(ids(&c, "SELECT CAST(fed_back_at AS TEXT) FROM goal_cards").await, ["200"]);
    }

    /// Only a phone sends its chats to a computer: a setting alone never makes this app do it.
    #[tokio::test]
    async fn a_computer_never_syncs_as_a_phone() {
        let db = pool().await;
        sqlx::query("INSERT INTO settings (key, value) VALUES ('sync_peer', '{\"baseUrl\":\"http://127.0.0.1:1\",\"token\":\"t\",\"id\":\"i\"}')").execute(&db).await.unwrap();
        assert!(gate(&db).await.is_err());
        crate::util::TEST_PHONE.set(true);
        assert!(gate(&db).await.is_ok());
        crate::util::TEST_PHONE.set(false);
    }

    /// A phone's clock 40 ms behind: its later answer has the very time of the one given on the computer.
    #[tokio::test]
    async fn a_later_card_answer_with_the_same_time_is_not_taken_for_the_one_here() {
        let c = pool().await;
        goal_with_card(&c).await;
        answer(&c, 3, 100).await;
        let mut sent = changes(&c, 0, None, 99).await.unwrap().changes.into_iter().find(|r| r.tbl == "goal_cards").unwrap();
        sent.row.as_mut().unwrap().insert("rating".into(), json!(8));
        let rating = || async { ids(&c, "SELECT CAST(rating AS TEXT) FROM goal_cards").await };
        apply_push(&c, vec![sent.clone()], "phone1", Some(99), 0).await.unwrap();
        assert_eq!(rating().await, ["3"], "the same moment: the computer's");
        apply_push(&c, vec![sent], "phone1", Some(99), 40).await.unwrap();
        assert_eq!(rating().await, ["8"]);
    }

    /// Forgotten, or sync switched off, in the middle of one: it ends there, and the rest comes when it is on again, once.
    #[tokio::test]
    async fn a_sync_ends_when_its_computer_is_forgotten_and_goes_on_later() {
        // Both in files, as they are: a cut may close a connection, and what is only in memory would be gone with it.
        let dir = std::env::temp_dir().join(format!("mz-cut-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let kept = |name: &str| {
            let opts = sqlx::sqlite::SqliteConnectOptions::new().filename(dir.join(name)).create_if_missing(true).foreign_keys(true);
            async { let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect_with(opts).await.unwrap(); crate::db::MIGRATOR.run(&db).await.unwrap(); db }
        };
        let (p, c) = (kept("phone").await, kept("computer").await);
        crate::util::TEST_PHONE.set(true);
        let pair = |v: &'static str| sqlx::query("INSERT INTO settings (key, value) VALUES ('sync_peer', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value").bind(v).execute(&p);
        pair(r#"{"baseUrl":"http://127.0.0.1:1","token":"t","id":"phone1"}"#).await.unwrap();
        let paired = gate(&p).await.unwrap();
        let still = tokio::time::timeout(std::time::Duration::from_millis(1200), called_off(&p, &paired));
        assert!(still.await.is_err(), "nothing changed: it goes on");
        chat(&c, "k", 1).await;
        sqlx::query("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2500) INSERT INTO messages (id, chat_id, role, content, created_at) SELECT 'm' || i, 'k', 'user', 'x', i FROM n").execute(&c).await.unwrap();
        chat(&p, "own", 2).await;
        msg(&p, "mine", "own", 2).await;
        let mut st = SyncState::default();
        let peer = Peer::Db(c.clone());
        // Cut at every kind of moment: each time as far as it got, and never half a write.
        for ms in [1, 5, 20, 40, 80, 120] {
            tokio::select! { _ = sync_with(&p, &peer, "phone1", &mut st) => {}, _ = tokio::time::sleep(std::time::Duration::from_millis(ms)) => {} }
            assert_eq!(ids(&p, "SELECT IFNULL(origin, '-') FROM sync_meta").await, ["-"], "what is written here next is this phone's own");
        }
        pair("").await.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), called_off(&p, &paired)).await.expect("still syncing with a computer that was forgotten");
        run(&p, &c, &mut st).await;
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            assert_eq!(ids(db, "SELECT CAST(COUNT(*) AS TEXT) FROM messages").await, ["2501"]);
            assert_eq!(ids(db, "SELECT id FROM chats").await, ["k", "own"], "no copy");
        }
        p.close().await;
        c.close().await;
        let _ = std::fs::remove_dir_all(&dir);
        crate::util::TEST_PHONE.set(false);
    }

    /// Moved to another time on one device: it reminds again on the other, which had shown it.
    #[tokio::test]
    async fn a_reminder_moved_on_the_other_device_reminds_here_again() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        sqlx::query("INSERT INTO reminders (id, title, due_at, created_at, updated_at) VALUES ('r', 'Tea', 5, 1, 1)").execute(&c).await.unwrap();
        run(&p, &c, &mut st).await;
        sqlx::query("INSERT INTO reminders_fired VALUES ('r', 6)").execute(&p).await.unwrap();
        crate::reminders::update(&c, "r", &json!({ "title": "Green tea" })).await.unwrap();
        run(&p, &c, &mut st).await;
        assert_eq!(ids(&p, "SELECT reminder_id FROM reminders_fired").await, ["r"], "shown once");
        crate::reminders::update(&c, "r", &json!({ "dueAt": 50 })).await.unwrap();
        run(&p, &c, &mut st).await;
        assert!(ids(&p, "SELECT reminder_id FROM reminders_fired").await.is_empty());
    }

    #[tokio::test]
    async fn a_big_pull_is_written_in_parts_and_carries_on_where_it_stopped() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        chat(&c, "k", 1).await;
        sqlx::query("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2500) INSERT INTO messages (id, chat_id, role, content, created_at) SELECT 'm' || i, 'k', 'user', 'x', i FROM n").execute(&c).await.unwrap();
        sqlx::raw_sql("CREATE TRIGGER stop BEFORE INSERT ON messages WHEN NEW.id = 'm2400' BEGIN SELECT RAISE(ABORT, 'closed'); END").execute(&p).await.unwrap();
        assert!(sync_with(&p, &Peer::Db(c.clone()), "phone1", &mut st).await.is_err());
        assert_eq!(ids(&p, "SELECT id FROM messages").await.len(), 2 * PART, "what came before");
        sqlx::raw_sql("DROP TRIGGER stop").execute(&p).await.unwrap();
        run(&p, &c, &mut st).await;
        assert_eq!(ids(&p, "SELECT id FROM messages").await.len(), 2500);
        run(&p, &c, &mut st).await;
        run(&p, &c, &mut st).await;
        assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back");
    }

    /// Set aside on disk while the rest came: what is deleted later in the same pull stays deleted, a card and a reminder find
    /// their board, an archived chat stays archived, and what the phone wrote in the same chat is still told apart.
    #[tokio::test]
    async fn what_a_pull_sets_aside_goes_in_as_if_it_had_been_held_all_along() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        for id in ["both", "calm", "away"] { chat(&c, id, 1).await; }
        msg(&c, "b0", "both", 1).await;
        board(&c, "old", "[1]", 1).await;
        run(&p, &c, &mut st).await;
        msg(&p, "b-phone", "both", 5).await;
        msg(&c, "b-computer", "both", 6).await;
        for i in 0..1200 { msg(&c, &format!("m{i}"), "calm", 10 + i).await; }
        msg(&c, "late", "away", 7).await;
        board(&c, "new", "[2]", 8).await;
        sqlx::raw_sql(
            "INSERT INTO reminders (id, title, due_at, board_id, created_at, updated_at) VALUES ('r', 'Tea', 5, 'new', 1, 1);
             DELETE FROM messages WHERE id = 'm7'; DELETE FROM boards WHERE id = 'old'; UPDATE chats SET archived_at = 9 WHERE id = 'away';",
        ).execute(&c).await.unwrap();
        run(&p, &c, &mut st).await;
        assert_eq!((st.branched, st.boards.len()), (1, 2));
        run(&p, &c, &mut st).await;
        for db in [&p, &c] {
            assert_eq!(ids(db, "SELECT CAST(COUNT(*) AS TEXT) FROM messages WHERE chat_id = 'calm'").await, ["1199"]);
            assert_eq!(ids(db, "SELECT id FROM messages WHERE chat_id = 'both'").await, ["b-computer", "b0"]);
            assert_eq!(ids(db, "SELECT m.content FROM messages m JOIN chats c ON c.id = m.chat_id WHERE c.title = 'both (this phone)'").await, ["b-phone", "b0"]);
            assert_eq!(ids(db, "SELECT id || board_id FROM reminders").await, ["rnew"]);
            assert_eq!(ids(db, "SELECT id FROM boards").await, ["new"]);
            assert_eq!(ids(db, "SELECT id FROM chats WHERE archived_at IS NOT NULL").await, ["away"]);
        }
        run(&p, &c, &mut st).await;
        assert_eq!(st.pulled + st.pushed + st.branched, 0, "nothing echoes back");
    }

    /// The file a pull is set aside in has no name while it is used, so nothing of it can be left.
    #[cfg(unix)]
    #[tokio::test]
    async fn what_is_set_aside_leaves_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let (p, c) = (on_disk(&dir, None).await, pool().await);
        chat(&c, "k", 1).await;
        msg(&c, "m", "k", 1).await;
        let names = || std::fs::read_dir(dir.path()).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).filter(|n| n.contains("sync-pull")).collect::<Vec<_>>();
        let mut a = Aside::new(&p).await.unwrap();
        a.put(&mut changes(&c, 0, None, 99).await.unwrap().changes).unwrap();
        assert!(names().is_empty(), "{:?}", names());
        assert_eq!(a.parts("messages").unwrap().map(|r| r.unwrap().len()).sum::<usize>(), 1);
        let mut st = SyncState::default();
        run(&p, &c, &mut st).await;
        assert_eq!((ids(&p, "SELECT id FROM messages").await.len(), names().len()), (1, 0));
    }

    /// A chat deleted with Undo still on offer keeps only itself out of a sync: what else is written in that minute goes over.
    #[tokio::test]
    async fn what_hangs_on_a_chat_being_deleted_still_syncs() {
        for writer_is_phone in [false, true] {
            let (p, c) = (pool().await, pool().await);
            let mut st = SyncState::default();
            chat(&c, "k", 1).await;
            run(&p, &c, &mut st).await;
            let from = if writer_is_phone { &p } else { &c };
            sqlx::raw_sql(
                "INSERT INTO chats (id, title, parent_chat_id, created_at, updated_at) VALUES ('branch', 'b', 'k', 2, 2);
                 INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m1', 'branch', 'user', 'x', 2);
                 INSERT INTO memories (id, scope, content, origin_chat_id, created_at, updated_at) VALUES ('from', 'global', 'x', 'k', 2, 2);",
            )
            .execute(from)
            .await
            .unwrap();
            msg(from, "own", "k", 2).await;
            if !writer_is_phone {
                sqlx::raw_sql(
                    "INSERT INTO goals (id, title, description, folder, base_branch, goal_branch, lead_chat_id, created_at, updated_at) VALUES ('g', 't', 'd', '', '', '', 'k', 0, 0);
                     INSERT INTO goal_items (id, goal_id, position, title, chat_id, created_at, updated_at) VALUES ('i', 'g', 1, 't', 'k', 0, 0);
                     INSERT INTO goal_cards (id, goal_id, kind, title, body, created_at) VALUES ('card', 'g', 'note', 't', 'b', 0);",
                )
                .execute(&c)
                .await
                .unwrap();
            }
            sqlx::query("UPDATE chats SET deleting_at = 5 WHERE id = 'k'").execute(&c).await.unwrap();
            run(&p, &c, &mut st).await;
            sqlx::query("DELETE FROM chats WHERE id = 'k'").execute(&c).await.unwrap();
            run(&p, &c, &mut st).await;
            for db in [&p, &c] {
                assert_eq!(ids(db, CHATS).await, ["branch"], "phone wrote: {writer_is_phone}");
                assert_eq!(ids(db, MESSAGES).await, ["m1"], "phone wrote: {writer_is_phone}");
                assert_eq!(ids(db, "SELECT id FROM memories").await, ["from"], "phone wrote: {writer_is_phone}");
                assert_eq!(ids(db, "SELECT id FROM goals UNION SELECT id FROM goal_items UNION SELECT id FROM goal_cards").await.len(), if writer_is_phone { 0 } else { 3 });
            }
        }
    }

    /// Deleted a moment ago is said of a chat on one device: a row read just then doesn't delete it on the other.
    #[tokio::test]
    async fn the_mark_of_a_deleted_chat_stays_on_its_device() {
        let (p, c) = (pool().await, pool().await);
        chat(&c, "k", 1).await;
        let mut rows = changes(&c, 0, None, 9).await.unwrap().changes;
        rows[0].row.as_mut().unwrap().insert("deleting_at".into(), json!(5));
        apply(&p, &rows, Some(COMPUTER)).await.unwrap();
        assert_eq!(ids(&p, "SELECT id FROM chats WHERE deleting_at IS NULL").await, ["k"]);
    }

    /// The computer took the last push, and the phone's connection was gone before it heard so: nothing went back.
    #[tokio::test]
    async fn an_answer_that_got_lost_is_not_a_computer_that_went_back() {
        let (p, c) = (pool().await, pool().await);
        let mut st = SyncState::default();
        chat(&c, "k", 1).await;
        msg(&c, "m", "k", 1).await;
        run(&p, &c, &mut st).await;
        msg(&p, "mine", "k", 2).await;
        let before = st.clone();
        run(&p, &c, &mut st).await;
        st = SyncState { remote_seq: st.remote_seq, ..before };
        sqlx::query("UPDATE messages SET content = 'the rest of the answer' WHERE id = 'm'").execute(&c).await.unwrap();
        run(&p, &c, &mut st).await;
        assert!(!st.ask && st.held.is_empty(), "{:?}", st.held);
        assert_eq!(ids(&p, "SELECT content FROM messages").await, ["mine", "the rest of the answer"]);
    }
}
