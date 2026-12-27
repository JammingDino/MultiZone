//! Email in Everything (docs/SECOND_BRAIN.md, phase 3). Off for every mailbox
//! until the user opts it in (`brain_mail_sources`). A mailbox is an IMAP
//! automation's account or the Google sign-in; this module only reuses their
//! connections and keychain secrets. Mail is fetched in small batches on the
//! brain's 30 s pass, kept as text in `brain_mail`, and indexed by
//! `brain::index_one` as kind `email`.

use crate::commands::{new_id, now_ts};
use crate::error::{AppError, AppResult};
use crate::triggers::{imap, mail};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::SqlitePool;

/// Messages fetched per mailbox per pass; a big backlog takes several passes.
const BATCH: usize = 40;
/// Gmail ids listed per pass (newest first), among which the unseen are fetched.
const GMAIL_WINDOW: usize = 300;

/// A message ready to store.
#[derive(Debug, Clone, PartialEq)]
pub struct Mail {
    pub ext_id: String,
    pub subject: String,
    pub sender: String,
    pub recipients: String,
    pub at: i64,
    pub body: String,
    pub attachments: Vec<(String, String)>,
    /// A list or newsletter mailing (its sender is not a person).
    pub bulk: bool,
}

/// A raw message as what is indexed: headers, body, small attachments' text.
pub fn extract(ext_id: String, raw: &[u8]) -> Mail {
    let m = mail::parse(raw);
    let s = |k: &str| m[k].as_str().unwrap_or("").to_string();
    let at = chrono::DateTime::parse_from_rfc2822(s("date").split('(').next().unwrap_or("").trim()).map(|d| d.timestamp_millis()).unwrap_or_else(|_| now_ts());
    Mail { ext_id, subject: s("subject"), sender: s("from"), recipients: s("to"), at, body: s("body"), attachments: mail::attachment_texts(raw), bulk: m["bulk"].as_bool().unwrap_or(false) }
}

/// The text the index sees for one message.
pub fn indexed_text(subject: &str, sender: &str, recipients: &str, at: i64, body: &str, attachments: &[(String, String)]) -> String {
    let day = chrono::DateTime::from_timestamp_millis(at).map(|d| d.with_timezone(&chrono::Local).format("%a %d %b %Y").to_string()).unwrap_or_default();
    let mut t = format!("Email from {sender} to {recipients}, {day}. Subject: {subject}\n\n{body}");
    for (name, text) in attachments {
        t.push_str(&format!("\n\nAttachment {name}:\n{text}"));
    }
    t
}

/// Whether a message is wanted: not older than the source's "from date".
pub fn wanted(at: i64, from_date: Option<i64>) -> bool {
    from_date.map_or(true, |f| at >= f)
}

/// IMAP's `SINCE` day (`01-Dec-2026`), or empty for no limit. A day early: the server counts
/// days in its own time zone, and `wanted` drops what is too old.
fn since(from_date: Option<i64>) -> String {
    from_date.and_then(chrono::DateTime::from_timestamp_millis).map(|d| (d - chrono::Duration::days(1)).format("%d-%b-%Y").to_string()).unwrap_or_default()
}

#[derive(Debug, sqlx::FromRow)]
struct Source {
    id: String,
    folder: Option<String>,
    from_date: Option<i64>,
    state: String,
}

// ── opt-in ───────────────────────────────────────────────────────────────────

/// The mailboxes that could be opted in (each IMAP automation's account, and
/// Google once connected) with their opt-in settings and how much is indexed.
pub async fn sources(db: &SqlitePool) -> AppResult<Value> {
    let mut out = Vec::new();
    let triggers: Vec<(String, String, String)> = sqlx::query_as("SELECT id, name, config FROM triggers WHERE kind = 'imap' ORDER BY created_at").fetch_all(db).await?;
    for (tid, name, config) in triggers {
        let c: Value = serde_json::from_str(&config).unwrap_or_default();
        let label = format!("{} ({})", c["username"].as_str().unwrap_or("mailbox"), c["host"].as_str().unwrap_or(""));
        out.push(json!({ "id": format!("imap:{tid}"), "kind": "imap", "label": label, "via": name, "defaultFolder": c["folder"].as_str().filter(|f| !f.is_empty()).unwrap_or("INBOX") }));
    }
    let g = crate::google::status(db).await?;
    if g["connected"].as_bool() == Some(true) {
        out.push(json!({ "id": "gmail", "kind": "gmail", "label": format!("Gmail ({})", g["email"].as_str().unwrap_or("connected")), "via": "Google", "defaultFolder": "" }));
    }
    // Opted in, and since disconnected (its automation deleted, Google signed out): still listed, so it can be taken out.
    let on: Vec<String> = sqlx::query_scalar("SELECT id FROM brain_mail_sources WHERE enabled = 1 ORDER BY id").fetch_all(db).await?;
    for id in on {
        if !out.iter().any(|o| o["id"] == id.as_str()) {
            let kind = if id == "gmail" { "gmail" } else { "imap" };
            let label = if id == "gmail" { "Gmail (signed out)" } else { "Removed mailbox" };
            out.push(json!({ "id": id, "kind": kind, "label": label, "via": "no longer connected", "defaultFolder": "" }));
        }
    }
    for o in out.iter_mut() {
        let id = o["id"].as_str().unwrap_or("").to_string();
        let row: Option<(i64, Option<String>, Option<i64>, i64, Option<String>, Option<i64>)> =
            sqlx::query_as("SELECT enabled, folder, from_date, facts, error, synced_at FROM brain_mail_sources WHERE id = ?1").bind(&id).fetch_optional(db).await?;
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM brain_mail WHERE source_id = ?1").bind(&id).fetch_one(db).await?;
        let (enabled, folder, from, facts, error, synced) = row.unwrap_or((0, None, None, 0, None, None));
        o["enabled"] = json!(enabled != 0);
        o["folder"] = json!(folder);
        o["fromDate"] = json!(from);
        o["facts"] = json!(facts != 0);
        o["error"] = json!(error);
        o["syncedAt"] = json!(synced);
        o["indexed"] = json!(count);
    }
    Ok(json!(out))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SourceInput {
    pub id: String,
    pub enabled: bool,
    pub folder: Option<String>,
    pub from_date: Option<i64>,
    pub facts: bool,
}

impl Default for SourceInput {
    fn default() -> Self {
        SourceInput { id: String::new(), enabled: false, folder: None, from_date: None, facts: false }
    }
}

/// Opt a mailbox in or out, or change its filter. Out removes its mail from
/// the index, the read view and the facts at once. A changed folder or date
/// starts it over (the index follows the filter).
pub async fn set_source(db: &SqlitePool, i: &SourceInput) -> AppResult<()> {
    let known = sources(db).await?;
    if !known.as_array().is_some_and(|a| a.iter().any(|s| s["id"] == i.id.as_str())) {
        return Err(AppError::Invalid(format!("no connected mailbox {}", i.id)));
    }
    let folder = i.folder.as_deref().map(str::trim).filter(|f| !f.is_empty());
    let old: Option<(Option<String>, Option<i64>, bool)> = sqlx::query_as("SELECT folder, from_date, facts FROM brain_mail_sources WHERE id = ?1").bind(&i.id).fetch_optional(db).await?;
    // All or nothing: a filter saved without its mail dropped would never be dropped, as saving it again changes nothing.
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    sqlx::query(
        "INSERT INTO brain_mail_sources (id, enabled, folder, from_date, facts) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(id) DO UPDATE SET enabled = excluded.enabled, folder = excluded.folder, from_date = excluded.from_date, facts = excluded.facts, error = NULL",
    )
    .bind(&i.id)
    .bind(i.enabled)
    .bind(folder)
    .bind(i.from_date)
    .bind(i.facts)
    .execute(&mut *tx)
    .await?;
    // Switched on for a mailbox already read: "each new message", not the ones stored before.
    if i.facts && old.as_ref().is_some_and(|o| !o.2) {
        sqlx::query("UPDATE brain_mail SET facts_read = 1 WHERE source_id = ?1").bind(&i.id).execute(&mut *tx).await?;
    }
    if !i.enabled || old.is_some_and(|(f, d, _)| f.as_deref() != folder || d != i.from_date) {
        forget(&mut tx, &i.id).await?;
    }
    if !i.facts {
        sqlx::query("DELETE FROM brain_mail_facts WHERE mail_id IN (SELECT id FROM brain_mail WHERE source_id = ?1)").bind(&i.id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Whether this would have more mail read than now: a mailbox let in, another folder, older mail, or facts taken out of it.
pub async fn reads_more(db: &SqlitePool, i: &SourceInput) -> AppResult<bool> {
    let now: Option<(Option<String>, Option<i64>, bool)> =
        sqlx::query_as("SELECT folder, from_date, facts FROM brain_mail_sources WHERE id = ?1 AND enabled = 1").bind(&i.id).fetch_optional(db).await?;
    let folder = i.folder.as_deref().map(str::trim).filter(|f| !f.is_empty());
    Ok(i.enabled && now.is_none_or(|(f, from, facts)| f.as_deref() != folder || from.is_some_and(|d| i.from_date.is_none_or(|n| n < d)) || i.facts && !facts))
}

/// Drop a mailbox's mail from the index and the store, and its bookmark.
async fn forget(db: &mut sqlx::SqliteConnection, source: &str) -> AppResult<()> {
    sqlx::query("DELETE FROM brain_mentions WHERE src_kind = 'email' AND src_id IN (SELECT id FROM brain_mail WHERE source_id = ?1)").bind(source).execute(&mut *db).await?;
    sqlx::query("DELETE FROM kb_documents WHERE project_id = ?1 AND kind = 'email' AND source_id IN (SELECT id FROM brain_mail WHERE source_id = ?2)")
        .bind(crate::brain::BRAIN_ID)
        .bind(source)
        .execute(&mut *db)
        .await?;
    sqlx::query("DELETE FROM brain_queue WHERE key IN (SELECT k.p || m.id FROM brain_mail m, (SELECT 'facts:mail:' AS p UNION SELECT 'index:email:') k WHERE m.source_id = ?1)").bind(source).execute(&mut *db).await?;
    sqlx::query("DELETE FROM brain_mail WHERE source_id = ?1").bind(source).execute(&mut *db).await?;
    sqlx::query("UPDATE brain_mail_sources SET state = '{}' WHERE id = ?1").bind(source).execute(&mut *db).await?;
    Ok(())
}

/// One stored message for the read view.
pub async fn get(db: &SqlitePool, id: &str) -> AppResult<Value> {
    let r: Option<(String, String, String, String, i64, Option<String>, String, String, String)> = sqlx::query_as(
        "SELECT m.id, m.subject, m.sender, m.recipients, m.at, m.folder, m.body, m.attachments, m.source_id
           FROM brain_mail m JOIN brain_mail_sources s ON s.id = m.source_id WHERE m.id = ?1 AND s.enabled = 1",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    let (id, subject, from, to, at, folder, body, attachments, source) = r.ok_or_else(|| AppError::NotFound("that email is not in Everything".into()))?;
    let attachments: Value = serde_json::from_str(&attachments).unwrap_or(json!([]));
    Ok(json!({ "id": id, "subject": subject, "from": from, "to": to, "at": at, "folder": folder, "body": body, "attachments": attachments, "sourceId": source }))
}

/// Used by the index: (subject, text, at) of a stored message of an opted-in mailbox.
pub async fn indexable(db: &SqlitePool, id: &str) -> AppResult<Option<(String, String, i64)>> {
    let r: Option<(String, String, String, String, i64, String, String)> = sqlx::query_as(
        "SELECT m.subject, m.sender, m.recipients, m.body, m.at, m.attachments, m.id
           FROM brain_mail m JOIN brain_mail_sources s ON s.id = m.source_id WHERE m.id = ?1 AND s.enabled = 1",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    Ok(r.map(|(subject, from, to, body, at, att, _)| {
        let att: Vec<(String, String)> = serde_json::from_str::<Vec<Value>>(&att)
            .unwrap_or_default()
            .iter()
            .map(|a| (a["name"].as_str().unwrap_or("").to_string(), a["text"].as_str().unwrap_or("").to_string()))
            .collect();
        let text = indexed_text(&subject, &from, &to, at, &body, &att);
        (subject, text, at)
    }))
}

// ── fetching ─────────────────────────────────────────────────────────────────

/// Keeps a message only while its mailbox is still opted in with the filter it was fetched under: the user can
/// take it out while a fetch is running.
async fn store(db: &SqlitePool, s: &Source, folder: Option<&str>, m: &Mail) -> AppResult<Option<String>> {
    let atts: Vec<Value> = m.attachments.iter().map(|(n, t)| json!({ "name": n, "text": t })).collect();
    let id = new_id();
    let r = sqlx::query(
        "INSERT OR IGNORE INTO brain_mail (id, source_id, ext_id, subject, sender, recipients, at, folder, body, attachments, bulk)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11
          WHERE EXISTS (SELECT 1 FROM brain_mail_sources WHERE id = ?2 AND enabled = 1 AND folder IS ?12 AND from_date IS ?13)
            -- A mail server that numbered its mailbox anew sends it all again.
            AND NOT EXISTS (SELECT 1 FROM brain_mail WHERE source_id = ?2 AND at = ?7 AND subject = ?4 AND sender = ?5 AND body = ?9
                               AND substr(ext_id, 1, instr(ext_id, ':')) <> substr(?3, 1, instr(?3, ':')))",
    )
    .bind(&id)
    .bind(&s.id)
    .bind(&m.ext_id)
    .bind(&m.subject)
    .bind(&m.sender)
    .bind(&m.recipients)
    .bind(m.at)
    .bind(folder)
    .bind(&m.body)
    .bind(serde_json::to_string(&atts).unwrap_or_default())
    .bind(m.bulk)
    .bind(&s.folder)
    .bind(s.from_date)
    .execute(db)
    .await?;
    Ok((r.rows_affected() > 0).then_some(id))
}

async fn fetch_imap(db: &SqlitePool, s: &Source, tid: &str) -> AppResult<(Vec<String>, Value)> {
    let config: String = sqlx::query_scalar("SELECT config FROM triggers WHERE id = ?1 AND kind = 'imap'").bind(tid).fetch_optional(db).await?.ok_or_else(|| AppError::Invalid("the automation with this mailbox was deleted".into()))?;
    let mut cfg: imap::ImapConfig = serde_json::from_str(&config).map_err(|e| AppError::Invalid(e.to_string()))?;
    if let Some(f) = s.folder.clone() {
        cfg.folder = Some(f);
    }
    let password = crate::secret_store::get(db, &crate::triggers::password_key(tid)).await?.ok_or_else(|| AppError::Invalid("no app password stored for this mailbox".into()))?;
    let state: Value = serde_json::from_str(&s.state).unwrap_or_default();
    let last = match (state["uidValidity"].as_u64(), state["lastUid"].as_u64()) {
        (Some(v), Some(u)) => Some((v as u32, u as u32)),
        _ => None,
    };
    let got = imap::poll_from(&cfg, &password, last, BATCH, Some(&since(s.from_date))).await?;
    let mut ids = Vec::new();
    for (uid, raw) in got.messages {
        let m = extract(format!("{}:{uid}", got.uid_validity), &raw);
        if wanted(m.at, s.from_date) {
            ids.extend(store(db, s, cfg.folder.as_deref(), &m).await?);
        }
    }
    Ok((ids, json!({ "uidValidity": got.uid_validity, "lastUid": got.last_uid })))
}

/// The search for a mailbox's mail. In seconds: Gmail reads a date as midnight in California.
fn gmail_query(s: &Source) -> String {
    let label = s.folder.as_deref().map(|l| format!("label:{l} "));
    let after = s.from_date.map(|d| format!("after:{}", d / 1000 - 1));
    format!("{}{}", label.unwrap_or_default(), after.unwrap_or_default()).trim().to_string()
}

async fn fetch_gmail(db: &SqlitePool, http: &reqwest::Client, s: &Source) -> AppResult<Vec<String>> {
    let listed = crate::google::gmail_ids(db, http, &gmail_query(s), GMAIL_WINDOW).await?;
    read_listed(db, s, &listed, |gid| async move { Ok(crate::google::gmail_raw(db, http, &gid).await?.0) }).await
}

/// Store what is listed (newest first) and not here yet. A message that could not be read is kept in the mailbox's
/// `state` and tried again after the others: the same few must not stand in front of every older one.
async fn read_listed<F: std::future::Future<Output = AppResult<Vec<u8>>>>(db: &SqlitePool, s: &Source, listed: &[String], read: impl Fn(String) -> F) -> AppResult<Vec<String>> {
    let known: std::collections::HashSet<String> = sqlx::query_scalar("SELECT ext_id FROM brain_mail WHERE source_id = ?1").bind(&s.id).fetch_all(db).await?.into_iter().collect();
    let state: Value = serde_json::from_str(&s.state).unwrap_or_default();
    let before: Vec<String> = serde_json::from_value(state["unreadable"].clone()).unwrap_or_default();
    let mut unreadable: Vec<String> = before.iter().filter(|g| listed.contains(g) && !known.contains(*g)).cloned().collect();
    let (again, first): (Vec<&String>, Vec<&String>) = listed.iter().filter(|g| !known.contains(*g)).partition(|g| unreadable.contains(g));
    let mut ids = Vec::new();
    let mut failed = Vec::new();
    for gid in first.into_iter().chain(again).take(BATCH) {
        let raw = match crate::google::unless_deleted(read(gid.clone()).await) {
            Ok(Some(raw)) => raw,
            Ok(None) => {
                unreadable.retain(|g| g != gid);
                continue;
            }
            // One message Gmail won't give must not keep out every older one; several are Gmail itself.
            Err(e) => {
                failed.push(e);
                if !unreadable.contains(gid) {
                    unreadable.push(gid.clone());
                }
                if failed.len() == 3 {
                    break;
                }
                continue;
            }
        };
        unreadable.retain(|g| g != gid);
        let m = extract(gid.clone(), &raw);
        if wanted(m.at, s.from_date) {
            ids.extend(store(db, s, s.folder.as_deref(), &m).await?);
        }
    }
    if unreadable != before {
        bookmark(db, s, &json!({ "unreadable": unreadable })).await?;
    }
    // Said on the mailbox; what did come is kept, and indexed from where it is stored.
    match failed.pop() {
        Some(e) => Err(AppError::Provider(format!("{} of its messages could not be read, the rest were: {e}", failed.len() + 1))),
        None => Ok(ids),
    }
}

/// Keep how far a mailbox was read. Not of one taken out or refiltered meanwhile: it starts over.
async fn bookmark(db: &SqlitePool, s: &Source, state: &Value) -> AppResult<()> {
    sqlx::query("UPDATE brain_mail_sources SET state = ?2 WHERE id = ?1 AND enabled = 1 AND folder IS ?3 AND from_date IS ?4")
        .bind(&s.id)
        .bind(state.to_string())
        .bind(&s.folder)
        .bind(s.from_date)
        .execute(db)
        .await?;
    Ok(())
}

/// Fetch new mail for every opted-in mailbox. The ids of messages stored now
/// (to index), and the mailboxes' problems (kept on the source too).
pub async fn fetch(db: &SqlitePool, http: &reqwest::Client) -> (Vec<String>, Vec<String>) {
    let mut new = Vec::new();
    let mut errors = Vec::new();
    let Ok(rows) = sqlx::query_as::<_, Source>("SELECT id, folder, from_date, state FROM brain_mail_sources WHERE enabled = 1").fetch_all(db).await else { return (new, errors) };
    for s in rows {
        let r = match s.id.strip_prefix("imap:") {
            Some(tid) => fetch_imap(db, &s, tid).await.map(|(ids, state)| (ids, Some(state))),
            None => fetch_gmail(db, http, &s).await.map(|ids| (ids, None)),
        };
        match r {
            Ok((ids, state)) => {
                new.extend(ids);
                // Not the bookmark of a mailbox taken out or refiltered meanwhile: it starts over.
                let _ = sqlx::query("UPDATE brain_mail_sources SET error = NULL, synced_at = ?2, state = COALESCE(?3, state) WHERE id = ?1 AND enabled = 1 AND folder IS ?4 AND from_date IS ?5")
                    .bind(&s.id)
                    .bind(now_ts())
                    .bind(state.map(|v| v.to_string()))
                    .bind(&s.folder)
                    .bind(s.from_date)
                    .execute(db)
                    .await;
            }
            Err(e) => {
                let _ = sqlx::query("UPDATE brain_mail_sources SET error = ?2 WHERE id = ?1").bind(&s.id).bind(e.to_string()).execute(db).await;
                errors.push(format!("mail {}: {e}", s.id));
            }
        }
    }
    (new, errors)
}

// ── decisions and to-dos, only where ticked ─────────────────────────────────

const PROMPT: &str = "You read one email and list the decisions made in it and the to-dos it leaves for the reader. \
Skip anything only discussed. Answer with JSON only: [{\"kind\": \"decision\" | \"todo\", \"text\": \"one short sentence\"}]. \
Answer [] when there are none. [brain-extract]";

/// Read mail of sources with `facts` ticked that has not been read yet, newest first, at most `limit` messages a
/// time and as many an hour as chats, none older than chats are read (unless older ones are asked for), with the brain's own model (an email has no chat to borrow a provider from, so none set means none read).
pub async fn extract_facts(db: &SqlitePool, http: &reqwest::Client, s: &crate::brain::Setting, limit: i64) -> AppResult<usize> {
    let Some(pid) = s.extract_provider_id.clone().filter(|p| !p.trim().is_empty()) else { return Ok(0) };
    let now = now_ts();
    // `facts_read` is when it was read (1: before that was kept).
    let done: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM brain_mail WHERE facts_read > ?1").bind(now - 3_600_000).fetch_one(db).await?;
    let rows: Vec<(String, String, String, String, i64)> = sqlx::query_as(
        "SELECT m.id, m.subject, m.sender, m.body, m.at FROM brain_mail m JOIN brain_mail_sources s ON s.id = m.source_id
          WHERE s.enabled = 1 AND s.facts = 1 AND m.facts_read = 0 AND (?2 = 1 OR m.at >= ?3)
            AND NOT EXISTS (SELECT 1 FROM brain_queue q WHERE q.key = 'facts:mail:' || m.id AND q.at > ?4)
          ORDER BY m.at DESC LIMIT ?1",
    )
    .bind(limit.min(s.per_hour - done).max(0))
    .bind(s.extract_older)
    .bind(now - crate::brain::RECENT_DAYS * 86_400_000)
    .bind(now)
    .fetch_all(db)
    .await?;
    if rows.is_empty() {
        return Ok(0);
    }
    let model = match s.extract_model.clone().filter(|m| !m.trim().is_empty()) {
        Some(m) => m,
        None => match crate::knowledge::load_provider(db, &pid).await?.default_model {
            Some(m) => m,
            None => return Ok(0),
        },
    };
    let mut n = 0;
    for (id, subject, from, body, at) in rows {
        let text = format!("From: {from}\nSubject: {subject}\n\n{}", body.chars().take(12_000).collect::<String>());
        let key = format!("facts:mail:{id}"); // its own: one the model refuses must not hold up the rest
        let answer = match crate::brain::complete(db, http, &pid, &model, PROMPT, text).await {
            Ok(a) => a,
            Err(e) => {
                crate::brain::retry_later(db, &key).await?;
                return Err(e);
            }
        };
        for (kind, text, _) in crate::brain::parse_facts(&answer, 0) {
            sqlx::query("INSERT INTO brain_mail_facts (id, kind, text, mail_id, at, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")
                .bind(new_id()).bind(kind).bind(text).bind(&id).bind(at).bind(now_ts()).execute(db).await?;
            n += 1;
        }
        sqlx::query("UPDATE brain_mail SET facts_read = ?2 WHERE id = ?1").bind(&id).bind(now_ts()).execute(db).await?;
        crate::brain::retry_done(db, &key).await?;
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::fakes;

    async fn db_with_imap(port: u16) -> (SqlitePool, String) {
        std::env::set_var("MULTIZONE_SECRETS", "db");
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        let tid = new_id();
        sqlx::query("INSERT INTO triggers (id, name, kind, prompt, config, created_at, updated_at) VALUES (?1, 'Mail', 'imap', 'p', ?2, 1, 1)")
            .bind(&tid)
            .bind(json!({ "host": "127.0.0.1", "port": port, "tls": false, "username": "me@example.com" }).to_string())
            .execute(&db).await.unwrap();
        crate::secret_store::set(&db, &crate::triggers::password_key(&tid), "secret").await.unwrap();
        (db, format!("imap:{tid}"))
    }

    #[test]
    fn mail_text_has_headers_body_and_attachment_text() {
        let m = extract("1:4".into(), b"From: Sam <sam@example.com>\r\nTo: me@example.com\r\nSubject: Invoice 42\r\nDate: Sat, 12 Dec 2026 10:00:00 +1300\r\n\r\nPlease pay by Friday.");
        assert_eq!((m.sender.as_str(), m.subject.as_str(), m.body.as_str()), ("Sam <sam@example.com>", "Invoice 42", "Please pay by Friday."));
        assert_eq!(chrono::DateTime::from_timestamp_millis(m.at).unwrap().format("%Y-%m-%d").to_string(), "2026-12-11");
        let t = indexed_text(&m.subject, &m.sender, &m.recipients, m.at, &m.body, &[("po.txt".into(), "PO 7".into())]);
        assert!(t.contains("Email from Sam") && t.contains("Please pay by Friday.") && t.contains("Attachment po.txt:\nPO 7"));
    }

    #[test]
    fn the_from_date_keeps_only_newer_mail() {
        assert!(wanted(10, None) && wanted(10, Some(10)) && !wanted(9, Some(10)));
        assert_eq!(since(None), "");
        assert_eq!(since(Some(1_796_000_000_000)), "29-Nov-2026");
        let s = |folder: Option<&str>, from_date| Source { id: "google".into(), folder: folder.map(String::from), from_date, state: "{}".into() };
        assert_eq!(gmail_query(&s(None, None)), "");
        assert_eq!(gmail_query(&s(Some("bank"), Some(1_796_000_000_000))), "label:bank after:1795999999");
    }

    #[tokio::test]
    async fn a_mailbox_the_server_numbered_anew_is_not_stored_twice() {
        let (db, id) = db_with_imap(1).await;
        set_source(&db, &SourceInput { id: id.clone(), enabled: true, ..Default::default() }).await.unwrap();
        let s = Source { id, folder: None, from_date: None, state: "{}".into() };
        let mail = |ext: &str, body: &str| extract(ext.into(), format!("From: a@b.c\r\nSubject: x\r\nDate: Sat, 12 Dec 2026 10:00:00 +1300\r\n\r\n{body}").as_bytes());
        assert!(store(&db, &s, None, &mail("7:1", "one")).await.unwrap().is_some());
        assert!(store(&db, &s, None, &mail("7:2", "one")).await.unwrap().is_some(), "sent twice");
        assert!(store(&db, &s, None, &mail("8:1", "one")).await.unwrap().is_none());
        assert!(store(&db, &s, None, &mail("8:3", "two")).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn a_mailbox_is_taken_out_whole_or_not_at_all() {
        let (db, id) = db_with_imap(1).await;
        let on = |enabled| SourceInput { id: id.clone(), enabled, ..Default::default() };
        set_source(&db, &on(true)).await.unwrap();
        let s = Source { id: id.clone(), folder: None, from_date: None, state: "{}".into() };
        assert!(store(&db, &s, None, &extract("7:1".into(), b"From: a@b.c\r\nSubject: x\r\n\r\none")).await.unwrap().is_some());
        sqlx::query("CREATE TRIGGER full BEFORE DELETE ON brain_mail BEGIN SELECT RAISE(ABORT, 'full'); END").execute(&db).await.unwrap();
        assert!(set_source(&db, &on(false)).await.is_err());
        assert_eq!(sources(&db).await.unwrap()[0]["enabled"], true);
    }

    #[tokio::test]
    async fn off_by_default_opt_in_fetches_and_opt_out_removes() {
        let f: fakes::Fake = Default::default();
        fakes::add_mail(&f, "Sam <sam@example.com>", "Invoice 42", "The invoice is due Friday");
        let port = fakes::serve_imap(f.clone(), 0).await;
        let (db, id) = db_with_imap(port).await;
        let http = reqwest::Client::new();
        // Nothing is read for a mailbox nobody opted in.
        assert!(fetch(&db, &http).await.0.is_empty());
        assert_eq!(sources(&db).await.unwrap()[0]["enabled"], false);
        set_source(&db, &SourceInput { id: id.clone(), enabled: true, ..Default::default() }).await.unwrap();
        let (new, errors) = fetch(&db, &http).await;
        assert_eq!((new.len(), errors.len()), (1, 0), "{errors:?}");
        assert_eq!(get(&db, &new[0]).await.unwrap()["subject"], "Invoice 42");
        // A new mail arrives: the next pass takes only that one.
        fakes::add_mail(&f, "Sam <sam@example.com>", "Re: Invoice 42", "Paid");
        assert_eq!(fetch(&db, &http).await.0.len(), 1);
        assert!(fetch(&db, &http).await.0.is_empty());
        // Opting out removes it from the store and the read view.
        set_source(&db, &SourceInput { id: id.clone(), enabled: false, ..Default::default() }).await.unwrap();
        assert!(get(&db, &new[0]).await.is_err());
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM brain_mail").fetch_one(&db).await.unwrap();
        assert_eq!(left, 0);
        assert!(set_source(&db, &SourceInput { id: "imap:nope".into(), enabled: true, ..Default::default() }).await.is_err());
    }

    #[tokio::test]
    async fn an_agent_reads_no_more_of_a_mailbox_than_the_user_let_in() {
        let (db, id) = db_with_imap(1).await;
        let with = |enabled: bool, from_date: Option<i64>, facts: bool| SourceInput { id: id.clone(), enabled, from_date, facts, folder: None };
        assert!(reads_more(&db, &with(true, None, false)).await.unwrap() && !reads_more(&db, &with(false, None, false)).await.unwrap());
        set_source(&db, &with(true, Some(5), false)).await.unwrap();
        for (new, more) in [(with(true, Some(5), false), false), (with(true, Some(9), false), false), (with(true, Some(4), false), true), (with(true, None, false), true), (with(true, Some(5), true), true)] {
            assert_eq!(reads_more(&db, &new).await.unwrap(), more, "{:?} {}", new.from_date, new.facts);
        }
        assert!(reads_more(&db, &SourceInput { folder: Some("Bank".into()), ..with(true, Some(5), false) }).await.unwrap());
        set_source(&db, &with(false, Some(5), false)).await.unwrap();
        assert!(reads_more(&db, &with(true, Some(5), false)).await.unwrap(), "taken out again");
    }

    #[tokio::test]
    async fn a_from_date_after_the_mail_indexes_none() {
        let f: fakes::Fake = Default::default();
        fakes::add_mail(&f, "Sam <sam@example.com>", "Old", "x"); // dated 12 Dec 2026
        let port = fakes::serve_imap(f.clone(), 0).await;
        let (db, id) = db_with_imap(port).await;
        let later = chrono::DateTime::parse_from_rfc3339("2026-12-20T00:00:00Z").unwrap().timestamp_millis();
        set_source(&db, &SourceInput { id, enabled: true, from_date: Some(later), ..Default::default() }).await.unwrap();
        assert!(fetch(&db, &reqwest::Client::new()).await.0.is_empty());
    }

    #[tokio::test]
    async fn a_mailbox_whose_automation_was_deleted_can_still_be_taken_out() {
        let f: fakes::Fake = Default::default();
        fakes::add_mail(&f, "Sam <sam@example.com>", "Invoice 42", "due");
        let (db, id) = db_with_imap(fakes::serve_imap(f, 0).await).await;
        let http = reqwest::Client::new();
        set_source(&db, &SourceInput { id: id.clone(), enabled: true, ..Default::default() }).await.unwrap();
        assert_eq!(fetch(&db, &http).await.0.len(), 1);
        sqlx::query("DELETE FROM triggers").execute(&db).await.unwrap();
        assert_eq!(sources(&db).await.unwrap()[0]["id"], id.as_str(), "still listed");
        set_source(&db, &SourceInput { id, enabled: false, ..Default::default() }).await.unwrap();
        assert_eq!(sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM brain_mail").fetch_one(&db).await.unwrap(), 0);
        assert_eq!(sources(&db).await.unwrap().as_array().unwrap().len(), 0);
    }

    #[tokio::test]
    async fn a_mailbox_taken_out_while_it_is_being_read_keeps_nothing() {
        let (db, id) = db_with_imap(1).await;
        set_source(&db, &SourceInput { id: id.clone(), enabled: true, ..Default::default() }).await.unwrap();
        let reading = Source { id: id.clone(), folder: None, from_date: None, state: "{}".into() };
        set_source(&db, &SourceInput { id, enabled: false, ..Default::default() }).await.unwrap();
        let m = extract("1:1".into(), b"From: a@b.c\r\nSubject: x\r\n\r\ny");
        assert_eq!(store(&db, &reading, None, &m).await.unwrap(), None);
    }

    /// Three that Gmail never gives (a broken one gives an error each time) used to end every pass before the older mail.
    #[tokio::test]
    async fn messages_gmail_never_gives_do_not_hold_up_the_older_ones() {
        let (db, _) = db_with_imap(1).await;
        sqlx::query("INSERT INTO brain_mail_sources (id, enabled) VALUES ('gmail', 1)").execute(&db).await.unwrap();
        let mut listed: Vec<String> = ["bad1", "bad2", "bad3", "bad4", "good1", "good2"].map(String::from).to_vec();
        let pass = |listed: Vec<String>, broken: bool| {
            let db = db.clone();
            async move {
                let s: Source = sqlx::query_as("SELECT id, folder, from_date, state FROM brain_mail_sources WHERE id = 'gmail'").fetch_one(&db).await.unwrap();
                read_listed(&db, &s, &listed, |gid| async move {
                    if broken && gid.starts_with("bad") {
                        return Err(AppError::Other("Gmail said 500".into()));
                    }
                    Ok(format!("From: a@b.c\r\nSubject: {gid}\r\nDate: Sat, 12 Dec 2026 10:00:00 +1300\r\n\r\n{gid}").into_bytes())
                })
                .await
            }
        };
        let stored = || async { sqlx::query_scalar::<_, String>("SELECT ext_id FROM brain_mail ORDER BY ext_id").fetch_all(&db).await.unwrap() };
        assert!(pass(listed.clone(), true).await.is_err());
        assert!(stored().await.is_empty(), "three in a row may be Gmail itself: it stops there");
        assert!(pass(listed.clone(), true).await.unwrap_err().to_string().contains("could not be read"), "still said");
        assert_eq!(stored().await, ["good1", "good2"]);
        // New mail is read first, and one that reads after all is taken.
        listed.insert(0, "good3".into());
        assert_eq!(pass(listed, false).await.unwrap().len(), 5);
        let state: String = sqlx::query_scalar("SELECT state FROM brain_mail_sources").fetch_one(&db).await.unwrap();
        assert_eq!((stored().await.len(), state.as_str()), (7, r#"{"unreadable":[]}"#));
    }
}
