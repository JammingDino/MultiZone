//! People and topics (docs/SECOND_BRAIN.md, phase 4): who and what keeps coming up.
//!
//! Found in the same background pass as decisions, so by the same model rules and the same
//! 14-day rule, and not at all while extraction is off: people named in a chat (by the model
//! the user chose), guests of a shared chat, senders and recipients of opted-in mail, named
//! notebook speakers; topics named by that model. The same email is the same person, and a
//! bare first name joins the one person who has it. The user can rename, merge or hide any.
//! Opt-outs drop an entity's mentions with their source; locked chats are filtered on read.

use crate::brain::{self, Fact, Hit, Query};
use crate::commands::{new_id, now_ts};
use crate::error::{AppError, AppResult};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};

// ── names ────────────────────────────────────────────────────────────────────

/// A name as an alias key: lower case, words only.
pub fn name_key(s: &str) -> String {
    s.chars().map(|c| if c.is_alphanumeric() || c == '\'' || c == '-' { c.to_lowercase().collect::<String>() } else { " ".into() }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A topic's key: its words, the last one made singular ("sheds" is "shed").
pub fn topic_key(s: &str) -> String {
    let k = name_key(s);
    let (head, w) = k.rsplit_once(' ').unwrap_or(("", k.as_str()));
    let w = if w.len() > 4 && w.ends_with("ies") { format!("{}y", &w[..w.len() - 3]) }
        else if w.len() > 3 && w.ends_with('s') && !w.ends_with("ss") && !w.ends_with("us") && !w.ends_with("is") { w[..w.len() - 1].to_string() }
        else { w.to_string() };
    if head.is_empty() { w } else { format!("{head} {w}") }
}

/// `"Sam Taylor" <Sam@Example.com>` is (Some("Sam Taylor"), Some("sam@example.com")).
pub fn parse_address(s: &str) -> (Option<String>, Option<String>) {
    let s = s.trim();
    let (name, email) = match (s.rfind('<'), s.rfind('>')) {
        (Some(a), Some(b)) if a < b => (s[..a].trim().trim_matches('"').trim().to_string(), s[a + 1..b].trim().to_lowercase()),
        _ if s.contains('@') && !s.contains(' ') => (String::new(), s.to_lowercase()),
        _ => (s.trim_matches('"').trim().to_string(), String::new()),
    };
    (Some(name).filter(|n| !n.is_empty()), Some(email).filter(|e| e.contains('@')))
}

/// A recipient list split at commas outside quotes.
pub fn split_addresses(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut quoted) = (Vec::new(), String::new(), false);
    for c in s.chars() {
        match c {
            '"' => { quoted = !quoted; cur.push(c) }
            ',' | ';' if !quoted => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out.into_iter().map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect()
}

/// Whether a found name can be a person: not the user, the assistant, a speaker label or an address.
fn usable_name(n: &str) -> bool {
    let k = name_key(n);
    let len = n.trim().chars().count();
    (2..=60).contains(&len)
        && !n.contains('@')
        && !k.starts_with("speaker ")
        && !["you", "me", "myself", "i", "user", "the user", "assistant", "ai", "someone", "unknown", "everyone", "nobody"].contains(&k.as_str())
        && k.chars().any(char::is_alphabetic)
}

/// Whether `needle` is a word (or, for a topic, a word with a plural ending) of `hay`. Both lower case.
fn has_word(hay: &str, needle: &str, plural: bool) -> bool {
    if needle.is_empty() {
        return false;
    }
    hay.match_indices(needle).any(|(i, _)| {
        let before = hay[..i].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let rest = &hay[i + needle.len()..];
        let rest = if plural { rest.strip_prefix("es").or_else(|| rest.strip_prefix('s')).unwrap_or(rest) } else { rest };
        before && rest.chars().next().is_none_or(|c| !c.is_alphanumeric())
    })
}

// ── entities ─────────────────────────────────────────────────────────────────

async fn owner(db: &SqlitePool, kind: &str, key: &str) -> AppResult<Option<String>> {
    Ok(sqlx::query_scalar("SELECT entity_id FROM brain_entity_aliases WHERE kind = ?1 AND key = ?2").bind(kind).bind(key).fetch_optional(db).await?)
}

async fn alias(db: &SqlitePool, kind: &str, key: &str, id: &str) -> AppResult<()> {
    sqlx::query("INSERT OR IGNORE INTO brain_entity_aliases (kind, key, entity_id) VALUES (?1, ?2, ?3)").bind(kind).bind(key).bind(id).execute(db).await?;
    Ok(())
}

async fn create(db: &SqlitePool, kind: &str, name: &str) -> AppResult<String> {
    let id = new_id();
    sqlx::query("INSERT INTO brain_entities (id, kind, name, created_at) VALUES (?1, ?2, ?3, ?4)").bind(&id).bind(kind).bind(name).bind(now_ts()).execute(db).await?;
    Ok(id)
}

/// A fuller name replaces a shorter one ("Sam" becomes "Sam Taylor") unless the user named it.
async fn grow_name(db: &SqlitePool, id: &str, name: &str) -> AppResult<()> {
    let (cur, renamed): (String, bool) = sqlx::query_as("SELECT name, renamed FROM brain_entities WHERE id = ?1").bind(id).fetch_one(db).await?;
    if !renamed && name.split_whitespace().count() > cur.split_whitespace().count() {
        sqlx::query("UPDATE brain_entities SET name = ?2 WHERE id = ?1").bind(id).bind(name).execute(db).await?;
    }
    Ok(())
}

/// The person a name and/or email is: the one with that email; else the one with that name; else the
/// one person who has that first name (a bare "Sam" and "Sam Taylor" are one when no other Sam exists); else a new one.
pub async fn person_for(db: &SqlitePool, name: Option<&str>, email: Option<&str>) -> AppResult<Option<String>> {
    person_in(db, name, email, "").await
}

/// As [`person_for`], with the text the name was found in: a bare first name joins a person who has an email
/// only when that text also has one of their full names or their email (else it is another person; the user can merge).
pub async fn person_in(db: &SqlitePool, name: Option<&str>, email: Option<&str>, context: &str) -> AppResult<Option<String>> {
    let name = name.map(str::trim).filter(|n| usable_name(n));
    let email = email.map(|e| e.trim().to_lowercase()).filter(|e| e.contains('@'));
    let nk = name.map(name_key);
    let id = 'found: {
        if let Some(id) = match &email { Some(e) => owner(db, "person", &format!("e:{e}")).await?, None => None } {
            break 'found id;
        }
        if let Some(id) = match &nk { Some(k) => owner(db, "person", &format!("n:{k}")).await?, None => None } {
            break 'found id;
        }
        if let Some(k) = &nk {
            let first = k.split(' ').next().unwrap_or_default();
            let rows: Vec<(String, String)> = sqlx::query_as("SELECT key, entity_id FROM brain_entity_aliases WHERE kind = 'person' AND key LIKE 'n:%'").fetch_all(db).await?;
            let owners: HashSet<&str> = rows.iter().filter(|(key, _)| key[2..].split(' ').next() == Some(first)).map(|(_, id)| id.as_str()).collect();
            if owners.len() == 1 {
                let one = *owners.iter().next().unwrap();
                let bare = rows.iter().any(|(key, id)| id == one && key[2..] == *first);
                // A full name joins a bare first name only if that person has no other full name (Sam Taylor is not Sam Jones).
                let full = rows.iter().any(|(key, id)| id == one && key[2..].contains(' '));
                let has_email = rows_has_email(db, one).await?;
                let corroborated = !has_email || {
                    let ctx = context.to_lowercase();
                    rows.iter().filter(|(_, id)| id == one).any(|(key, _)| key[2..].contains(' ') && has_word(&ctx, &key[2..], false))
                        || email_aliases(db, one).await?.iter().any(|e| ctx.contains(e.as_str()))
                };
                if (!k.contains(' ') && corroborated) || (k.contains(' ') && bare && !full) {
                    break 'found one.to_string();
                }
            }
        }
        let Some(shown) = name.map(String::from).or_else(|| email.as_ref().map(|e| e.split('@').next().unwrap_or(e).to_string())) else { return Ok(None) };
        create(db, "person", &shown).await?
    };
    if let Some(k) = &nk {
        alias(db, "person", &format!("n:{k}"), &id).await?;
        grow_name(db, &id, name.unwrap_or_default()).await?;
    }
    if let Some(e) = &email {
        alias(db, "person", &format!("e:{e}"), &id).await?;
    }
    Ok(Some(id))
}

async fn email_aliases(db: &SqlitePool, id: &str) -> AppResult<Vec<String>> {
    let keys: Vec<String> = sqlx::query_scalar("SELECT key FROM brain_entity_aliases WHERE kind = 'person' AND entity_id = ?1 AND key LIKE 'e:%'").bind(id).fetch_all(db).await?;
    Ok(keys.into_iter().map(|k| k[2..].to_string()).collect())
}

async fn rows_has_email(db: &SqlitePool, id: &str) -> AppResult<bool> {
    Ok(!email_aliases(db, id).await?.is_empty())
}

/// The ~30 most mentioned topic names, to offer a model so it reuses one instead of coining a variant.
pub async fn top_topic_names(db: &SqlitePool) -> Vec<String> {
    sqlx::query_scalar(&sql("SELECT e.name FROM brain_entities e JOIN brain_mentions m ON m.entity_id = e.id WHERE e.kind = 'topic' AND e.hidden = 0 AND {visible} GROUP BY e.id ORDER BY COUNT(*) DESC LIMIT 30"))
        .fetch_all(db).await.unwrap_or_default()
}

pub async fn topic_for(db: &SqlitePool, name: &str) -> AppResult<Option<String>> {
    let name = name.trim();
    let k = topic_key(name);
    if k.is_empty() || k.chars().count() > 40 || !k.chars().any(char::is_alphabetic) {
        return Ok(None);
    }
    if let Some(id) = owner(db, "topic", &format!("t:{k}")).await? {
        return Ok(Some(id));
    }
    let id = create(db, "topic", &name_key(name)).await?;
    alias(db, "topic", &format!("t:{k}"), &id).await?;
    Ok(Some(id))
}

async fn mention(db: &SqlitePool, entity: &str, src_kind: &str, src_id: &str, reference: Option<&str>, at: i64, text: &str) -> AppResult<()> {
    sqlx::query("INSERT INTO brain_mentions (id, entity_id, src_kind, src_id, ref, at, text) SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7
         WHERE NOT EXISTS (SELECT 1 FROM brain_mentions WHERE entity_id = ?2 AND src_kind = ?3 AND src_id = ?4 AND ref IS ?5 AND ?5 IS NOT NULL)")
        .bind(new_id()).bind(entity).bind(src_kind).bind(src_id).bind(reference).bind(at).bind(text.chars().take(300).collect::<String>())
        .execute(db).await?;
    Ok(())
}

/// Forget everything found in one source (it was opted out, or is being read again).
pub async fn forget_source(db: &SqlitePool, kind: &str, id: &str) -> AppResult<()> {
    sqlx::query("DELETE FROM brain_mentions WHERE src_kind = ?1 AND src_id = ?2").bind(kind).bind(id).execute(db).await?;
    Ok(())
}

/// A name found in a chat, with the message it came from (id, time, text).
pub type Found = (String, Option<(String, i64, String)>);

/// Replace what the messages just read (`read`, a JSON list of their ids) name: people (guests and the
/// model's) and topics. What a long chat's earlier messages named stands.
pub async fn store_chat(db: &SqlitePool, chat_id: &str, read: &str, people: &[Found], topics: &[Found]) -> AppResult<()> {
    sqlx::query(
        "DELETE FROM brain_mentions WHERE src_kind = 'chat' AND src_id = ?1 AND (ref IS NULL OR ref IN (SELECT value FROM json_each(?2))
            OR ref NOT IN (SELECT id FROM messages WHERE chat_id = ?1))",
    ).bind(chat_id).bind(read).execute(db).await?;
    let text: String = sqlx::query_scalar("SELECT COALESCE(group_concat(content, ' '), '') FROM messages WHERE chat_id = ?1").bind(chat_id).fetch_one(db).await.unwrap_or_default();
    // A chat an automation started names logins and senders, not people the user knows.
    let automation: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM trigger_runs r JOIN triggers t ON t.id = r.trigger_id WHERE r.chat_id = ?1 AND t.chat_id IS NULL AND NOT t.as_schedule)").bind(chat_id).fetch_one(db).await.unwrap_or(false);
    for (name, m) in people.iter().filter(|_| !automation) {
        if let Some(id) = person_in(db, Some(name), None, &text).await? {
            let (r, at, t) = m.as_ref().map_or((None, now_ts(), ""), |m| (Some(m.0.as_str()), m.1, m.2.as_str()));
            mention(db, &id, "chat", chat_id, r, at, t).await?;
        }
    }
    for (name, m) in topics {
        if let Some(id) = topic_for(db, name).await? {
            let (r, at, t) = m.as_ref().map_or((None, now_ts(), ""), |m| (Some(m.0.as_str()), m.1, m.2.as_str()));
            mention(db, &id, "chat", chat_id, r, at, t).await?;
        }
    }
    Ok(())
}

/// The mailbox addresses of the user's own IMAP accounts: they are on every mail, so they are no one's news.
async fn own_addresses(db: &SqlitePool) -> HashSet<String> {
    // A mailbox that signs in, and the connected Google account (`google_connection` is what google::status reads).
    let rows: Vec<String> = sqlx::query_scalar("SELECT config FROM triggers WHERE kind = 'imap' UNION ALL SELECT value FROM settings WHERE key = 'google_connection'").fetch_all(db).await.unwrap_or_default();
    rows.iter().filter_map(|c| serde_json::from_str::<Value>(c).ok()).filter_map(|v| v["username"].as_str().or(v["email"].as_str()).map(|u| u.trim().to_lowercase())).collect()
}

/// Whether an address is a robot's: no-reply, notifications, mailer-daemon and the like. Simple on purpose:
/// a newsletter on a personal-looking address still shows up as a person (hide or merge it).
pub fn automated(email: &str) -> bool {
    let local = email.split('@').next().unwrap_or("").to_lowercase().replace(['-', '_', '.'], "");
    ["noreply", "donotreply", "notification", "mailerdaemon", "postmaster", "bounce", "newsletter", "automated", "alerts"].iter().any(|w| local.contains(w))
}

/// People on mail of opted-in mailboxes that has not been looked at: sender and recipients. Newest first, at most `limit` mails.
pub async fn scan_mail(db: &SqlitePool, limit: i64) -> AppResult<usize> {
    let rows: Vec<(String, String, String, String, i64, bool)> = sqlx::query_as(
        "SELECT m.id, m.sender, m.recipients, m.subject, m.at, m.bulk FROM brain_mail m JOIN brain_mail_sources s ON s.id = m.source_id
          WHERE s.enabled = 1 AND m.people_read = 0
          ORDER BY m.at DESC LIMIT ?1",
    ).bind(limit).fetch_all(db).await?;
    let own = own_addresses(db).await;
    let mut n = 0;
    for (id, sender, recipients, subject, at, bulk) in rows {
        let mut seen = HashSet::new();
        // A mailing's sender is not a person.
        for a in (!bulk).then_some(sender).into_iter().chain(split_addresses(&recipients)) {
            let (name, email) = parse_address(&a);
            if email.as_ref().is_some_and(|e| own.contains(e) || automated(e)) {
                continue;
            }
            if let Some(p) = person_for(db, name.as_deref(), email.as_deref()).await? {
                if seen.insert(p.clone()) {
                    mention(db, &p, "email", &id, None, at, &subject).await?;
                    n += 1;
                }
            }
        }
        // Looked at, whether or not it named anyone.
        sqlx::query("UPDATE brain_mail SET people_read = 1 WHERE id = ?1").bind(&id).execute(db).await?;
    }
    Ok(n)
}

/// Named speakers of notebooks ("Speaker 2" is no name). A notebook is read again when it changed.
pub async fn scan_notebooks(db: &SqlitePool) -> AppResult<usize> {
    let rows: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT n.id, n.title, n.speakers, n.updated_at FROM notebooks n JOIN boards b ON b.id = n.board_id
          WHERE b.project_id IS NULL OR b.project_id NOT IN (SELECT id FROM brain_optout WHERE kind = 'project')",
    ).fetch_all(db).await?;
    let mut n = 0;
    for (id, title, speakers, at) in rows {
        let names: Vec<String> = serde_json::from_str::<Value>(&speakers).ok().and_then(|v| v.as_object().map(|o| o.values().filter_map(|n| n.as_str().map(|s| s.trim().to_string())).filter(|s| usable_name(s)).collect())).unwrap_or_default();
        let have: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM brain_mentions WHERE src_kind = 'notebook' AND src_id = ?1 AND at = ?2").bind(&id).bind(at).fetch_one(db).await?;
        if have as usize == names.len() && (have > 0 || names.is_empty()) {
            continue;
        }
        forget_source(db, "notebook", &id).await?;
        for name in names {
            if let Some(p) = person_for(db, Some(&name), None).await? {
                mention(db, &p, "notebook", &id, None, at, &title).await?;
                n += 1;
            }
        }
    }
    Ok(n)
}

// ── reading ──────────────────────────────────────────────────────────────────

/// What a mention may show (`m` is brain_mentions): its chat is not locked, left out or in a left-out project;
/// its mailbox is still opted in; its notebook's project is not left out.
const VISIBLE: &str = "(m.src_kind <> 'chat' OR m.src_id IN (SELECT c.id FROM chats c WHERE c.parent_chat_id IS NULL AND c.id NOT IN (SELECT id FROM locked)
        AND c.id NOT IN (SELECT id FROM brain_optout WHERE kind = 'chat')
        AND (c.project_id IS NULL OR c.project_id NOT IN (SELECT id FROM brain_optout WHERE kind = 'project'))))
   AND (m.src_kind <> 'email' OR m.src_id IN (SELECT x.id FROM brain_mail x JOIN brain_mail_sources s ON s.id = x.source_id WHERE s.enabled = 1))
   AND (m.src_kind <> 'notebook' OR m.src_id IN (SELECT n.id FROM notebooks n JOIN boards b ON b.id = n.board_id
        WHERE b.project_id IS NULL OR b.project_id NOT IN (SELECT id FROM brain_optout WHERE kind = 'project')))";

fn sql(body: &str) -> String {
    format!("{} {}", crate::chat_lock::HIDDEN_CTE, body.replace("{visible}", VISIBLE))
}

async fn aliases_of(db: &SqlitePool, id: &str) -> AppResult<(Vec<String>, Vec<String>)> {
    let keys: Vec<String> = sqlx::query_scalar("SELECT key FROM brain_entity_aliases WHERE entity_id = ?1 ORDER BY key").bind(id).fetch_all(db).await?;
    Ok(split_keys(&keys))
}

/// An entity's names and email addresses, out of its alias keys.
fn split_keys(keys: &[String]) -> (Vec<String>, Vec<String>) {
    let names = keys.iter().filter_map(|k| k.strip_prefix("n:").or_else(|| k.strip_prefix("t:"))).map(String::from).collect();
    let emails = keys.iter().filter_map(|k| k.strip_prefix("e:")).map(String::from).collect();
    (names, emails)
}

/// People and topics that came up somewhere still visible, most mentioned first. A topic seen in only one
/// source is left out unless `all` (or the user renamed or merged it): the model names a few per chat, most never recur.
pub async fn list(db: &SqlitePool, kind: Option<&str>, q: Option<&str>, hidden: bool, all: bool) -> AppResult<Vec<Value>> {
    let rows: Vec<(String, String, String, bool, i64, i64, bool)> = sqlx::query_as(&sql(
        "SELECT e.id, e.kind, e.name, e.hidden, COUNT(DISTINCT m.src_kind || m.src_id), MAX(m.at), e.renamed
           FROM brain_entities e JOIN brain_mentions m ON m.entity_id = e.id
          WHERE (?1 IS NULL OR e.kind = ?1) AND e.hidden = ?2 AND {visible}
          GROUP BY e.id ORDER BY 5 DESC, 6 DESC",
    )).bind(kind).bind(hidden).fetch_all(db).await?;
    let mut keys: HashMap<String, Vec<String>> = HashMap::new();
    for (id, key) in sqlx::query_as::<_, (String, String)>("SELECT entity_id, key FROM brain_entity_aliases ORDER BY key").fetch_all(db).await? {
        keys.entry(id).or_default().push(key);
    }
    let needle = q.map(name_key).filter(|n| !n.is_empty());
    let mut out = Vec::new();
    for (id, kind, name, hidden, sources, last, renamed) in rows {
        let (aliases, emails) = split_keys(keys.get(&id).map_or(&[], Vec::as_slice));
        // A merge leaves the survivor with 2+ names; a topic made by the model has exactly one.
        if kind == "topic" && !all && sources < 2 && !renamed && aliases.len() < 2 {
            continue;
        }
        if needle.as_ref().is_some_and(|n| !aliases.iter().chain(emails.iter()).any(|a| a.contains(n.as_str())) && !name_key(&name).contains(n.as_str())) {
            continue;
        }
        out.push(json!({ "id": id, "kind": kind, "name": name, "hidden": hidden, "aliases": aliases, "emails": emails, "sources": sources, "lastAt": last }));
    }
    Ok(out)
}

pub async fn counts(db: &SqlitePool) -> (usize, usize) {
    let all = list(db, None, None, false, false).await.unwrap_or_default();
    (all.iter().filter(|e| e["kind"] == "person").count(), all.iter().filter(|e| e["kind"] == "topic").count())
}

/// One person or topic as a filter: the sources it was found in, and the words that name it.
struct Group {
    words: Vec<String>,
    plural: bool,
    links: HashSet<(String, String)>,
    refs: HashSet<(String, String)>,
}

/// Narrows search, ask and decisions to what a person or topic (all of those given) is in.
pub struct EntityFilter(Vec<Group>);

impl EntityFilter {
    /// Entities by id or by name. An unknown one is an error: a typo should not silently widen the answer.
    pub async fn load(db: &SqlitePool, specs: &[String]) -> AppResult<Self> {
        let mut groups = Vec::new();
        for spec in specs.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
            let id: Option<String> = match sqlx::query_scalar("SELECT id FROM brain_entities WHERE id = ?1").bind(spec).fetch_optional(db).await? {
                Some(i) => Some(i),
                None => match owner(db, "person", &format!("n:{}", name_key(spec))).await? {
                    Some(i) => Some(i),
                    None => owner(db, "topic", &format!("t:{}", topic_key(spec))).await?,
                },
            };
            let id = id.ok_or_else(|| AppError::Invalid(format!("no person or topic called {spec}")))?;
            let kind: String = sqlx::query_scalar("SELECT kind FROM brain_entities WHERE id = ?1").bind(&id).fetch_one(db).await?;
            let (mut words, _) = aliases_of(db, &id).await?;
            words.push(name_key(&sqlx::query_scalar::<_, String>("SELECT name FROM brain_entities WHERE id = ?1").bind(&id).fetch_one(db).await?));
            let rows: Vec<(String, String, Option<String>)> = sqlx::query_as(&sql("SELECT m.src_kind, m.src_id, m.ref FROM brain_mentions m WHERE m.entity_id = ?1 AND {visible}")).bind(&id).fetch_all(db).await?;
            groups.push(Group {
                words,
                plural: kind == "topic",
                links: rows.iter().map(|r| (r.0.clone(), r.1.clone())).collect(),
                refs: rows.iter().map(|r| (r.1.clone(), r.2.clone().unwrap_or_default())).collect(),
            });
        }
        Ok(EntityFilter(groups))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn words_in(g: &Group, text: &str) -> bool {
        let t = name_key(text);
        g.words.iter().any(|w| has_word(&t, w, g.plural))
    }

    /// A passage passes when each person and topic is linked to its source, or named in its text.
    pub fn passes_source(&self, kind: &str, id: &str, text: &str) -> bool {
        self.0.iter().all(|g| g.links.contains(&(kind.to_string(), id.to_string())) || Self::words_in(g, text))
    }

    /// A decision or to-do passes when each is named in it (or its chat's title), or was found at its message.
    pub fn passes_fact(&self, f: &Fact) -> bool {
        let src = f.source_id().to_string();
        self.0.iter().all(|g| g.refs.contains(&(src.clone(), f.message_id.clone().unwrap_or_default())) || Self::words_in(g, &format!("{} {}", f.text, f.chat_title)))
    }
}

/// Lines of notebooks a person said (by their speaker name) or that name a topic.
async fn notebook_lines(db: &SqlitePool, id: &str) -> AppResult<Vec<Value>> {
    let (kind, name): (String, String) = sqlx::query_as("SELECT kind, name FROM brain_entities WHERE id = ?1").bind(id).fetch_one(db).await?;
    let (mut words, _) = aliases_of(db, id).await?;
    words.push(name_key(&name));
    let rows: Vec<(String, String, String, String, String, i64)> = sqlx::query_as(
        "SELECT n.id, n.board_id, n.title, n.segments, n.speakers, n.created_at FROM notebooks n JOIN boards b ON b.id = n.board_id
          WHERE b.project_id IS NULL OR b.project_id NOT IN (SELECT id FROM brain_optout WHERE kind = 'project')",
    ).fetch_all(db).await?;
    let mut out = Vec::new();
    for (nid, board, title, segments, speakers, created) in rows {
        let names: Value = serde_json::from_str(&speakers).unwrap_or(json!({}));
        for seg in serde_json::from_str::<Vec<Value>>(&segments).unwrap_or_default() {
            let (text, who) = (seg["text"].as_str().unwrap_or_default(), crate::notebook::label(seg["speaker"].as_u64().unwrap_or(0) as usize, &names));
            let hit = if kind == "person" { words.contains(&name_key(&who)) } else { words.iter().any(|w| has_word(&name_key(text), w, true)) };
            if hit {
                let start = seg["start"].as_i64().unwrap_or(0);
                out.push(json!({ "notebookId": nid, "boardId": board, "title": title, "speaker": who, "text": text, "start": start, "at": created + start }));
            }
        }
    }
    out.sort_by_key(|l| std::cmp::Reverse(l["at"].as_i64().unwrap_or(0)));
    out.truncate(100);
    Ok(out)
}

fn item(kind: &str, id: &str, title: &str, reference: Option<&str>, at: i64, text: &str) -> Value {
    json!({ "kind": kind, "sourceId": id, "title": title, "ref": reference, "at": at, "text": text })
}

/// A person's or topic's page: their decisions and to-dos, the chats, boards, emails and notebook lines
/// they are in, each newest first and each openable.
pub async fn page(db: &SqlitePool, http: &reqwest::Client, id: &str) -> AppResult<Value> {
    let (kind, name, hidden): (String, String, bool) = sqlx::query_as("SELECT kind, name, hidden FROM brain_entities WHERE id = ?1").bind(id).fetch_optional(db).await?.ok_or_else(|| AppError::NotFound(format!("person or topic {id}")))?;
    let (aliases, emails) = aliases_of(db, id).await?;
    let filter = EntityFilter::load(db, &[id.to_string()]).await?;
    let facts: Vec<Fact> = brain::all_facts(db, None, None).await?.into_iter().filter(|f| filter.passes_fact(f)).take(100).collect();
    let mentions: Vec<(String, String, Option<String>, i64, String)> =
        sqlx::query_as(&sql("SELECT m.src_kind, m.src_id, m.ref, m.at, m.text FROM brain_mentions m WHERE m.entity_id = ?1 AND {visible} ORDER BY m.at DESC")).bind(id).fetch_all(db).await?;
    let (mut chats, mut mails, mut boards, mut other): (Vec<Value>, Vec<Value>, Vec<Value>, Vec<Value>) = Default::default();
    for (k, src, r, at, text) in &mentions {
        match k.as_str() {
            "chat" => {
                let title: String = sqlx::query_scalar("SELECT title FROM chats WHERE id = ?1").bind(src).fetch_one(db).await.unwrap_or_default();
                chats.push(item("chat", src, &title, r.as_deref(), *at, text));
            }
            "email" => {
                let subject: String = sqlx::query_scalar("SELECT subject FROM brain_mail WHERE id = ?1").bind(src).fetch_one(db).await.unwrap_or_default();
                mails.push(item("email", src, &subject, None, *at, ""));
            }
            _ => {}
        }
    }
    // Whatever else names them in the index: the words of the entity, kept to passages that pass the filter.
    let words = std::iter::once(name_key(&name)).chain(aliases.iter().cloned()).collect::<Vec<_>>().join(" ");
    let hits = brain::search(db, http, &Query { q: words, entities: vec![id.to_string()], limit: Some(100), sort: Some("date".into()), ..Default::default() }).await?;
    for h in hits {
        let Hit { kind, source_id, title, reference, at, text, .. } = h;
        let dup = |v: &[Value]| v.iter().any(|x| x["sourceId"] == source_id);
        let it = item(&kind, &source_id, &title, reference.as_deref(), at, &text);
        match kind.as_str() {
            "chat" if !dup(&chats) => chats.push(it),
            "email" if !dup(&mails) => mails.push(it),
            "board" if !dup(&boards) => boards.push(it),
            "memory" | "file" => other.push(it),
            _ => {}
        }
    }
    for v in [&mut chats, &mut mails, &mut boards, &mut other] {
        v.sort_by_key(|x| std::cmp::Reverse(x["at"].as_i64().unwrap_or(0)));
    }
    Ok(json!({
        "id": id, "kind": kind, "name": name, "hidden": hidden, "aliases": aliases, "emails": emails,
        "facts": facts, "chats": chats, "boards": boards, "emailsList": mails, "other": other,
        "notebookLines": notebook_lines(db, id).await?,
    }))
}

// ── the user's edits ─────────────────────────────────────────────────────────

/// Rename (kept when a longer name is found later), hide or show.
pub async fn update(db: &SqlitePool, id: &str, name: Option<&str>, hidden: Option<bool>) -> AppResult<()> {
    let kind: String = sqlx::query_scalar("SELECT kind FROM brain_entities WHERE id = ?1").bind(id).fetch_optional(db).await?.ok_or_else(|| AppError::NotFound(format!("person or topic {id}")))?;
    if let Some(n) = name.map(str::trim) {
        let key = if kind == "person" { format!("n:{}", name_key(n)) } else { format!("t:{}", topic_key(n)) };
        if n.is_empty() || key.len() <= 2 {
            return Err(AppError::Invalid("name is required".into()));
        }
        if owner(db, &kind, &key).await?.is_some_and(|o| o != id) {
            return Err(AppError::Invalid(format!("{n} is already a different {kind}; merge them instead")));
        }
        alias(db, &kind, &key, id).await?;
        sqlx::query("UPDATE brain_entities SET name = ?2, renamed = 1 WHERE id = ?1").bind(id).bind(n).execute(db).await?;
    }
    if let Some(h) = hidden {
        sqlx::query("UPDATE brain_entities SET hidden = ?2 WHERE id = ?1").bind(id).bind(h).execute(db).await?;
    }
    Ok(())
}

/// Make `from` part of `into`: its names, emails and mentions move, and what is found under those names later joins `into`.
pub async fn merge(db: &SqlitePool, from: &str, into: &str) -> AppResult<()> {
    if from == into {
        return Err(AppError::Invalid("pick a different person or topic to merge into".into()));
    }
    let kinds: Vec<String> = sqlx::query_scalar("SELECT kind FROM brain_entities WHERE id IN (?1, ?2)").bind(from).bind(into).fetch_all(db).await?;
    if kinds.len() != 2 {
        return Err(AppError::NotFound("person or topic".into()));
    }
    if kinds[0] != kinds[1] {
        return Err(AppError::Invalid("a person and a topic cannot be merged".into()));
    }
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    sqlx::query("UPDATE brain_entity_aliases SET entity_id = ?2 WHERE entity_id = ?1").bind(from).bind(into).execute(&mut *tx).await?;
    sqlx::query("UPDATE brain_mentions SET entity_id = ?2 WHERE entity_id = ?1").bind(from).bind(into).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM brain_entities WHERE id = ?1").bind(from).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn db() -> SqlitePool {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::query("PRAGMA foreign_keys = ON").execute(&db).await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        db
    }

    #[test]
    fn addresses_names_and_topics_are_read_into_keys() {
        assert_eq!(parse_address("\"Sam Taylor\" <Sam@Example.com>"), (Some("Sam Taylor".into()), Some("sam@example.com".into())));
        assert_eq!(parse_address("sam@example.com"), (None, Some("sam@example.com".into())));
        assert_eq!(parse_address("Sam"), (Some("Sam".into()), None));
        assert_eq!(split_addresses("\"Taylor, Sam\" <s@x.com>, me@x.com; Ana <a@x.com>").len(), 3);
        assert_eq!(name_key("  Sam   O'Brien. "), "sam o'brien");
        assert_eq!((topic_key("Sheds"), topic_key("the shed"), topic_key("Bonus"), topic_key("Glass")), ("shed".into(), "the shed".into(), "bonus".into(), "glass".into()));
        assert!(!usable_name("You") && !usable_name("Speaker 2") && !usable_name("a@b.com") && usable_name("Sam"));
        assert!(has_word("we asked sam about it", "sam", false) && !has_word("samuel", "sam", false));
        assert!(has_word("two sheds", "shed", true) && !has_word("two sheds", "shed", false));
    }

    #[tokio::test]
    async fn one_email_is_one_person_and_a_first_name_joins_the_only_one_who_has_it() {
        let db = db().await;
        let chat = person_for(&db, Some("Sam"), None).await.unwrap().unwrap();
        // The email's name is fuller: the bare "Sam" is the same person, and now has the email.
        let mail = person_for(&db, Some("Sam Taylor"), Some("Sam@example.com")).await.unwrap().unwrap();
        assert_eq!(chat, mail);
        assert_eq!(person_for(&db, None, Some("sam@example.com")).await.unwrap().unwrap(), chat, "the same email, any name");
        assert_eq!(person_for(&db, Some("Sam"), None).await.unwrap().unwrap(), chat, "a bare name already theirs");
        // Mail first, then a bare first name: only joined when the text names them in full.
        let dana = person_for(&db, Some("Dana Whitfield"), Some("dana@x.com")).await.unwrap().unwrap();
        assert_eq!(person_in(&db, Some("Dana"), None, "Dana Whitfield wrote").await.unwrap().unwrap(), dana);
        let priya = person_for(&db, Some("Priya Nair"), Some("priya@sup.com")).await.unwrap().unwrap();
        let stranger = person_in(&db, Some("Priya"), None, "Priya from the gym").await.unwrap().unwrap();
        assert_ne!(stranger, priya, "a bare name with no corroboration is not the one who has an email");
        assert_eq!(person_for(&db, Some("Priya"), None).await.unwrap().unwrap(), stranger);
        merge(&db, &stranger, &priya).await.unwrap();
        assert_eq!(person_for(&db, Some("Priya"), None).await.unwrap().unwrap(), priya, "merged by the user: it joins");
        let name: String = sqlx::query_scalar("SELECT name FROM brain_entities WHERE id = ?1").bind(&chat).fetch_one(&db).await.unwrap();
        assert_eq!(name, "Sam Taylor", "the fuller name is shown");
        // A second Sam makes "Sam" ambiguous: Sam Jones is a new person; the old email stays Sam Taylor's.
        let other = person_for(&db, Some("Sam Jones"), Some("sj@example.com")).await.unwrap().unwrap();
        assert_ne!(other, chat);
        assert_eq!(person_for(&db, None, Some("sam@example.com")).await.unwrap().unwrap(), chat);
        // The user, the assistant and a speaker label are not people.
        assert!(person_for(&db, Some("You"), None).await.unwrap().is_none());
        assert!(person_for(&db, Some("Speaker 1"), None).await.unwrap().is_none());
        // Topics: plural and singular are one.
        assert_eq!(topic_for(&db, "Sheds").await.unwrap(), topic_for(&db, "shed").await.unwrap());
    }

    #[test]
    fn robot_addresses_are_not_people() {
        for a in ["no-reply@x.com", "noreply@x.com", "Notifications@github.com", "mailer-daemon@x.com", "do_not_reply@x.com"] {
            assert!(automated(a), "{a}");
        }
        assert!(!automated("priya@supplier.com") && !automated("dana.whitfield@x.com"));
    }

    #[tokio::test]
    async fn mailings_and_robots_and_automation_chats_name_no_one_and_topics_are_offered_back() {
        let db = db().await;
        sqlx::query("INSERT INTO brain_mail_sources (id, enabled) VALUES ('s', 1)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO settings (key, value) VALUES ('google_connection', '{\"email\":\"Me.Myself@gmail.com\"}')").execute(&db).await.unwrap();
        for (i, (from, bulk)) in [("Deals Weekly <deals@shop.com>", 1), ("Bot <noreply@shop.com>", 0), ("Me <me.myself@gmail.com>", 0), ("Priya Nair <priya@sup.com>", 0)].iter().enumerate() {
            sqlx::query("INSERT INTO brain_mail (id, source_id, ext_id, subject, sender, recipients, at, body, bulk) VALUES (?1, 's', ?1, 'x', ?2, '', 1, '', ?3)").bind(i.to_string()).bind(from).bind(bulk).execute(&db).await.unwrap();
        }
        scan_mail(&db, 10).await.unwrap();
        let people = list(&db, Some("person"), None, false, false).await.unwrap();
        assert_eq!(people.iter().map(|p| p["name"].as_str().unwrap()).collect::<Vec<_>>(), vec!["Priya Nair"]);
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('a', 'A', 0, 0), ('b', 'B', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO triggers (id, name, kind, prompt, created_at, updated_at) VALUES ('t', 't', 'imap', 'p', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO trigger_runs (id, trigger_id, fired_at, source, event, status, step, chat_id) VALUES ('r', 't', 0, 's', '{}', 'done', 0, 'a')").execute(&db).await.unwrap();
        store_chat(&db, "a", "[]", &[("ana".into(), None)], &[("pump project".into(), None)]).await.unwrap();
        store_chat(&db, "b", "[]", &[("Priya".into(), None)], &[]).await.unwrap();
        assert_eq!(list(&db, Some("person"), None, false, false).await.unwrap().len(), 2, "no 'ana' from the automation chat; the chat's Priya is not the supplier");
        assert_eq!(top_topic_names(&db).await, vec!["pump project"]);
    }

    #[tokio::test]
    async fn merge_rename_and_hide_stick_for_what_is_found_later() {
        let db = db().await;
        let a = person_for(&db, Some("Samuel Okoro"), None).await.unwrap().unwrap();
        let b = person_for(&db, Some("Sammy"), None).await.unwrap().unwrap();
        assert_ne!(a, b);
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c', 'T', 0, 0)").execute(&db).await.unwrap();
        store_chat(&db, "c", "[]", &[("Sammy".into(), None), ("Samuel Okoro".into(), None)], &[("shed".into(), None)]).await.unwrap();
        assert_eq!(list(&db, Some("person"), None, false, false).await.unwrap().len(), 2);
        merge(&db, &b, &a).await.unwrap();
        let people = list(&db, Some("person"), None, false, false).await.unwrap();
        assert_eq!(people.len(), 1);
        assert_eq!(people[0]["sources"], 1, "both mentions are of one chat");
        assert_eq!(person_for(&db, Some("Sammy"), None).await.unwrap().unwrap(), a, "found later under the merged name, it joins");
        update(&db, &a, Some("Sam O."), None).await.unwrap();
        person_for(&db, Some("Samuel Adebayo Okoro"), None).await.unwrap();
        assert_eq!(list(&db, Some("person"), Some("sammy"), false, false).await.unwrap()[0]["name"], "Sam O.", "a chosen name is kept; its aliases still find it");
        let topic = topic_for(&db, "shed").await.unwrap().unwrap();
        assert!(merge(&db, &topic, &a).await.is_err(), "a person and a topic do not merge");
        update(&db, &a, None, Some(true)).await.unwrap();
        assert!(list(&db, Some("person"), None, false, false).await.unwrap().is_empty());
        assert_eq!(list(&db, Some("person"), None, true, false).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn the_default_topic_list_hides_single_source_topics_until_renamed_or_merged() {
        let db = db().await;
        for id in ["a", "b", "c"] {
            sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES (?1, ?1, 0, 0)").bind(id).execute(&db).await.unwrap();
        }
        // "Shed roof" and "shed roofs" are one topic, seen in two chats; "garden" and "pond" in one each.
        store_chat(&db, "a", "[]", &[], &[("Shed roof".into(), None), ("Garden".into(), None)]).await.unwrap();
        store_chat(&db, "b", "[]", &[], &[("shed roofs".into(), None), ("Pond".into(), None)]).await.unwrap();
        let names = |v: Vec<Value>| v.iter().map(|e| e["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(names(list(&db, Some("topic"), None, false, false).await.unwrap()), vec!["shed roof"]);
        assert_eq!(list(&db, Some("topic"), None, false, true).await.unwrap().len(), 3, "show all lists the single-source ones");
        let pond = topic_for(&db, "pond").await.unwrap().unwrap();
        update(&db, &pond, Some("Koi pond"), None).await.unwrap();
        assert_eq!(names(list(&db, Some("topic"), None, false, false).await.unwrap()), vec!["shed roof", "Koi pond"], "a renamed one shows");
        let garden = topic_for(&db, "garden").await.unwrap().unwrap();
        let lawn = topic_for(&db, "lawn").await.unwrap().unwrap();
        store_chat(&db, "c", "[]", &[], &[("lawn".into(), None)]).await.unwrap();
        assert_eq!(list(&db, Some("topic"), None, false, false).await.unwrap().len(), 2, "one source, not renamed: hidden");
        merge(&db, &lawn, &garden).await.unwrap();
        assert_eq!(list(&db, Some("topic"), None, false, false).await.unwrap().len(), 3, "a merged one shows");
    }

    #[tokio::test]
    async fn locked_and_left_out_chats_name_no_one() {
        let db = db().await;
        for (id, lock) in [("a", None), ("b", None), ("l", Some("chat"))] {
            sqlx::query("INSERT INTO chats (id, title, lock_kind, created_at, updated_at) VALUES (?1, ?1, ?2, 0, 0)").bind(id).bind(lock).execute(&db).await.unwrap();
            store_chat(&db, id, "[]", &[("Sam".into(), None)], &[("shed".into(), None)]).await.unwrap();
        }
        assert_eq!(list(&db, Some("person"), None, false, false).await.unwrap()[0]["sources"], 2, "the locked chat is not counted");
        brain::set_optout(&db, "chat", "b", true).await.unwrap();
        assert_eq!(list(&db, Some("person"), None, false, false).await.unwrap()[0]["sources"], 1);
        brain::set_optout(&db, "chat", "a", true).await.unwrap();
        assert!(list(&db, None, None, false, false).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_filter_keeps_what_names_or_is_linked_to_each_person_and_topic() {
        let db = db().await;
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c1', 'Garden', 0, 0), ('c2', 'Other', 0, 0)").execute(&db).await.unwrap();
        store_chat(&db, "c1", "[]", &[("Sam".into(), Some(("m1".into(), 5, "Sam said".into())))], &[]).await.unwrap();
        store_chat(&db, "c2", "[]", &[], &[("shed".into(), None)]).await.unwrap();
        let f = EntityFilter::load(&db, &["sam".into()]).await.unwrap();
        assert!(f.passes_source("chat", "c1", "unrelated words"), "linked: Sam was in that chat");
        assert!(f.passes_source("board", "b", "Sam's list"), "named in the text");
        assert!(!f.passes_source("board", "b", "Samuel's list") && !f.passes_source("chat", "c2", "x"));
        let both = EntityFilter::load(&db, &["Sam".into(), "Sheds".into()]).await.unwrap();
        assert!(both.passes_source("chat", "c1", "we built the shed") && !both.passes_source("chat", "c1", "we built a fence"), "each one must hold");
        assert!(EntityFilter::load(&db, &["nobody".into()]).await.is_err());
        let fact = |text: &str, msg: &str| Fact { id: "f".into(), kind: "decision".into(), text: text.into(), chat_id: "c1".into(), chat_title: "Garden".into(), message_id: Some(msg.into()), at: 1, mail_id: None, board_id: None };
        assert!(f.passes_fact(&fact("Build it in May", "m1")), "found at that message");
        assert!(!f.passes_fact(&fact("Build it in May", "m9")));
        assert!(f.passes_fact(&fact("Sam builds it", "m9")));
    }

    #[tokio::test]
    async fn a_locked_chats_topics_are_not_offered_to_the_model() {
        let db = db().await;
        for (id, lock) in [("a", None), ("l", Some("chat"))] {
            sqlx::query("INSERT INTO chats (id, title, lock_kind, created_at, updated_at) VALUES (?1, ?1, ?2, 0, 0)").bind(id).bind(lock).execute(&db).await.unwrap();
        }
        store_chat(&db, "a", "[]", &[], &[("shed".into(), None)]).await.unwrap();
        store_chat(&db, "l", "[]", &[], &[("adoption".into(), None)]).await.unwrap();
        assert_eq!(top_topic_names(&db).await, ["shed"]);
    }

    #[tokio::test]
    async fn mail_that_names_no_one_does_not_keep_older_mail_from_being_read() {
        let db = db().await;
        sqlx::query("INSERT INTO brain_mail_sources (id, enabled) VALUES ('s', 1)").execute(&db).await.unwrap();
        for (id, from, at, bulk) in [("old", "Priya Nair <priya@sup.com>", 1, 0), ("n1", "Deals <d@shop.com>", 2, 1), ("n2", "Deals <d@shop.com>", 3, 1)] {
            sqlx::query("INSERT INTO brain_mail (id, source_id, ext_id, subject, sender, recipients, at, body, bulk) VALUES (?1, 's', ?1, 'x', ?2, '', ?3, '', ?4)").bind(id).bind(from).bind(at).bind(bulk).execute(&db).await.unwrap();
        }
        for _ in 0..3 {
            scan_mail(&db, 2).await.unwrap();
        }
        assert_eq!(list(&db, Some("person"), None, false, false).await.unwrap().len(), 1);
    }
}
