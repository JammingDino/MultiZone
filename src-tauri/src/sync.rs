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
//! - Any other row changed on both sides: the later `updated_at` wins, with the
//!   computer's clock corrected by the measured skew; a tie goes to the computer.
//! - Locked chats, providers, keys, zones and projects stay on their device;
//!   a chat's zone/project link is kept where it exists and left empty where not.

use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

/// Synced tables, in the order rows are applied (parents first).
pub const TABLES: &[&str] = &["tags", "chats", "messages", "chat_tags", "memories", "plans"];
/// On the phone, the origin of rows written from the computer.
pub const COMPUTER: &str = "computer";
const PAGE: i64 = 500;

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
}

fn known(tbl: &str) -> AppResult<()> {
    if TABLES.contains(&tbl) { Ok(()) } else { Err(AppError::Invalid(format!("'{tbl}' is not synced"))) }
}

/// (name, is primary key, not null), primary key columns in key order.
async fn columns(db: &SqlitePool, tbl: &str) -> AppResult<Vec<(String, i64, bool)>> {
    known(tbl)?;
    Ok(sqlx::query_as("SELECT name, pk, \"notnull\" FROM pragma_table_info(?1)").bind(tbl).fetch_all(db).await?)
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
    Ok(q.fetch_optional(db).await?.and_then(|s| serde_json::from_str(&s).ok()))
}

async fn locked_chats(db: &SqlitePool) -> AppResult<HashSet<String>> {
    let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM chats WHERE lock_kind IS NOT NULL").fetch_all(db).await?;
    Ok(ids.into_iter().collect())
}

async fn to_changes(db: &SqlitePool, log: Vec<(i64, String, String, Option<String>, bool)>) -> AppResult<Vec<Change>> {
    let locked = locked_chats(db).await?;
    let mut cols = HashMap::new();
    for t in TABLES {
        cols.insert(*t, columns(db, t).await?);
    }
    let mut out = Vec::new();
    for (seq, tbl, id, chat_id, deleted) in log {
        let chat = if tbl == "chats" { Some(&id) } else { chat_id.as_ref() };
        // Locked chats stay on their device: their rows are sealed with its keys.
        if !deleted && chat.is_some_and(|c| locked.contains(c)) {
            continue;
        }
        let Some(c) = cols.get(tbl.as_str()) else { continue };
        let row = if deleted { None } else { row_json(db, &tbl, c, &id).await? };
        let deleted = row.is_none();
        out.push(Change { seq, tbl, id, chat_id, deleted, row });
    }
    Ok(out)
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
        None => since,
    };
    Ok(Page { changes: to_changes(db, log).await?, next, more, now: crate::commands::now_ts() })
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

#[cfg(test)]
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

/// Write changes as they are, in one transaction, logged as made by `origin`
/// (None: by this device, so they are pushed like its own). Returns how many
/// rows changed. Unknown tables and columns (a peer on another version) are
/// skipped.
pub async fn apply(db: &SqlitePool, changes: &[Change], origin: Option<&str>) -> AppResult<usize> {
    let mut sorted: Vec<&Change> = changes.iter().filter(|c| TABLES.contains(&c.tbl.as_str())).collect();
    sorted.sort_by_key(|c| (TABLES.iter().position(|t| *t == c.tbl), c.seq));
    let mut info: HashMap<String, (Vec<(String, i64, bool)>, Vec<(String, String)>)> = HashMap::new();
    for t in TABLES {
        let fks: Vec<(String, String)> =
            sqlx::query_as("SELECT \"from\", \"table\" FROM pragma_foreign_key_list(?1)").bind(*t).fetch_all(db).await?;
        info.insert(t.to_string(), (columns(db, t).await?, fks));
    }
    let mut tx = db.begin().await?;
    // The triggers read this; inside our write transaction no other writer sees it.
    sqlx::query("UPDATE sync_meta SET origin = ?1 WHERE id = 1").bind(origin).execute(&mut *tx).await?;
    let mut n = 0;
    for c in sorted {
        let (cols, fks) = &info[&c.tbl];
        let pk = pk_cols(cols);
        let parts: Vec<&str> = c.id.split('|').collect();
        if parts.len() != pk.len() {
            continue;
        }
        let tbl = &c.tbl;
        let row = match (&c.row, c.deleted) {
            (Some(r), false) => r,
            _ => {
                let sql = format!("DELETE FROM {tbl} WHERE {}", pk_where(&pk));
                let mut q = sqlx::query(&sql);
                for p in &parts {
                    q = q.bind(*p);
                }
                n += q.execute(&mut *tx).await?.rows_affected() as usize;
                continue;
            }
        };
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
        let set: Vec<String> = names
            .iter()
            .filter(|c| !pk.iter().any(|p| p == *c))
            .map(|c| format!("\"{c}\" = excluded.\"{c}\""))
            .collect();
        let conflict = if set.is_empty() { "DO NOTHING".to_string() } else { format!("DO UPDATE SET {}", set.join(", ")) };
        let sql = format!(
            "INSERT INTO {tbl} ({}) VALUES ({}) ON CONFLICT({}) {conflict}",
            names.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(", "),
            (1..=names.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", "),
            pk.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(", "),
        );
        let mut q = sqlx::query(&sql);
        for v in &vals {
            q = bind_json(q, v);
        }
        n += q.execute(&mut *tx).await?.rows_affected() as usize;
    }
    sqlx::query("UPDATE sync_meta SET origin = NULL WHERE id = 1").execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(n)
}

fn updated(c: &Change) -> Option<i64> {
    c.row.as_ref()?.get("updated_at")?.as_i64()
}

fn chat_of(c: &Change) -> Option<&str> {
    if c.tbl == "chats" { Some(&c.id) } else { c.chat_id.as_deref() }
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
                Some(l) => match (updated(r), updated(l)) {
                    (Some(ru), Some(lu)) => ru - skew_ms >= lu,
                    _ => true,
                },
                None => true,
            }
        })
        .collect();
    (take, both)
}

/// The computer, as the phone sees it. `Db` stands in for it in tests.
pub enum Peer {
    Http { base: String, token: String, http: reqwest::Client },
    #[cfg(test)]
    Db(SqlitePool),
}

impl Peer {
    async fn pull(&self, since: i64, me: &str, chat: Option<&str>) -> AppResult<Page> {
        match self {
            Peer::Http { base, token, http } => {
                let mut req = http.get(format!("{base}/api/sync/changes")).bearer_auth(token);
                req = match chat {
                    Some(c) => req.query(&[("chat", c)]),
                    None => req.query(&[("since", since.to_string()), ("exclude", me.into()), ("limit", PAGE.to_string())]),
                };
                let res = req.send().await?;
                if !res.status().is_success() {
                    return Err(AppError::Other(format!("the computer answered {}", res.status())));
                }
                Ok(res.json().await?)
            }
            #[cfg(test)]
            Peer::Db(db) => match chat {
                Some(c) => Ok(Page { changes: chat_rows(db, c).await?, next: 0, more: false, now: crate::commands::now_ts() }),
                None => changes(db, since, Some(me), PAGE).await,
            },
        }
    }

    async fn push(&self, me: &str, changes: &[Change]) -> AppResult<()> {
        match self {
            Peer::Http { base, token, http } => {
                let res = http
                    .post(format!("{base}/api/sync/apply"))
                    .bearer_auth(token)
                    .json(&json!({ "origin": me, "changes": changes }))
                    .send()
                    .await?;
                if !res.status().is_success() {
                    return Err(AppError::Other(format!("the computer refused the changes ({})", res.status())));
                }
                Ok(())
            }
            #[cfg(test)]
            Peer::Db(db) => apply(db, changes, Some(me)).await.map(|_| ()),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SyncState {
    pub remote_seq: i64,
    pub local_seq: i64,
    pub last_ok: Option<i64>,
    pub last_attempt: Option<i64>,
    pub last_error: Option<String>,
    pub pulled: usize,
    pub pushed: usize,
    pub branched: usize,
}

/// One sync. `me` is this phone's id on the computer. Updates `st` in place.
pub async fn sync_with(db: &SqlitePool, peer: &Peer, me: &str, st: &mut SyncState) -> AppResult<()> {
    // Pull everything first: a chat row can sort after its messages across pages.
    let mut remote = Vec::new();
    let mut since = st.remote_seq;
    let mut skew;
    loop {
        let sent = crate::commands::now_ts();
        let page = peer.pull(since, me, None).await?;
        skew = page.now - (sent + crate::commands::now_ts()) / 2;
        remote.extend(page.changes);
        since = page.next;
        if !page.more {
            break;
        }
    }
    let mine = changes(db, st.local_seq, Some(COMPUTER), i64::MAX).await?.changes;
    let (take, both) = resolve(remote, &mine, skew);
    for chat in &both {
        let theirs = peer.pull(0, me, Some(chat)).await?.changes;
        branch(db, chat, &theirs).await?;
    }
    st.pulled = apply(db, &take, Some(COMPUTER)).await?;
    st.branched = both.len();
    st.remote_seq = since;

    let page = changes(db, st.local_seq, Some(COMPUTER), i64::MAX).await?;
    let mut out = page.changes;
    out.sort_by_key(|c| (TABLES.iter().position(|t| *t == c.tbl), c.seq));
    // shortcut: chunks by size for axum's 2 MB body limit; a single row over it fails the sync.
    let mut chunk = Vec::new();
    let mut size = 0;
    for c in out.iter() {
        size += serde_json::to_string(c).map(|s| s.len()).unwrap_or(0);
        chunk.push(c.clone());
        if size > 1_000_000 {
            peer.push(me, &chunk).await?;
            chunk.clear();
            size = 0;
        }
    }
    if !chunk.is_empty() {
        peer.push(me, &chunk).await?;
    }
    st.pushed = out.len();
    st.local_seq = page.next;
    Ok(())
}

/// A chat changed on both sides: copy this device's version into a branch
/// (logged as ours, so it is pushed), then make the chat the computer's.
async fn branch(db: &SqlitePool, chat: &str, theirs: &[Change]) -> AppResult<()> {
    let ours = chat_rows(db, chat).await?;
    let their_ids: HashSet<&str> = theirs.iter().map(|c| c.id.as_str()).collect();
    let fork_at = ours.iter().rev().find(|c| c.tbl == "messages" && their_ids.contains(c.id.as_str())).map(|c| c.id.clone());
    let new_chat = crate::commands::new_id();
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
                crate::commands::new_id()
            };
            row.insert("id".into(), json!(id));
            Some(Change { seq: c.seq, tbl: c.tbl.clone(), id, chat_id: Some(new_chat.clone()), deleted: false, row: Some(row) })
        })
        .collect();
    apply(db, &copy, None).await?;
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

/// What Settings → Phone & remote shows: the state, whether a sync is running,
/// and `blocked` (why it does not sync) when it cannot.
pub async fn status(db: &SqlitePool) -> Value {
    let st = load_state(db).await;
    let mut v = serde_json::to_value(&st).unwrap_or_default();
    v["running"] = json!(RUNNING.load(Ordering::SeqCst));
    v["blocked"] = json!(gate(db).await.err());
    v
}

/// Sync now, unless one is running or this device does not sync. Never errors:
/// a failure is recorded in the status.
pub async fn run_now(app: &tauri::AppHandle) -> Value {
    use tauri::{Emitter, Manager};
    let state = app.state::<crate::state::AppState>();
    let db = state.db.clone();
    if let Ok((base, token, me)) = gate(&db).await {
        if !RUNNING.swap(true, Ordering::SeqCst) {
            let mut st = load_state(&db).await;
            st.last_attempt = Some(crate::commands::now_ts());
            let peer = Peer::Http { base, token, http: state.http.clone() };
            match sync_with(&db, &peer, &me, &mut st).await {
                Ok(()) => {
                    st.last_ok = st.last_attempt;
                    st.last_error = None;
                }
                Err(e) => st.last_error = Some(format!("Could not reach the computer: {e}")),
            }
            save_state(&db, &st).await;
            RUNNING.store(false, Ordering::SeqCst);
            if st.pulled + st.branched > 0 {
                let _ = app.emit("chats-changed", json!({}));
            }
            let _ = app.emit("sync-status", json!({}));
        }
    }
    status(&db).await
}

/// Sync in the background (start, reconnect, after a turn). Never blocks.
pub fn kick(app: &tauri::AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        run_now(&app).await;
    });
}

#[tauri::command]
pub async fn sync_now(app: tauri::AppHandle) -> AppResult<Value> {
    Ok(run_now(&app).await)
}

#[tauri::command]
pub async fn sync_status(state: tauri::State<'_, crate::state::AppState>) -> AppResult<Value> {
    Ok(status(&state.db).await)
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
