//! Built-in memory (0.22.x memory manager).
//!
//! Two ways a memory reaches the model:
//! - **Pinned** memories sit in the system prompt every turn. They change only
//!   when the user pins or edits one, so they keep the prefix cache.
//! - **Everything else** is recalled per turn: ranked by keyword overlap with
//!   the user's message (IDF-weighted, so a rare word counts more than a common
//!   one), filled greedily into `memoryBudgetTokens`, and sent as a note after
//!   the message rather than in the system prompt, where a list that changes
//!   every turn would cost the cache for the whole conversation.
//!
//! No embeddings: the app has none to reuse, and for a few dozen one-line
//! facts keyword overlap finds the right ones at no cost per turn.

use crate::commands::usage::estimate_tokens;
use crate::db::models::Memory;
use crate::error::AppResult;
use crate::llm::types::{Tool, ToolFunction};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};

/// Default per-scope entry cap when the user hasn't overridden it. The oldest
/// entries in a scope are trimmed once it exceeds this.
const DEFAULT_SCOPE_LIMIT: i64 = 50;

/// Default `memoryBudgetTokens`: what pinned plus recalled memories may cost a
/// turn. About a dozen one-line facts.
pub const DEFAULT_BUDGET: i64 = 400;

pub const MEMORY_COLS: &str =
    "id, scope, scope_id, content, created_at, updated_at, pinned, source, origin_chat_id, parent_id, title, label, contents_changed_at";

/// Default `memoryTopicLimit`: topics per scope, which keeps the map short.
const DEFAULT_TOPIC_LIMIT: i64 = 20;

/// Topic levels a scope may nest.
pub const MAX_DEPTH: usize = 3;

/// How many characters of an id the model sees and may pass back.
const SHORT_ID: usize = 8;

pub fn definitions() -> Vec<Tool> {
    vec![
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "save_memory".into(),
                description:
                    "Save a stable preference, decision or fact for later turns and chats, not \
                     transient detail. One fact per entry, in the narrowest scope that fits; a \
                     near-copy updates the saved one. Give every fact a `topic`: one from the \
                     topic map, or a new short one (\"Release\", \"Testing\") that related facts \
                     can share. Without one it lands at the top level unless a topic's words match. \
                     Give a fact a 1-3 word `label` too: listings show it instead of the whole fact."
                        .into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "content": { "type": "string", "description": "The fact, as one sentence. For a topic: its summary." },
                        "scope": {
                            "type": "string",
                            "enum": ["chat", "project", "app"],
                            "default": "chat",
                            "description": "'chat': this conversation. 'project': this project's chats (none: stays in the chat). 'app': every chat."
                        },
                        "user_stated": {
                            "type": "boolean",
                            "description": "True if the user said it, false if you inferred it."
                        },
                        "id": { "type": "string", "description": "A memory to rewrite; with only `topic`, moves it." },
                        "topic": { "type": "string", "description": "Topic path, e.g. \"Release\" or \"Release/Signing\"; missing ones are made; \"\" with `id` moves it to the top level." },
                        "title": { "type": "string", "description": "Makes a topic of this name, or with `id` renames one." },
                        "label": { "type": "string", "description": "A fact's short title, 1-3 words (\"Signing keys\"); with `id`, retitles it. Without one it is the fact's first words." }
                    }
                }),
            },
        },
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "read_memory".into(),
                description:
                    "Memories relevant to each message are already in context. Call this to search \
                     for others or open a topic; with neither, lists the top level (facts by label, \
                     topics with what they hold)."
                        .into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Words to search for." },
                        "topic": { "type": "string", "description": "Topic path or id to open; a fact's id gives it in full." },
                        "scope": {
                            "type": "string",
                            "enum": ["chat", "project", "app"],
                            "description": "Only this scope."
                        }
                    }
                }),
            },
        },
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "delete_memory".into(),
                description: "Forget a stale or wrong memory by its id. A deleted topic's contents move up a level.".into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "id": { "type": "string", "description": "The memory's id (the short form is fine)." }
                    },
                    "required": ["id"]
                }),
            },
        },
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "ask_everything".into(),
                description: "Search all the user's chats, boards, memories and files, and decisions and to-dos \
                     from their chats (\"what did I decide about X\"); person and topic narrow it (\"what did Sam and I decide about the shed\"). Cite results as [n]."
                    .into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "kinds": { "type": "array", "items": { "enum": ["chat", "board", "memory", "file"] } },
                        "person": { "type": "string", "description": "Only what this person is in (a name from Everything's People & Topics)" },
                        "topic": { "type": "string", "description": "Only what this topic is in" }
                    },
                    "required": ["query"]
                }),
            },
        },
    ]
}

// ─── Settings ────────────────────────────────────────────────────────────────

async fn app_setting(db: &SqlitePool, key: &str) -> Option<Value> {
    let raw: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
        .fetch_optional(db)
        .await
        .ok()
        .flatten();
    raw.and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get(key).cloned())
}

async fn scope_limit(db: &SqlitePool) -> i64 {
    app_setting(db, "memoryScopeLimit")
        .await
        .and_then(|n| n.as_i64())
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_SCOPE_LIMIT)
}

async fn topic_limit(db: &SqlitePool) -> i64 {
    app_setting(db, "memoryTopicLimit")
        .await
        .and_then(|n| n.as_i64())
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_TOPIC_LIMIT)
}

/// `memoryBudgetTokens`; 0 turns recall off (pinned memories still go).
pub async fn budget(db: &SqlitePool) -> i64 {
    app_setting(db, "memoryBudgetTokens")
        .await
        .and_then(|n| n.as_i64())
        .filter(|n| *n >= 0)
        .unwrap_or(DEFAULT_BUDGET)
}

// ─── Scope ───────────────────────────────────────────────────────────────────

/// The project a chat belongs to, if any.
async fn chat_project_id(db: &SqlitePool, chat_id: &str) -> Option<String> {
    sqlx::query_scalar::<_, Option<String>>("SELECT project_id FROM chats WHERE id = ?1")
        .bind(chat_id)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .flatten()
}

/// The stored scope for a name the model or the user gave: "app" (and the old
/// "global") → "global"; "project"; "chat". `None` for anything else.
pub fn stored_scope(name: &str) -> Option<&'static str> {
    match name.trim().to_ascii_lowercase().as_str() {
        "app" | "global" => Some("global"),
        "project" => Some("project"),
        "chat" => Some("chat"),
        _ => None,
    }
}

/// The tools' name for a stored scope: "global" reads "app".
fn tool_scope(stored: &str) -> &str {
    if stored == "global" { "app" } else { stored }
}

/// Resolve a requested scope + chat into a concrete (scope, scope_id), and a
/// note when it went somewhere other than asked: 'project' stays in the chat
/// when the chat has no project (the narrower place, so nothing spreads that
/// the model meant for a few chats). Unknown names are 'chat'.
async fn resolve_scope(db: &SqlitePool, chat_id: &str, requested: &str) -> (String, Option<String>, Option<&'static str>) {
    match stored_scope(requested) {
        Some("global") => ("global".into(), None, None),
        Some("project") => match chat_project_id(db, chat_id).await {
            Some(pid) => ("project".into(), Some(pid), None),
            None => (
                "chat".into(),
                Some(chat_id.into()),
                Some("This chat is in no project, so it was saved to this chat only. Use scope 'app' if every chat should know it."),
            ),
        },
        _ => ("chat".into(), Some(chat_id.into()), None),
    }
}

/// Who sees a memory saved in `scope`, in the tools' words.
fn saved_to(scope: &str) -> &'static str {
    match scope {
        "global" => "app: every chat",
        "project" => "project: every chat in this project",
        _ => "chat: only this conversation",
    }
}

/// SQL: the rows the code running now may see. Not a chat memory of a chat
/// under a lock its holder hasn't opened, nor one remembered in such a chat.
/// `?{p}` binds `chat_lock::hidden_chats_json`.
pub fn visible_sql(p: usize) -> String {
    format!(
        "(scope <> 'chat' OR scope_id NOT IN (SELECT value FROM json_each(?{p})))
         AND (origin_chat_id IS NULL OR origin_chat_id NOT IN (SELECT value FROM json_each(?{p})))"
    )
}

/// A topic's summary is stale once something under it changed after it was
/// written: a fact added or edited since, or one moved out or deleted since.
pub fn is_stale(topic: &Memory, under: &[&Memory]) -> bool {
    under.iter().any(|c| c.updated_at > topic.updated_at)
        || topic.contents_changed_at.is_some_and(|at| at > topic.updated_at)
}

/// Every memory that applies in a chat: global, its project's, its own —
/// less what a locked chat keeps hidden, with topics lifted past what it hides.
pub async fn applicable(db: &SqlitePool, chat_id: &str) -> AppResult<Vec<Memory>> {
    let project_id = chat_project_id(db, chat_id).await;
    let hidden = crate::chat_lock::hidden_chats_json(db).await?;
    let rows = sqlx::query_as::<_, Memory>(&format!(
        "SELECT {MEMORY_COLS} FROM memories
         WHERE (scope = 'global'
            OR (scope = 'project' AND scope_id = ?1)
            OR (scope = 'chat' AND scope_id = ?2))
           AND {}
         ORDER BY created_at",
        visible_sql(3)
    ))
    .bind(project_id)
    .bind(chat_id)
    .bind(hidden)
    .fetch_all(db)
    .await?;
    lifted(db, rows).await
}

/// What one scope holds that this turn may see, newest first, topics lifted.
async fn scope_rows(db: &SqlitePool, scope: &str, scope_id: Option<&str>) -> AppResult<Vec<Memory>> {
    let rows = sqlx::query_as::<_, Memory>(&format!(
        "SELECT {MEMORY_COLS} FROM memories
         WHERE scope = ?1 AND ((?2 IS NULL AND scope_id IS NULL) OR scope_id = ?2) AND {}
         ORDER BY updated_at DESC",
        visible_sql(3)
    ))
    .bind(scope)
    .bind(scope_id)
    .bind(crate::chat_lock::hidden_chats_json(db).await?)
    .fetch_all(db)
    .await?;
    lifted(db, rows).await
}

/// A memory that applies in this chat, by full id or by the short prefix the
/// model was shown. `None` when nothing, or more than one entry, matches — so
/// a turn can't rewrite or forget another chat's or project's memory.
async fn by_id(db: &SqlitePool, chat_id: &str, id: &str) -> AppResult<Option<Memory>> {
    let id = id.trim().trim_matches(|c| c == '[' || c == ']');
    if id.len() < 4 {
        return Ok(None);
    }
    let rows: Vec<Memory> = applicable(db, chat_id).await?.into_iter().filter(|m| m.id.starts_with(id)).collect();
    Ok(match rows.len() {
        1 => rows.into_iter().next(),
        _ => rows.into_iter().find(|m| m.id == id),
    })
}

fn short(id: &str) -> &str {
    id.char_indices().nth(SHORT_ID).map_or(id, |(i, _)| &id[..i])
}

fn is_user(m: &Memory) -> bool {
    m.source.as_deref() == Some("user")
}

// ─── Topics ──────────────────────────────────────────────────────────────────
//
// A topic is a row with a title; its content is a short summary. Facts and
// topics sit under a topic of the same scope (`parent_id`), at most
// `MAX_DEPTH` topic levels deep. Everything that reads the tree reads it
// *lifted*: a row whose topic this turn can't see (a locked chat's) shows
// under the nearest topic it can, or at the top level, so a hidden topic's
// title never surfaces and its visible contents don't vanish with it.

pub fn is_topic(m: &Memory) -> bool {
    m.title.is_some()
}

fn title(m: &Memory) -> &str {
    m.title.as_deref().unwrap_or("")
}

/// A fact's short title: the one given, or else its first three content words
/// (no model call).
pub fn label(m: &Memory) -> String {
    m.label.clone().filter(|l| !l.trim().is_empty()).unwrap_or_else(|| auto_label(&m.content))
}

/// The first three meaningful words (or else the first three), first letter capitalised:
/// "Release builds are signed in CI" → "Release builds signed".
pub fn auto_label(content: &str) -> String {
    let picked: Vec<&str> = content
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| w.chars().count() >= 3 && !STOPWORDS.contains(&w.to_lowercase().as_str()))
        .take(3)
        .collect();
    // Only short or common words ("The user uses Go"): its first words, never an empty title.
    let out = if picked.is_empty() { content.split_whitespace().take(3).collect::<Vec<_>>().join(" ") } else { picked.join(" ") };
    let mut cs = out.chars();
    cs.next().map_or(out.clone(), |f| f.to_uppercase().chain(cs).collect())
}

/// A given label, held to three words and 40 characters; `None` when blank.
pub fn clean_label(given: &str) -> Option<String> {
    let l: String = given.split_whitespace().take(3).collect::<Vec<_>>().join(" ").chars().take(40).collect();
    (!l.is_empty()).then_some(l)
}

/// Every row's stored parent, hidden rows included: what lifting and the
/// structure checks climb.
async fn parents(db: &SqlitePool) -> AppResult<HashMap<String, Option<String>>> {
    Ok(sqlx::query_as::<_, (String, Option<String>)>("SELECT id, parent_id FROM memories")
        .fetch_all(db)
        .await?
        .into_iter()
        .collect())
}

/// Point each row's `parent_id` at its nearest ancestor in `visible`,
/// climbing `parents` past the ones that aren't (hidden, or gone).
pub fn lift(rows: &mut [Memory], parents: &HashMap<String, Option<String>>, visible: &HashSet<String>) {
    for m in rows.iter_mut() {
        let mut p = m.parent_id.take();
        let mut hops = 0;
        while let Some(id) = &p {
            if visible.contains(id) {
                break;
            }
            hops += 1;
            // A cycle could only come from a bad hand edit; the top level ends it.
            p = if hops > parents.len() { None } else { parents.get(id).cloned().flatten() };
        }
        m.parent_id = p;
    }
}

pub async fn lifted(db: &SqlitePool, mut rows: Vec<Memory>) -> AppResult<Vec<Memory>> {
    let visible: HashSet<String> = rows.iter().map(|m| m.id.clone()).collect();
    if rows.iter().any(|m| m.parent_id.as_ref().is_some_and(|p| !visible.contains(p))) {
        lift(&mut rows, &parents(db).await?, &visible);
    }
    Ok(rows)
}

fn index(rows: &[Memory]) -> HashMap<&str, &Memory> {
    rows.iter().map(|m| (m.id.as_str(), m)).collect()
}

/// `m`'s topics, top level first.
fn ancestors<'a>(by_id: &HashMap<&str, &'a Memory>, m: &Memory) -> Vec<&'a Memory> {
    let mut out: Vec<&Memory> = Vec::new();
    let mut p = m.parent_id.as_deref();
    while let Some(t) = p.and_then(|id| by_id.get(id)) {
        if out.len() > by_id.len() {
            break;
        }
        out.push(t);
        p = t.parent_id.as_deref();
    }
    out.reverse();
    out
}

/// "Release process › Signing": the topics a row sits under.
fn crumb(chain: &[&Memory]) -> String {
    chain.iter().map(|t| title(t)).collect::<Vec<_>>().join(" › ")
}

/// The breadcrumb of the topic `parent` (itself included), "" at the top level.
fn crumb_at(rows: &[Memory], parent: Option<&str>) -> String {
    let by = index(rows);
    match parent.and_then(|id| by.get(id)) {
        Some(t) => {
            let mut chain = ancestors(&by, t);
            chain.push(t);
            crumb(&chain)
        }
        None => String::new(),
    }
}

/// A topic path as the model writes it: "Release/Signing", or the breadcrumb
/// it was shown, "Release › Signing".
fn path_parts(path: &str) -> Vec<&str> {
    path.split(['/', '›']).map(str::trim).filter(|s| !s.is_empty()).collect()
}

fn child_topic<'a>(rows: &'a [Memory], parent: Option<&str>, name: &str) -> Option<&'a Memory> {
    rows.iter().find(|m| {
        is_topic(m) && m.parent_id.as_deref() == parent && title(m).eq_ignore_ascii_case(name)
    })
}

/// The topic at `path` among `rows` (one scope), or `None`.
fn find_path<'a>(rows: &'a [Memory], path: &str) -> Option<&'a Memory> {
    let mut at: Option<&Memory> = None;
    for part in path_parts(path) {
        at = Some(child_topic(rows, at.map(|t| t.id.as_str()), part)?);
    }
    at
}

/// Topic levels in `id`'s subtree, itself included; 0 for a fact.
fn height(raw: &[Memory], id: &str, left: usize) -> usize {
    match raw.iter().find(|m| m.id == id) {
        Some(m) if is_topic(m) && left > 0 => {
            1 + raw
                .iter()
                .filter(|c| c.parent_id.as_deref() == Some(id))
                .map(|c| height(raw, &c.id, left - 1))
                .max()
                .unwrap_or(0)
        }
        _ => 0,
    }
}

/// `id` and everything under it.
pub fn subtree(raw: &[Memory], id: &str) -> Vec<String> {
    let mut out = vec![id.to_string()];
    let mut i = 0;
    while i < out.len() {
        let kids: Vec<String> = raw
            .iter()
            .filter(|c| c.parent_id.as_deref() == Some(out[i].as_str()) && !out.contains(&c.id))
            .map(|c| c.id.clone())
            .collect();
        out.extend(kids);
        i += 1;
    }
    out
}

/// May `node` (a new row when it isn't in `raw`; `topic` says which kind)
/// go under `parent` in (scope, scope_id)? `raw` is every row, hidden ones
/// included; `visible`, the ids this caller may see. The parent must be a
/// visible topic of that scope, not the node or one of its own, and the
/// nesting stays within `MAX_DEPTH`.
pub fn check_parent(
    raw: &[Memory],
    visible: &HashSet<String>,
    (scope, scope_id): (&str, Option<&str>),
    node: &str,
    topic: bool,
    parent: &str,
) -> Result<(), String> {
    let by = index(raw);
    let Some(p) = by
        .get(parent)
        .filter(|p| is_topic(p) && visible.contains(&p.id) && p.scope == scope && p.scope_id.as_deref() == scope_id)
    else {
        return Err(format!("no topic {parent} in that scope"));
    };
    let mut depth = 0;
    let mut at = Some(*p);
    while let Some(t) = at {
        if t.id == node {
            return Err("a topic can't go under itself or one of its own topics".into());
        }
        depth += 1;
        if depth > raw.len() {
            break;
        }
        at = t.parent_id.as_deref().and_then(|id| by.get(id).copied());
    }
    let own = if by.contains_key(node) { height(raw, node, MAX_DEPTH + 1) } else { topic as usize };
    if depth + own > MAX_DEPTH {
        return Err(format!("topics nest at most {MAX_DEPTH} deep"));
    }
    Ok(())
}

/// `check_parent` against the database, as the caller sees it.
pub async fn parent_ok(
    db: &SqlitePool,
    place: (&str, Option<&str>),
    node: &str,
    topic: bool,
    parent: &str,
) -> AppResult<Result<(), String>> {
    let raw = sqlx::query_as::<_, Memory>(&format!("SELECT {MEMORY_COLS} FROM memories"))
        .fetch_all(db)
        .await?;
    let visible: HashSet<String> =
        sqlx::query_scalar(&format!("SELECT id FROM memories WHERE {}", visible_sql(1)))
            .bind(crate::chat_lock::hidden_chats_json(db).await?)
            .fetch_all(db)
            .await?
            .into_iter()
            .collect();
    Ok(check_parent(&raw, &visible, place, node, topic, parent))
}

/// Delete one memory. A topic's children (hidden ones too) move up to its
/// parent in the same transaction, so nothing goes with it. Returns their ids.
pub async fn delete_node(db: &SqlitePool, id: &str) -> AppResult<Vec<String>> {
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let kids: Vec<String> = sqlx::query_scalar(
        "UPDATE memories SET parent_id = (SELECT parent_id FROM memories WHERE id = ?1)
         WHERE parent_id = ?1 RETURNING id",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM memories WHERE id = ?1").bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(kids)
}

#[allow(clippy::too_many_arguments)]
async fn new_row(
    db: &SqlitePool,
    (scope, scope_id): (&str, Option<&str>),
    content: &str,
    (title, label): (Option<&str>, Option<&str>),
    parent: Option<&str>,
    user_stated: bool,
    chat_id: &str,
    now: i64,
) -> AppResult<String> {
    let id = uuid::Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO memories (id, scope, scope_id, content, created_at, updated_at, source, origin_chat_id, parent_id, title, label)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6, ?7, ?8, ?9, ?10)",
    )
    .bind(&id)
    .bind(scope)
    .bind(scope_id)
    .bind(content)
    .bind(now)
    .bind(if user_stated { "user" } else { "model" })
    .bind(chat_id)
    .bind(parent)
    .bind(title)
    .bind(label)
    .execute(db)
    .await?;
    Ok(id)
}

/// The topic at `path` in this scope, made where missing (by the model, in
/// this chat). `Ok(Err(why))` past the depth or the topic cap, with nothing
/// made. Returns the topic (`None`: the top level) and the ids it made.
async fn ensure_path(
    db: &SqlitePool,
    rows: &[Memory],
    place: (&str, Option<&str>),
    path: &str,
    chat_id: &str,
    now: i64,
) -> AppResult<Result<(Option<String>, Vec<String>), String>> {
    let parts = path_parts(path);
    if parts.len() > MAX_DEPTH {
        return Ok(Err(format!("topics nest at most {MAX_DEPTH} deep")));
    }
    let mut parent: Option<String> = None;
    let mut found = 0;
    for part in &parts {
        match child_topic(rows, parent.as_deref(), part) {
            Some(t) => parent = Some(t.id.clone()),
            None => break,
        }
        found += 1;
    }
    let missing = parts.len() - found;
    if missing == 0 {
        return Ok(Ok((parent, vec![])));
    }
    let topics = rows.iter().filter(|m| is_topic(m)).count() as i64;
    let limit = topic_limit(db).await;
    if topics + missing as i64 > limit {
        return Ok(Err(format!(
            "this scope already has {topics} of its {limit} topics: reuse one (read_memory lists them)"
        )));
    }
    let mut made = Vec::new();
    for part in &parts[found..] {
        let id = new_row(db, place, "", (Some(part), None), parent.as_deref(), false, chat_id, now).await?;
        made.push(id.clone());
        parent = Some(id);
    }
    Ok(Ok((parent, made)))
}

/// Where a new fact most likely belongs, by the words it shares with each
/// topic: its title and path (counted double for its own title), its summary
/// and the facts directly under it. Filed only on a clear match — a title or
/// path word in common, or three words otherwise — else the top level. Also
/// returns up to three other topics (paths) that share a word, best first, so
/// the model can move it in the same turn.
pub fn auto_file(rows: &[Memory], content: &str) -> (Option<String>, Vec<String>) {
    let fact = word_set(content);
    let topics: Vec<&Memory> = rows.iter().filter(|m| is_topic(m)).collect();
    if topics.is_empty() || fact.is_empty() {
        return (None, vec![]);
    }
    let by = index(rows);
    let docs: Vec<(HashSet<String>, HashSet<String>, HashSet<String>)> = topics
        .iter()
        .map(|t| {
            let own = word_set(title(t));
            let mut named = own.clone();
            for a in ancestors(&by, t) {
                named.extend(word_set(title(a)));
            }
            let mut all = named.clone();
            all.extend(word_set(&t.content));
            for f in rows.iter().filter(|f| !is_topic(f) && f.parent_id.as_deref() == Some(t.id.as_str())) {
                all.extend(word_set(&f.content));
            }
            (own, named, all)
        })
        .collect();
    let mut df: HashMap<&str, f64> = HashMap::new();
    for (_, _, all) in &docs {
        for w in all {
            *df.entry(w.as_str()).or_default() += 1.0;
        }
    }
    let n = topics.len() as f64;
    let mut scored: Vec<(usize, f64, bool)> = docs
        .iter()
        .enumerate()
        .filter_map(|(i, (own, named, all))| {
            let shared: Vec<&String> = fact.iter().filter(|w| all.contains(*w)).collect();
            if shared.is_empty() {
                return None;
            }
            let score: f64 = shared
                .iter()
                .map(|w| (1.0 + n / df[w.as_str()]).ln() * if own.contains(*w) { 2.0 } else { 1.0 })
                .sum();
            let clear = shared.iter().any(|w| named.contains(*w)) || shared.len() >= 3;
            Some((i, score, clear))
        })
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let path = |i: usize| crumb_at(rows, Some(topics[i].id.as_str()));
    let best = scored.first().filter(|s| s.2).map(|s| topics[s.0].id.clone());
    let skip = best.is_some() as usize;
    (best, scored.iter().skip(skip).take(3).map(|s| path(s.0)).collect())
}

// ─── Words ───────────────────────────────────────────────────────────────────

const STOPWORDS: &[&str] = &[
    "the", "and", "for", "are", "but", "not", "you", "your", "all", "any", "can", "had", "has",
    "have", "her", "his", "how", "its", "our", "out", "she", "they", "them", "their", "this",
    "that", "these", "those", "with", "from", "into", "onto", "was", "were", "will", "would",
    "should", "could", "what", "when", "where", "which", "who", "why", "about", "than", "then",
    "there", "here", "also", "just", "like", "does", "did", "doing", "done", "use", "uses",
    "used", "using", "want", "wants", "make", "please", "user", "users", "some", "very", "one",
    "each", "more", "most", "only", "over", "such", "too", "may", "might", "must", "shall", "it's",
    "i'm", "let", "get", "got",
];

/// Lower-cased content words, crudely stemmed so "tests"/"testing" meet "test".
pub fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .map(|w| w.trim_matches('\''))
        .filter(|w| w.chars().count() >= 3 && !STOPWORDS.contains(w))
        .map(stem)
        .collect()
}

fn stem(w: &str) -> String {
    let mut s = w.to_string();
    let mut cut = false;
    if s.len() > 4 && s.ends_with("ies") {
        s.truncate(s.len() - 3);
        s.push('y');
    } else if s.len() >= 6 && s.ends_with("ing") {
        s.truncate(s.len() - 3);
        cut = true;
    } else if s.len() >= 5 && s.ends_with("ed") {
        s.truncate(s.len() - 2);
        cut = true;
    } else if s.len() >= 4 && s.ends_with('s') && !s.ends_with("ss") {
        s.pop();
    }
    // "tagged" → "tagg" → "tag", but "calling" stays "call".
    let b = s.as_bytes();
    if cut && b.len() >= 3 && b[b.len() - 1] == b[b.len() - 2] && !b"aeiouylsz".contains(&b[b.len() - 1]) {
        s.pop();
    }
    // "release", "releases" and "released" all end up "releas".
    if s.len() >= 4 && s.ends_with('e') {
        s.pop();
    }
    s
}

pub(crate) fn word_set(text: &str) -> HashSet<String> {
    words(text).into_iter().collect()
}

/// How a new fact relates to one already saved in the same scope.
#[derive(Debug, PartialEq)]
pub enum Overlap {
    None,
    /// Says the same, or less: keep the saved one.
    Covered,
    /// Says the same with more, or close enough to be a rewording: replace.
    Replaces,
}

/// The words a sentence says no to: the next content word after "not", "no", "never" or an "n't".
fn negated(text: &str) -> HashSet<String> {
    let text = text.to_lowercase().replace('’', "'");
    let mut out = HashSet::new();
    let mut no = false;
    for t in text.split(|c: char| !(c.is_alphanumeric() || c == '\'')) {
        if matches!(t, "not" | "no" | "never") || t.ends_with("n't") {
            no = true;
        } else if let Some(w) = words(t).pop().filter(|_| no) {
            out.insert(w);
            no = false;
        }
    }
    out
}

/// What `words` leaves out as too short and yet tells two facts apart: "port 80", "floor 3", "UK", "vitamin C".
fn details(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() < 3 && !matches!(*t, "" | "A" | "I"))
        .filter(|t| t.chars().any(|c| c.is_ascii_digit()) || t.chars().all(|c| c.is_ascii_uppercase()))
        .map(str::to_lowercase)
}

/// Near-identical by content words: Jaccard ≥ 0.8, or one wholly contains the
/// other (at three words or more, so "uses rust" doesn't swallow everything).
pub fn overlap(new: &str, saved: &str) -> Overlap {
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    if norm(new) == norm(saved) {
        return Overlap::Covered;
    }
    let (mut a, mut b) = (word_set(new), word_set(saved));
    if a.is_empty() || b.is_empty() {
        return Overlap::None;
    }
    a.extend(details(new));
    b.extend(details(saved));
    let inter = a.intersection(&b).count();
    // The same words turned round ("don't deploy on Fridays") is a correction: the newer one stands.
    let (not_new, not_saved) = (negated(new), negated(saved));
    let turned = not_new.iter().any(|w| b.contains(w) && !not_saved.contains(w))
        || not_saved.iter().any(|w| a.contains(w) && !not_new.contains(w));
    if turned && (inter == a.len().min(b.len()) && inter >= 2 || inter as f64 / a.union(&b).count() as f64 >= 0.8) {
        return Overlap::Replaces;
    }
    if inter == a.len() && a.len() >= 3 {
        return Overlap::Covered;
    }
    if inter == b.len() && b.len() >= 3 {
        return Overlap::Replaces;
    }
    if inter as f64 / a.union(&b).count() as f64 >= 0.8 {
        Overlap::Replaces
    } else {
        Overlap::None
    }
}

// ─── Recall ──────────────────────────────────────────────────────────────────

/// The line a memory costs in the prompt.
fn line(m: &Memory) -> String {
    format!("- [{}] {}", short(&m.id), m.content.trim())
}

fn line_tokens(m: &Memory) -> i64 {
    estimate_tokens(line(m).chars().count() as i64 + 1)
}

const RECALL_HEADER: &str =
    "# Recalled memories\nSaved facts that may bear on this message ([id] for save_memory/delete_memory):";
const PINNED_HEADER: &str =
    "# Memory\nPinned facts, true in every turn ([id] for save_memory/delete_memory):";

const MAP_HEADER: &str = "# Memory topics (read_memory {topic} opens one)";

/// The words of `text` that the message `q` has too.
fn shared(text: &str, q: &HashSet<String>) -> HashSet<String> {
    words(text).into_iter().filter(|w| q.contains(w)).collect()
}

/// By topic id: the breadcrumb of what sits in it, and the words its path (titles and summaries) shares with `q`.
/// Worked out once for each topic, not for each fact: there can be thousands of those.
fn paths<'a>(cands: &'a [Memory], q: &HashSet<String>) -> HashMap<&'a str, (String, HashSet<String>)> {
    let by = index(cands);
    let mut out = HashMap::new();
    for m in cands {
        let Some(p) = m.parent_id.as_deref() else { continue };
        out.entry(p).or_insert_with(|| {
            let chain = ancestors(&by, m);
            let words = chain.iter().flat_map(|t| shared(&format!("{} {}", title(t), t.content), q)).collect();
            (crumb(&chain), words)
        });
    }
    out
}

/// The header a group of recalled facts under one topic costs.
fn crumb_tokens(c: &str) -> i64 {
    if c.is_empty() { 0 } else { estimate_tokens(c.chars().count() as i64 + 2) }
}

/// Rank unpinned facts against a message and fill `budget` tokens, headers
/// included. Returns the chosen indices into `cands`, best first, and what
/// they cost.
///
/// Score: the IDF of each message word the fact shares, plus half that for a
/// word only its topic path has (so a message about "signing" brings in what
/// sits under "Release › Signing"), ×1.5 when the user stated it. Chat-scope
/// facts are about this conversation and stay eligible with no overlap at
/// all, behind every match. Project and global ones need a shared word —
/// that is what keeps an unrelated fact out. Topics are never candidates.
pub fn rank(cands: &[Memory], query: &str, budget: i64) -> (Vec<usize>, i64) {
    rank_with(cands, query, budget, true)
}

fn rank_with(cands: &[Memory], query: &str, budget: i64, chat_rides_along: bool) -> (Vec<usize>, i64) {
    let q = word_set(query);
    let sets: Vec<HashSet<String>> = cands.iter().map(|m| shared(&m.content, &q)).collect();
    let paths = paths(cands, &q);
    let top = (String::new(), HashSet::new());
    let path_of = |m: &Memory| m.parent_id.as_deref().and_then(|p| paths.get(p)).unwrap_or(&top);
    let mut df: HashMap<&str, f64> = HashMap::new();
    let mut n = 0.0;
    for (i, m) in cands.iter().enumerate() {
        if is_topic(m) {
            continue;
        }
        n += 1.0;
        for w in sets[i].union(&path_of(m).1) {
            *df.entry(w.as_str()).or_default() += 1.0;
        }
    }
    let idf = |w: &str| (1.0 + n / df[w]).ln();
    let mut scored: Vec<(usize, f64)> = cands
        .iter()
        .enumerate()
        .filter(|(_, m)| !m.pinned && !is_topic(m))
        .filter_map(|(i, m)| {
            let own: f64 = sets[i].iter().map(|w| idf(w)).sum();
            let path: f64 = path_of(m).1.difference(&sets[i]).map(|w| idf(w)).sum();
            let hit = own + 0.5 * path;
            let base = if hit > 0.0 {
                hit
            } else if m.scope == "chat" && chat_rides_along {
                0.01
            } else {
                return None;
            };
            Some((i, if is_user(m) { base * 1.5 } else { base }))
        })
        .collect();
    scored.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(cands[b.0].updated_at.cmp(&cands[a.0].updated_at))
    });

    let header = estimate_tokens(RECALL_HEADER.chars().count() as i64);
    let mut used = 0i64;
    let mut picked = Vec::new();
    let mut groups: HashSet<&str> = HashSet::new();
    for (i, _) in scored {
        let c = path_of(&cands[i]).0.as_str();
        let cost = line_tokens(&cands[i])
            + if picked.is_empty() { header } else { 0 }
            + if groups.contains(c) { 0 } else { crumb_tokens(c) };
        // Skip one that doesn't fit and keep looking: a shorter one might.
        if used.saturating_add(cost) <= budget {
            used += cost;
            picked.push(i);
            groups.insert(c);
        }
    }
    (picked, used)
}

/// What one turn carries from memory.
#[derive(Debug, Default)]
pub struct Recall {
    pub pinned: Vec<(Memory, i64)>,
    pub recalled: Vec<(Memory, i64)>,
    /// Each recalled fact's breadcrumb ("" at the top level), in step with it.
    pub crumbs: Vec<String>,
    /// The pinned block, header included.
    pub pinned_tokens: i64,
    /// The recall note, headers included.
    pub recalled_tokens: i64,
    pub budget: i64,
    /// Applicable facts that were neither pinned nor recalled.
    pub left_out: usize,
}

/// Pinned memories, then the most relevant others in what the budget leaves.
pub async fn recall(db: &SqlitePool, chat_id: &str, query: &str) -> AppResult<Recall> {
    let all = applicable(db, chat_id).await?;
    let budget = budget(db).await;
    let pinned: Vec<(Memory, i64)> =
        all.iter().filter(|m| m.pinned && !is_topic(m)).map(|m| (m.clone(), line_tokens(m))).collect();
    let pinned_tokens = if pinned.is_empty() {
        0
    } else {
        estimate_tokens(PINNED_HEADER.chars().count() as i64) + pinned.iter().map(|(_, t)| t).sum::<i64>()
    };
    let (picked, recalled_tokens) = rank(&all, query, (budget - pinned_tokens).max(0));
    let by = index(&all);
    let recalled: Vec<(Memory, i64)> =
        picked.iter().map(|&i| (all[i].clone(), line_tokens(&all[i]))).collect();
    let facts = all.iter().filter(|m| !is_topic(m)).count();
    Ok(Recall {
        left_out: facts - pinned.len() - recalled.len(),
        crumbs: picked.iter().map(|&i| crumb(&ancestors(&by, &all[i]))).collect(),
        pinned,
        recalled,
        pinned_tokens,
        recalled_tokens,
        budget,
    })
}

/// The per-turn note, or `None` when nothing was recalled. Facts at the top
/// level first, then one group per topic under its breadcrumb, in the order
/// the best of each was ranked.
pub fn recall_note(r: &Recall) -> Option<String> {
    if r.recalled.is_empty() {
        return None;
    }
    let mut out = String::from(RECALL_HEADER);
    let mut groups: Vec<&str> = vec![""];
    for c in &r.crumbs {
        if !groups.contains(&c.as_str()) {
            groups.push(c);
        }
    }
    for g in groups {
        if !g.is_empty() {
            out.push_str(&format!("\n{g}:"));
        }
        for ((m, _), c) in r.recalled.iter().zip(&r.crumbs) {
            if c == g {
                out.push('\n');
                out.push_str(&line(m));
            }
        }
    }
    Some(out)
}

/// The topic map: the app's and the project's top-level topics, by name, one
/// line each. Only topics made before the chat started (`started`), so one
/// the model makes mid-chat doesn't change that chat's system prompt — it
/// joins the map from the next chat, and recall and `read_memory` see it at
/// once. No counts either: they change with every fact saved.
pub fn map_text(all: &[Memory], started: i64) -> Option<String> {
    let line = |scope: &str, label: &str| {
        let mut names: Vec<&str> = all
            .iter()
            .filter(|m| is_topic(m) && m.parent_id.is_none() && m.scope == scope && m.created_at < started)
            .map(title)
            .collect();
        names.sort_by_key(|t| t.to_lowercase());
        (!names.is_empty()).then(|| format!("{label}: {}", names.join(", ")))
    };
    let lines: Vec<String> = [line("global", "App"), line("project", "Project")].into_iter().flatten().collect();
    (!lines.is_empty()).then(|| format!("{MAP_HEADER}\n{}", lines.join("\n")))
}

/// The map this chat's system prompt carries, unless `memoryMap` is off.
pub async fn topic_map(db: &SqlitePool, chat_id: &str, all: &[Memory]) -> AppResult<Option<String>> {
    if app_setting(db, "memoryMap").await.and_then(|v| v.as_bool()) == Some(false) {
        return Ok(None);
    }
    let started: Option<i64> = sqlx::query_scalar("SELECT created_at FROM chats WHERE id = ?1")
        .bind(chat_id)
        .fetch_optional(db)
        .await?;
    Ok(map_text(all, started.unwrap_or(i64::MAX)))
}

/// The system-prompt block: pinned facts, then the topic map. Both change
/// only on a pin, an edit or a new chat, not with every message. `None` when
/// there is neither.
pub async fn build_memory_block(db: &SqlitePool, chat_id: &str) -> AppResult<Option<String>> {
    let all = applicable(db, chat_id).await?;
    let mut parts = Vec::new();
    let pinned: Vec<&Memory> = all.iter().filter(|m| m.pinned && !is_topic(m)).collect();
    if !pinned.is_empty() {
        let mut out = String::from(PINNED_HEADER);
        for m in pinned {
            out.push('\n');
            out.push_str(&line(m));
        }
        parts.push(out);
    }
    parts.extend(topic_map(db, chat_id, &all).await?);
    Ok((!parts.is_empty()).then(|| parts.join("\n\n")))
}

// ─── Tools ───────────────────────────────────────────────────────────────────

fn error(why: impl std::fmt::Display) -> AppResult<String> {
    Ok(json!({ "error": why.to_string() }).to_string())
}

pub async fn save(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let arg = |k: &str| args.get(k).and_then(|v| v.as_str()).map(str::trim);
    let content = arg("content").unwrap_or("").to_string();
    // A title can't hold the path separators.
    let name = arg("title").filter(|t| !t.is_empty()).map(|t| t.replace(['/', '›'], "-"));
    let short_title = arg("label").and_then(clean_label);
    let topic = arg("topic");
    let user_stated = args.get("user_stated").and_then(Value::as_bool).unwrap_or(false);
    let now = chrono::Utc::now().timestamp_millis();

    // An explicit rewrite, rename or move.
    if let Some(id) = arg("id").filter(|s| !s.is_empty()) {
        return match by_id(db, chat_id, id).await? {
            Some(m) => {
                update(db, chat_id, m, &content, (name.as_deref(), short_title.as_deref()), topic, user_stated, now, Overlap::Replaces)
                    .await
            }
            None => error(format!("no memory with id {id}")),
        };
    }
    let requested = arg("scope").unwrap_or("chat");
    let (scope, scope_id, note) = resolve_scope(db, chat_id, requested).await;
    let place = (scope.as_str(), scope_id.as_deref());
    let rows = scope_rows(db, place.0, place.1).await?;

    // A new topic, under `topic` — or the one of that name already there.
    if let Some(name) = name {
        let (parent, made) = match ensure_path(db, &rows, place, topic.unwrap_or(""), chat_id, now).await? {
            Ok(x) => x,
            Err(why) => return error(why),
        };
        if let Some(t) = child_topic(&rows, parent.as_deref(), &name) {
            return update(db, chat_id, t.clone(), &content, (None, None), None, user_stated, now, Overlap::Replaces).await;
        }
        let limit = topic_limit(db).await;
        let topics = rows.iter().filter(|m| is_topic(m)).count() + made.len();
        if topics as i64 >= limit {
            return error(format!("this scope already has {topics} of its {limit} topics: reuse one (read_memory lists them)"));
        }
        let id = new_row(db, place, &content, (Some(&name), None), parent.as_deref(), user_stated, chat_id, now).await?;
        let rows = scope_rows(db, place.0, place.1).await?;
        return Ok(json!({
            "status": "ok",
            "action": "added",
            "id": id,
            "short_id": short(&id),
            "scope": scope,
            "scope_id": scope_id,
            "saved_to": saved_to(&scope),
            "note": note,
            "title": name,
            "content": content,
            "filed_under": crumb_at(&rows, parent.as_deref()),
            "created_topics": made,
        })
        .to_string());
    }

    if content.is_empty() {
        return error("save_memory requires non-empty content");
    }
    // The near-duplicate this would otherwise copy, anywhere in the scope.
    let dup = rows.iter().filter(|m| !is_topic(m)).find_map(|m| match overlap(&content, &m.content) {
        Overlap::None => None,
        o => Some((m.clone(), o)),
    });
    if let Some((m, how)) = dup {
        return update(db, chat_id, m, &content, (None, short_title.as_deref()), topic, user_stated, now, how).await;
    }
    let (parent, made, others) = match topic {
        Some(path) => match ensure_path(db, &rows, place, path, chat_id, now).await? {
            Ok((p, made)) => (p, made, vec![]),
            Err(why) => return error(why),
        },
        None => {
            let (p, others) = auto_file(&rows, &content);
            (p, vec![], others)
        }
    };
    let id = new_row(db, place, &content, (None, short_title.as_deref()), parent.as_deref(), user_stated, chat_id, now).await?;
    let trimmed = trim(db, place, &id).await?;
    let rows = scope_rows(db, place.0, place.1).await?;
    Ok(json!({
        "status": "ok",
        "action": "added",
        "id": id,
        "short_id": short(&id),
        "scope": scope,
        "scope_id": scope_id,
        "saved_to": saved_to(&scope),
        "note": note,
        "content": content,
        "label": short_title.unwrap_or_else(|| auto_label(&content)),
        "filed_under": crumb_at(&rows, parent.as_deref()),
        "other_topics": others,
        "created_topics": made,
        "trimmed_oldest": trimmed.len(),
        "trimmed": trimmed,
    })
    .to_string())
}

/// Rewrite, rename and/or move a memory this turn can see. `how` says whether
/// `content` replaces the saved wording or is already covered by it.
#[allow(clippy::too_many_arguments)]
async fn update(
    db: &SqlitePool,
    chat_id: &str,
    m: Memory,
    content: &str,
    (name, short_title): (Option<&str>, Option<&str>),
    topic: Option<&str>,
    user_stated: bool,
    now: i64,
    how: Overlap,
) -> AppResult<String> {
    if name.is_some() && !is_topic(&m) {
        return error("only a topic has a title: give a fact a short title with `label`, or file it with `topic`");
    }
    // A topic's name is its title; a label on one would never show.
    let short_title = short_title.filter(|_| !is_topic(&m));
    if content.is_empty() && name.is_none() && topic.is_none() && short_title.is_none() {
        return error("save_memory requires non-empty content");
    }
    let place = (m.scope.as_str(), m.scope_id.as_deref());
    let mut parent = m.parent_id.clone();
    let mut made = Vec::new();
    if let Some(path) = topic {
        let rows = scope_rows(db, place.0, place.1).await?;
        (parent, made) = match ensure_path(db, &rows, place, path, chat_id, now).await? {
            Ok(x) => x,
            Err(why) => return error(why),
        };
        if let Some(p) = &parent {
            if let Err(why) = parent_ok(db, place, &m.id, is_topic(&m), p).await? {
                for id in &made {
                    delete_node(db, id).await?;
                }
                return error(why);
            }
        }
    }
    let moved = parent != m.parent_id;
    let changed = how == Overlap::Replaces && !content.is_empty() && m.content.trim() != content;
    let renamed = name.is_some_and(|n| Some(n) != m.title.as_deref());
    let relabelled = short_title.is_some_and(|l| Some(l) != m.label.as_deref());
    let new_content = if changed { content } else { m.content.as_str() };
    // New wording learnt here is this chat's: it locks with it.
    let origin = if changed || renamed || relabelled { Some(chat_id) } else { m.origin_chat_id.as_deref() };
    // `parent_id` is written only on a move: the one read here is lifted past
    // what a locked chat hides, and writing it back would unfile it from there.
    // The words and whose they are likewise: the user may be rewriting them in Settings.
    sqlx::query(
        "UPDATE memories SET content = COALESCE(?2, content), source = CASE WHEN ?3 OR source = 'user' THEN 'user' ELSE 'model' END, updated_at = ?4, origin_chat_id = ?5,
           title = COALESCE(?6, title), parent_id = CASE WHEN ?7 THEN ?8 ELSE parent_id END,
           label = COALESCE(?9, label)
         WHERE id = ?1",
    )
    .bind(&m.id)
    .bind(changed.then_some(content))
    .bind(user_stated)
    .bind(now)
    .bind(origin)
    .bind(name)
    .bind(moved)
    .bind(&parent)
    .bind(short_title)
    .execute(db)
    .await?;
    let rows = scope_rows(db, place.0, place.1).await?;
    let action = if changed {
        "updated"
    } else if renamed || relabelled {
        "renamed"
    } else if moved {
        "moved"
    } else {
        "unchanged"
    };
    let mut out = json!({
        "status": "ok",
        "action": action,
        "id": m.id,
        "short_id": short(&m.id),
        "scope": m.scope,
        "scope_id": m.scope_id,
        "saved_to": saved_to(&m.scope),
        "content": new_content,
        "title": name.or(m.title.as_deref()),
        "previous": if changed { Value::String(m.content.clone()) } else { Value::Null },
        "previous_source": m.source.as_deref().unwrap_or("model"),
        "filed_under": crumb_at(&rows, parent.as_deref()),
        "created_topics": made,
    });
    if renamed {
        out["previous_title"] = json!(m.title);
    }
    if !is_topic(&m) {
        out["label"] = json!(short_title.map(str::to_string).or(m.label.clone()).unwrap_or_else(|| auto_label(new_content)));
    }
    if relabelled {
        out["previous_label"] = json!(m.label);
    }
    if moved {
        out["previous_parent_id"] = json!(m.parent_id);
    }
    Ok(out.to_string())
}

/// The soft per-scope cap, on facts only: topics are never trimmed. Pinned
/// and user-stated facts are the last to go. A topic the model made that the
/// trim leaves empty goes too. What it drops comes back (topics first, so
/// they can be put back before what sat under them) for the chat's Undo.
/// Only among what this turn may see: a locked chat's memories are neither
/// counted nor dropped (nor returned) from outside it.
async fn trim(db: &SqlitePool, (scope, scope_id): (&str, Option<&str>), new: &str) -> AppResult<Vec<Memory>> {
    let hidden = crate::chat_lock::hidden_chats_json(db).await?;
    let facts = sqlx::query_as::<_, Memory>(&format!(
        "DELETE FROM memories
         WHERE scope = ?1
           AND ((?2 IS NULL AND scope_id IS NULL) OR scope_id = ?2)
           AND title IS NULL AND {vis}
           AND id <> ?5 -- just saved: a scope full of the user's own must not drop it at once
           AND id NOT IN (
             SELECT id FROM memories
             WHERE scope = ?1 AND ((?2 IS NULL AND scope_id IS NULL) OR scope_id = ?2) AND title IS NULL AND {vis}
             ORDER BY pinned DESC, (source = 'user') DESC, updated_at DESC LIMIT ?3
           )
         RETURNING {MEMORY_COLS}",
        vis = visible_sql(4)
    ))
    .bind(scope)
    .bind(scope_id)
    .bind(scope_limit(db).await)
    .bind(&hidden)
    .bind(new)
    .fetch_all(db)
    .await?;
    if facts.iter().all(|m| m.parent_id.is_none()) {
        return Ok(facts);
    }
    // Read before the empty topics go, so what is returned can be put back where it sat.
    let parents = parents(db).await?;
    let visible: HashSet<String> =
        sqlx::query_scalar(&format!("SELECT id FROM memories WHERE {}", visible_sql(1)))
            .bind(&hidden)
            .fetch_all(db)
            .await?
            .into_iter()
            .collect();
    let left: HashSet<&str> = facts.iter().filter_map(|m| m.parent_id.as_deref()).collect();
    let mut out = Vec::new();
    for id in left {
        out.extend(
            sqlx::query_as::<_, Memory>(&format!(
                "DELETE FROM memories
                 WHERE id = ?1 AND title IS NOT NULL AND source = 'model' AND {}
                   AND NOT EXISTS (SELECT 1 FROM memories c WHERE c.parent_id = ?1)
                 RETURNING {MEMORY_COLS}",
                visible_sql(2)
            ))
            .bind(id)
            .bind(&hidden)
            .fetch_optional(db)
            .await?,
        );
    }
    out.extend(facts);
    lift(&mut out, &parents, &visible);
    Ok(out)
}

pub async fn read(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let scope = args.get("scope").and_then(|v| v.as_str()).map(|s| stored_scope(s).unwrap_or("chat"));
    let query = args.get("query").and_then(|v| v.as_str()).map(str::trim).unwrap_or("");
    let topic = args.get("topic").and_then(|v| v.as_str()).map(str::trim).unwrap_or("");
    let all: Vec<Memory> =
        applicable(db, chat_id).await?.into_iter().filter(|m| scope.is_none_or(|s| m.scope == s)).collect();
    let by = index(&all);
    let fact = |m: &Memory| {
        let c = crumb(&ancestors(&by, m));
        let mut v = json!({ "id": short(&m.id), "scope": tool_scope(&m.scope), "content": m.content, "pinned": m.pinned });
        if !c.is_empty() {
            v["topic"] = json!(c);
        }
        v
    };
    if !query.is_empty() {
        let entries: Vec<Value> = search(all.clone(), query).iter().map(fact).collect();
        return Ok(json!({ "memories": entries, "count": entries.len() }).to_string());
    }

    // Browse: a topic, or the top level of every scope. Each topic says how
    // many facts and topics sit anywhere under it, so the model knows a
    // branch holds more than the level it was shown.
    let mut counts: HashMap<&str, (usize, usize)> = HashMap::new();
    for m in &all {
        for t in ancestors(&by, m) {
            let c = counts.entry(t.id.as_str()).or_default();
            if is_topic(m) { c.1 += 1 } else { c.0 += 1 }
        }
    }
    let kids = |id: Option<&str>| -> Vec<&Memory> { all.iter().filter(|m| m.parent_id.as_deref() == id).collect() };
    let stale = |t: &Memory| is_stale(t, &kids(Some(&t.id)));
    let topic_entry = |t: &Memory| {
        let (memories, topics) = counts.get(t.id.as_str()).copied().unwrap_or_default();
        json!({
            "id": short(&t.id),
            "scope": tool_scope(&t.scope),
            "title": title(t),
            "summary": t.content,
            "memories": memories,
            "topics": topics,
            "stale": stale(t),
        })
    };
    // Where a branch goes further down than this listing.
    let deeper = |topics: &[Value]| {
        topics.iter().any(|t| t["memories"].as_u64() > Some(0) || t["topics"].as_u64() > Some(0)).then_some(
            "Each topic holds the memories and topics counted on it: read_memory {topic} opens one, {query} searches them all.",
        )
    };
    if !topic.is_empty() {
        let id = topic.trim_matches(|c| c == '[' || c == ']');
        let found = find_path(&all, topic).or_else(|| {
            let mut hits = all.iter().filter(|m| id.len() >= 4 && m.id.starts_with(id));
            match (hits.next(), hits.next()) {
                (Some(t), None) => Some(t),
                _ => None,
            }
        });
        let Some(t) = found else {
            return error(format!("no topic {topic} (read_memory with no arguments lists them)"));
        };
        if !is_topic(t) {
            let mut v = fact(t);
            v["label"] = json!(label(t));
            return Ok(json!({ "memory": v }).to_string());
        }
        // An opened topic shows its own facts in full: that is what it was opened for.
        let topics: Vec<Value> = kids(Some(&t.id)).into_iter().filter(|m| is_topic(m)).map(topic_entry).collect();
        let facts: Vec<Value> = kids(Some(&t.id)).into_iter().filter(|m| !is_topic(m)).map(fact).collect();
        let hint = deeper(&topics);
        let mut out = json!({
            "topic": crumb_at(&all, Some(&t.id)),
            "id": short(&t.id),
            "scope": tool_scope(&t.scope),
            "summary": t.content,
            "stale": stale(t),
            "count": facts.len(),
            "topics": topics,
            "memories": facts,
        });
        if let Some(h) = hint {
            out["hint"] = json!(h);
        }
        return Ok(out.to_string());
    }
    // The top level lists its facts by label, which is what keeps it short.
    let topics: Vec<Value> = kids(None).into_iter().filter(|m| is_topic(m)).map(topic_entry).collect();
    let facts: Vec<Value> = kids(None)
        .into_iter()
        .filter(|m| !is_topic(m))
        .map(|m| json!({ "id": short(&m.id), "scope": tool_scope(&m.scope), "label": label(m), "pinned": m.pinned }))
        .collect();
    let mut hints: Vec<String> = deeper(&topics).into_iter().map(String::from).collect();
    if !facts.is_empty() {
        hints.push("Facts here show their label: read_memory {topic: id} gives one in full.".into());
    }
    let loose: Vec<String> = ["global", "project", "chat"]
        .iter()
        .filter_map(|s| {
            let n = kids(None).iter().filter(|m| !is_topic(m) && m.scope == *s).count();
            (n >= 10).then(|| format!("{n} in {}", tool_scope(s)))
        })
        .collect();
    if !loose.is_empty() {
        hints.push(format!(
            "Facts sit at the top level ({}): file them under topics with save_memory {{id, topic}}.",
            loose.join(", ")
        ));
    }
    let mut out = json!({ "count": facts.len(), "topics": topics, "memories": facts });
    if !hints.is_empty() {
        out["hint"] = json!(hints.join(" "));
    }
    Ok(out.to_string())
}

/// Facts sharing a word with `query` (their own, or their topic path's), best
/// first. Unlike recall, pins and the budget don't apply: a pinned memory that
/// matches is still an answer.
pub fn search(all: Vec<Memory>, query: &str) -> Vec<Memory> {
    let unpinned: Vec<Memory> = all.iter().cloned().map(|m| Memory { pinned: false, ..m }).collect();
    let (picked, _) = rank_with(&unpinned, query, i64::MAX, false);
    picked.into_iter().map(|i| all[i].clone()).collect()
}

pub async fn delete(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
    if id.is_empty() {
        return error("delete_memory requires an id");
    }
    let Some(m) = by_id(db, chat_id, id).await? else {
        return error(format!("no memory with id {id}"));
    };
    let seen: HashSet<String> = applicable(db, chat_id).await?.into_iter().map(|m| m.id).collect();
    let lifted: Vec<String> =
        delete_node(db, &m.id).await?.into_iter().filter(|k| seen.contains(k)).map(|k| short(&k).to_string()).collect();
    let mut out = json!({ "status": "ok", "deleted": 1, "content": m.content });
    if is_topic(&m) {
        out["title"] = json!(m.title);
        out["moved_up"] = json!(lifted);
    }
    Ok(out.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;

    fn mem(id: &str, scope: &str, content: &str) -> Memory {
        Memory {
            id: id.into(),
            scope: scope.into(),
            scope_id: None,
            content: content.into(),
            created_at: 1,
            updated_at: 1,
            pinned: false,
            source: None,
            origin_chat_id: None,
            parent_id: None,
            title: None,
            label: None,
            auto_label: None,
            contents_changed_at: None,
        }
    }

    /// Chats a and b share project p1, c is in p2, solo has no project.
    async fn pool() -> SqlitePool {
        let db = SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for (id, project) in [("a", Some("p1")), ("b", Some("p1")), ("c", Some("p2")), ("solo", None)] {
            if let Some(p) = project {
                sqlx::query("INSERT OR IGNORE INTO projects (id, name, created_at, updated_at) VALUES (?1, ?1, 1, 1)")
                    .bind(p)
                    .execute(&db)
                    .await
                    .unwrap();
            }
            sqlx::query("INSERT INTO chats (id, title, project_id, created_at, updated_at) VALUES (?1, ?1, ?2, 1, 1)")
                .bind(id)
                .bind(project)
                .execute(&db)
                .await
                .unwrap();
        }
        db
    }

    async fn save_json(db: &SqlitePool, chat: &str, args: Value) -> Value {
        serde_json::from_str(&save(&args, db, chat).await.unwrap()).unwrap()
    }

    #[tokio::test]
    async fn a_full_scope_does_not_drop_the_fact_just_saved() {
        let db = pool().await;
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"memoryScopeLimit\":2}') ON CONFLICT(key) DO UPDATE SET value = excluded.value")
            .execute(&db).await.unwrap();
        for text in ["Coffee is taken black", "Standups happen Monday mornings"] {
            save_json(&db, "c1", json!({ "content": text, "user_stated": true })).await;
        }
        let kept = save_json(&db, "c1", json!({ "content": "Deploys go through staging first" })).await;
        let there: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM memories WHERE id = ?1)").bind(kept["id"].as_str().unwrap()).fetch_one(&db).await.unwrap();
        assert!(there, "said it was saved: {kept}");
    }

    #[test]
    fn a_correction_is_not_taken_for_a_repeat() {
        assert_eq!(overlap("Deploy releases on Fridays", "Do not deploy releases on Fridays"), Overlap::Replaces);
        assert_eq!(overlap("Never deploy releases on Fridays", "Deploy releases on Fridays"), Overlap::Replaces);
        assert_eq!(overlap("Use spaces, not tabs, in Rust", "Use tabs, not spaces, in Rust"), Overlap::Replaces);
    }

    #[tokio::test]
    async fn what_the_cap_drops_comes_back_in_the_result_for_undo() {
        let db = pool().await;
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"memoryScopeLimit\":2}')")
            .execute(&db)
            .await
            .unwrap();
        for fact in ["The user drinks green tea", "The deploy target is a Raspberry Pi"] {
            save_json(&db, "a", json!({ "content": fact })).await;
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let r = save_json(&db, "a", json!({ "content": "The office cat is named Biscuit" })).await;
        assert_eq!(r["trimmed_oldest"], 1);
        assert_eq!(r["trimmed"][0]["content"], "The user drinks green tea");
        assert_eq!(r["trimmed"][0]["source"], "model");

        let u = save_json(&db, "a", json!({ "id": r["id"], "content": "The office cat is called Biscuit" })).await;
        assert_eq!((u["action"].as_str(), u["previous_source"].as_str()), (Some("updated"), Some("model")));
    }

    #[test]
    fn word_forms_meet() {
        assert_eq!(words("Releases are tagged and tested"), words("release tag testing"));
        assert_eq!(words("stories calling"), words("story call"));
        assert_eq!(words("released spaces"), words("release space"));
    }

    #[test]
    fn ranking_keeps_relevant_and_drops_unrelated() {
        let cands = vec![
            mem("1", "project", "The test suite runs with cargo test --lib"),
            mem("2", "global", "The user's cat is called Biscuit"),
            mem("3", "project", "Deploys go through the staging server first"),
        ];
        let (picked, _) = rank(&cands, "how do I run the tests?", 400);
        assert_eq!(picked, vec![0], "only the test memory shares a word");
    }

    #[test]
    fn ranking_holds_the_budget_and_prefers_what_fits() {
        let long = "Rust backend detail ".repeat(30);
        let cands = vec![
            mem("1", "project", &long),
            mem("2", "project", "The Rust backend lives in src-tauri"),
            mem("3", "project", "Rust is pinned to the stable toolchain for the backend"),
        ];
        let (picked, used) = rank(&cands, "where is the rust backend", 60);
        assert!(used <= 60, "used {used}");
        assert!(!picked.contains(&0), "the long one can't fit, the short ones still do");
        assert_eq!(picked.len(), 2);
        // Nothing fits at all: nothing is sent, header included.
        assert_eq!(rank(&cands, "rust backend", 5), (vec![], 0));
    }

    #[test]
    fn user_stated_facts_rank_first_and_chat_memories_ride_along() {
        let mut said = mem("1", "project", "Prefer tabs for indentation");
        said.source = Some("user".into());
        let guessed = mem("2", "project", "Indentation looks like tabs mostly");
        let chat = mem("3", "chat", "We are refactoring the parser");
        let (picked, _) = rank(&[guessed, said, chat], "fix the indentation", 400);
        assert_eq!(picked, vec![1, 0, 2]);
        let mut pinned = mem("4", "global", "indentation is four spaces");
        pinned.pinned = true;
        let (picked, _) = rank(&[pinned], "indentation", 400);
        assert!(picked.is_empty(), "pinned memories are in the system prompt, not recalled");
    }

    #[test]
    fn overlap_tells_rewording_from_new_facts() {
        assert_eq!(overlap("User prefers dark mode.", "The user prefers dark mode"), Overlap::Covered);
        assert_eq!(overlap("Prefers tabs", "Prefers tabs over spaces in Rust"), Overlap::None, "two words is too few to swallow");
        assert_eq!(overlap("Indent Rust with tabs", "Indent Rust code with tabs, not spaces"), Overlap::Covered);
        assert_eq!(overlap("Indent Rust code with tabs, not spaces", "Indent Rust with tabs"), Overlap::Replaces);
        assert_eq!(overlap("User prefers light mode", "User prefers dark mode"), Overlap::None);
    }

    #[test]
    fn a_short_number_or_code_makes_it_another_fact() {
        for (new, saved) in [
            ("The staging server port is 81", "The staging server port is 80"),
            ("The team meeting starts at 4 pm", "The team meeting starts at 3 pm"),
            ("The customer support office is in the US", "The customer support office is in the UK"),
        ] {
            assert_eq!(overlap(new, saved), Overlap::None, "{new}");
        }
        assert_eq!(overlap("the team meeting starts at 3 pm.", "The team meeting starts at 3 PM"), Overlap::Covered);
    }

    #[tokio::test]
    async fn saving_a_near_duplicate_updates_instead_of_copying() {
        let db = pool().await;
        let first = save_json(&db, "a", json!({"content": "Indent Rust with tabs", "scope": "project"})).await;
        assert_eq!(first["action"], "added");
        let again = save_json(&db, "b", json!({"content": "Indent  rust with tabs.", "scope": "project"})).await;
        assert_eq!(again["action"], "unchanged");
        let more = save_json(&db, "b", json!({"content": "Indent Rust with tabs, never spaces", "scope": "project", "user_stated": true})).await;
        assert_eq!(more["action"], "updated");
        assert_eq!(more["id"], first["id"]);
        assert_eq!(more["previous"], "Indent Rust with tabs");
        let rows = applicable(&db, "a").await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].source.as_deref(), Some("user"), "user-stated sticks");

        // Same words in another scope is a different memory.
        let global = save_json(&db, "a", json!({"content": "Indent Rust with tabs", "scope": "global"})).await;
        assert_eq!(global["action"], "added");

        // An explicit id rewrites, by its short form too.
        let short_id = first["short_id"].as_str().unwrap();
        let rewrite = save_json(&db, "a", json!({"content": "Indent Rust with four spaces", "id": short_id})).await;
        assert_eq!(rewrite["action"], "updated");
        assert_eq!(rewrite["id"], first["id"]);
    }

    #[tokio::test]
    async fn scope_decides_which_chats_see_a_memory() {
        let db = pool().await;
        save_json(&db, "a", json!({"content": "Project one ships on Fridays", "scope": "project"})).await;
        save_json(&db, "a", json!({"content": "Chat a is about the login page", "scope": "chat"})).await;
        save_json(&db, "c", json!({"content": "Project two runs Postgres", "scope": "project"})).await;
        save_json(&db, "solo", json!({"content": "Loose chat note", "scope": "project"})).await;
        save_json(&db, "c", json!({"content": "Answer in British English", "scope": "global"})).await;

        let seen = |rows: Vec<Memory>| rows.into_iter().map(|m| m.content).collect::<Vec<_>>();
        let b = seen(applicable(&db, "b").await.unwrap());
        assert!(b.contains(&"Project one ships on Fridays".into()), "same project: {b:?}");
        assert!(b.contains(&"Answer in British English".into()));
        assert!(!b.iter().any(|c| c.contains("Postgres") || c.contains("login") || c.contains("Loose")), "{b:?}");
        // No project to share with: it stayed in its chat.
        let solo = seen(applicable(&db, "solo").await.unwrap());
        assert_eq!(solo.iter().filter(|c| c.contains("Loose")).count(), 1);
    }

    #[tokio::test]
    async fn the_agent_picks_app_project_or_chat_and_hears_where_it_went() {
        let db = pool().await;
        let app = save_json(&db, "a", json!({"content": "Answer in metric units", "scope": "app"})).await;
        assert_eq!((app["scope"].as_str(), app["saved_to"].as_str()), (Some("global"), Some("app: every chat")));
        let old = save_json(&db, "a", json!({"content": "The user is left handed", "scope": "global"})).await;
        assert_eq!(old["scope"], "global", "the old name still works");
        let proj = save_json(&db, "a", json!({"content": "Project one deploys on Fridays", "scope": "project"})).await;
        assert_eq!((proj["scope"].as_str(), proj["scope_id"].as_str()), (Some("project"), Some("p1")));
        assert!(proj["note"].is_null());
        // No project: it stays in the chat, and the result says so.
        let solo = save_json(&db, "solo", json!({"content": "Loose note about tabs", "scope": "project"})).await;
        assert_eq!((solo["scope"].as_str(), solo["scope_id"].as_str()), (Some("chat"), Some("solo")));
        assert!(solo["note"].as_str().unwrap().contains("no project"));

        let read = |chat: &'static str, scope: &'static str| {
            let db = db.clone();
            async move {
                let r: Value = serde_json::from_str(&super::read(&json!({"scope": scope}), &db, chat).await.unwrap()).unwrap();
                r["memories"].as_array().unwrap().iter().map(|m| (m["scope"].as_str().unwrap().to_string(), m["label"].as_str().unwrap().to_string())).collect::<Vec<_>>()
            }
        };
        let apps = read("c", "app").await;
        assert_eq!(apps.len(), 2, "{apps:?}");
        assert!(apps.iter().all(|(s, _)| s == "app"));
        assert!(read("c", "project").await.is_empty(), "p1's memory is not p2's");
    }

    #[tokio::test]
    async fn a_turn_cannot_rewrite_or_forget_a_memory_that_does_not_apply_to_it() {
        let db = pool().await;
        let theirs = save_json(&db, "c", json!({"content": "Project two runs Postgres", "scope": "project"})).await;
        let short_id = theirs["short_id"].as_str().unwrap();
        let del: Value = serde_json::from_str(&delete(&json!({"id": short_id}), &db, "a").await.unwrap()).unwrap();
        assert!(del["error"].is_string(), "{del}");
        let re = save_json(&db, "a", json!({"id": short_id, "content": "Project two runs MySQL"})).await;
        assert!(re["error"].is_string(), "{re}");
        assert_eq!(applicable(&db, "c").await.unwrap()[0].content, "Project two runs Postgres");
    }

    #[tokio::test]
    async fn what_a_locked_chat_remembered_stays_locked_with_it() {
        let db = pool().await;
        sqlx::query("INSERT INTO chats (id, title, project_id, lock_kind, created_at, updated_at) VALUES ('mem-locked', 'L', 'p1', 'chat', 1, 1)")
            .execute(&db)
            .await
            .unwrap();
        save_json(&db, "mem-locked", json!({"content": "The secret launch is in March", "scope": "chat"})).await;
        save_json(&db, "mem-locked", json!({"content": "The codename is Bluebird", "scope": "project"})).await;
        save_json(&db, "mem-locked", json!({"content": "The user's partner is called Sam", "scope": "app"})).await;
        save_json(&db, "a", json!({"content": "Project one uses pnpm", "scope": "project"})).await;

        let seen = |rows: Vec<Memory>| rows.into_iter().map(|m| m.content).collect::<Vec<_>>();
        // Locked and not opened: none of it anywhere, its own chat included.
        assert_eq!(seen(applicable(&db, "b").await.unwrap()), vec!["Project one uses pnpm"]);
        assert_eq!(seen(applicable(&db, "c").await.unwrap()), Vec::<String>::new());
        assert_eq!(seen(applicable(&db, "mem-locked").await.unwrap()), vec!["Project one uses pnpm"]);
        // The same word from outside saves a new memory instead of revealing the hidden one.
        let dup = save_json(&db, "a", json!({"content": "The codename is Bluebird", "scope": "project"})).await;
        assert_eq!(dup["action"], "added");
        sqlx::query("DELETE FROM memories WHERE id = ?1").bind(dup["id"].as_str().unwrap()).execute(&db).await.unwrap();

        crate::chat_lock::tests_support::open_session("mem-locked");
        let open = seen(applicable(&db, "mem-locked").await.unwrap());
        assert_eq!(open.len(), 4, "{open:?}");
        let b = seen(applicable(&db, "b").await.unwrap());
        assert!(b.contains(&"The codename is Bluebird".into()) && !b.iter().any(|c| c.contains("March")), "{b:?}");
    }

    #[tokio::test]
    async fn recall_puts_pinned_first_and_keeps_the_rest_within_budget() {
        let db = pool().await;
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"memoryBudgetTokens\": 120}')")
            .execute(&db)
            .await
            .unwrap();
        let pinned = save_json(&db, "a", json!({"content": "Always answer briefly", "scope": "global"})).await;
        sqlx::query("UPDATE memories SET pinned = 1 WHERE id = ?1")
            .bind(pinned["id"].as_str().unwrap())
            .execute(&db)
            .await
            .unwrap();
        for os in ["linux", "macos", "windows", "android", "ios", "web"] {
            let r = save_json(&db, "a", json!({"content": format!("Release step: tag the build for {os}"), "scope": "project"})).await;
            assert_eq!(r["action"], "added", "{os}");
        }
        save_json(&db, "a", json!({"content": "The office plant needs water", "scope": "project"})).await;
        let r = recall(&db, "b", "how do we tag a release build?").await.unwrap();
        assert_eq!(r.pinned.len(), 1);
        assert!(!r.recalled.is_empty());
        assert!(r.pinned_tokens + r.recalled_tokens <= 120, "{} + {}", r.pinned_tokens, r.recalled_tokens);
        assert!(r.recalled.len() < 6, "the budget left some out");
        assert!(r.recalled.iter().all(|(m, _)| !m.content.contains("plant")));
        let block = build_memory_block(&db, "b").await.unwrap().unwrap();
        assert!(block.contains("Always answer briefly") && !block.contains("Release step"));
        assert!(recall_note(&r).unwrap().contains("Release step"));
    }

    async fn rows(db: &SqlitePool, chat: &str) -> Vec<Memory> {
        applicable(db, chat).await.unwrap()
    }

    fn named<'a>(rows: &'a [Memory], title: &str) -> &'a Memory {
        rows.iter().find(|m| m.title.as_deref() == Some(title)).unwrap_or_else(|| panic!("no topic {title}"))
    }

    #[tokio::test]
    async fn a_topic_path_is_made_once_and_reused() {
        let db = pool().await;
        let r = save_json(&db, "a", json!({"content": "Notarise with the team key", "scope": "project", "topic": "Release process/Signing"})).await;
        assert_eq!(r["filed_under"], "Release process › Signing");
        assert_eq!(r["created_topics"].as_array().unwrap().len(), 2);
        // The breadcrumb it was shown, in another case, finds the same topics.
        let again = save_json(&db, "b", json!({"content": "Sign the Windows build with the EV cert", "scope": "project", "topic": "release process › signing"})).await;
        assert_eq!(again["created_topics"].as_array().unwrap().len(), 0);
        let all = rows(&db, "a").await;
        let signing = named(&all, "Signing");
        assert_eq!(signing.parent_id.as_deref(), Some(named(&all, "Release process").id.as_str()));
        assert_eq!(all.iter().filter(|m| m.parent_id.as_deref() == Some(signing.id.as_str())).count(), 2);

        let deep = save_json(&db, "a", json!({"content": "x y z", "scope": "project", "topic": "A/B/C/D"})).await;
        assert!(deep["error"].as_str().unwrap().contains("deep"), "{deep}");
        // A topic can't go under one of its own.
        let release = named(&all, "Release process").id.clone();
        let cyc = save_json(&db, "a", json!({"id": release, "topic": "Release process/Signing"})).await;
        assert!(cyc["error"].is_string(), "{cyc}");
        // Renaming and moving.
        let ren = save_json(&db, "a", json!({"id": signing.id, "title": "Code signing"})).await;
        assert_eq!((ren["action"].as_str(), ren["previous_title"].as_str()), (Some("renamed"), Some("Signing")));
        let fact = all.iter().find(|m| m.content.contains("EV cert")).unwrap();
        let mv = save_json(&db, "a", json!({"id": fact.id, "topic": ""})).await;
        assert_eq!((mv["action"].as_str(), mv["filed_under"].as_str()), (Some("moved"), Some("")));
        assert_eq!(mv["previous_parent_id"], json!(signing.id));
        // A title on a fact is refused.
        assert!(save_json(&db, "a", json!({"id": fact.id, "title": "Nope"})).await["error"].is_string());
    }

    #[tokio::test]
    async fn the_topic_cap_holds() {
        let db = pool().await;
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"memoryTopicLimit\":2}')")
            .execute(&db)
            .await
            .unwrap();
        assert_eq!(save_json(&db, "a", json!({"title": "One", "content": "", "scope": "app"})).await["action"], "added");
        let over = save_json(&db, "a", json!({"content": "A fact", "scope": "app", "topic": "Two/Three"})).await;
        assert!(over["error"].as_str().unwrap().contains("reuse"), "{over}");
        assert_eq!(rows(&db, "a").await.len(), 1, "nothing half-made");
        // Saving a topic that exists finds it instead of counting against the cap.
        let same = save_json(&db, "a", json!({"title": "one", "content": "The first topic", "scope": "app"})).await;
        assert_eq!(same["action"], "updated");
    }

    #[tokio::test]
    async fn a_fact_without_a_topic_is_filed_by_its_words() {
        let db = pool().await;
        save_json(&db, "a", json!({"title": "Release process", "content": "How builds are shipped", "scope": "app"})).await;
        save_json(&db, "a", json!({"title": "Coding style", "content": "", "scope": "app"})).await;
        let r = save_json(&db, "a", json!({"content": "Release notes go in CHANGELOG.md", "scope": "app"})).await;
        assert_eq!(r["filed_under"], "Release process");
        let loose = save_json(&db, "a", json!({"content": "The office cat is called Biscuit", "scope": "app"})).await;
        assert_eq!(loose["filed_under"], "", "no clear match: the top level");
        // One summary word in common is not enough.
        let weak = save_json(&db, "a", json!({"content": "Builds of the docs site are slow", "scope": "app"})).await;
        assert_eq!(weak["filed_under"], "");
        assert_eq!(weak["other_topics"], json!(["Release process"]), "but it is offered");
    }

    #[tokio::test]
    async fn deleting_a_topic_lifts_what_was_under_it() {
        let db = pool().await;
        let f = save_json(&db, "a", json!({"content": "Notarise with the team key", "scope": "app", "topic": "Release/Signing"})).await;
        let all = rows(&db, "a").await;
        let (release, signing) = (named(&all, "Release").id.clone(), named(&all, "Signing").id.clone());
        let d: Value = serde_json::from_str(&delete(&json!({"id": signing}), &db, "a").await.unwrap()).unwrap();
        assert_eq!(d["moved_up"], json!([f["short_id"]]));
        let fact = rows(&db, "a").await.into_iter().find(|m| m.id == f["id"]).unwrap();
        assert_eq!(fact.parent_id.as_deref(), Some(release.as_str()));
        delete_node(&db, &release).await.unwrap();
        let left = rows(&db, "a").await;
        assert_eq!(left.len(), 1, "the fact outlives both topics");
        assert_eq!(left[0].parent_id, None);
    }

    #[tokio::test]
    async fn a_locked_chats_topic_hides_and_its_visible_contents_show_one_level_up() {
        let db = pool().await;
        sqlx::query("INSERT INTO chats (id, title, project_id, lock_kind, created_at, updated_at) VALUES ('tree-locked', 'L', 'p1', 'chat', 1, 1)")
            .execute(&db)
            .await
            .unwrap();
        save_json(&db, "a", json!({"title": "Work", "content": "", "scope": "project"})).await;
        let secret = save_json(&db, "tree-locked", json!({"title": "Bluebird launch", "content": "", "scope": "project", "topic": "Work"})).await;
        save_json(&db, "tree-locked", json!({"title": "Hidden top", "content": "", "scope": "app"})).await;
        // A fact remembered outside the locked chat, filed under its topic.
        let fact = save_json(&db, "a", json!({"content": "The demo runs on Thursday", "scope": "project"})).await;
        sqlx::query("UPDATE memories SET parent_id = ?1 WHERE id = ?2")
            .bind(secret["id"].as_str().unwrap())
            .bind(fact["id"].as_str().unwrap())
            .execute(&db)
            .await
            .unwrap();
        sqlx::query("UPDATE chats SET created_at = ?1 WHERE id = 'b'").bind(i64::MAX / 2).execute(&db).await.unwrap();

        let b = rows(&db, "b").await;
        assert!(!b.iter().any(|m| m.title.as_deref().is_some_and(|t| t.contains("Bluebird") || t.contains("Hidden"))), "{b:?}");
        let shown = b.iter().find(|m| m.id == fact["id"]).unwrap();
        assert_eq!(shown.parent_id.as_deref(), Some(named(&b, "Work").id.as_str()), "under the nearest topic it may see");
        let map = map_text(&b, i64::MAX).unwrap();
        assert!(map.contains("Work") && !map.contains("Hidden") && !map.contains("Bluebird"), "{map}");
        let r = recall(&db, "b", "when is the demo").await.unwrap();
        assert_eq!(r.crumbs, vec!["Work".to_string()]);
        let read: Value = serde_json::from_str(&super::read(&json!({"topic": "Work"}), &db, "b").await.unwrap()).unwrap();
        assert_eq!(read["memories"][0]["content"], "The demo runs on Thursday");
        assert_eq!(read["topics"], json!([]));
        // Nor can a turn outside file anything under it.
        let id = secret["id"].as_str().unwrap();
        assert!(parent_ok(&db, ("project", Some("p1")), "new", false, id).await.unwrap().is_err());

        crate::chat_lock::tests_support::open_session("tree-locked");
        let open = rows(&db, "b").await;
        assert_eq!(open.iter().find(|m| m.id == fact["id"]).unwrap().parent_id.as_deref(), Some(id), "back where it was filed");
    }

    #[tokio::test]
    async fn the_map_lists_only_topics_older_than_the_chat() {
        let db = pool().await;
        save_json(&db, "a", json!({"title": "Release process", "content": "", "scope": "app"})).await;
        save_json(&db, "a", json!({"title": "Build", "content": "", "scope": "project"})).await;
        save_json(&db, "a", json!({"title": "Signing", "content": "", "scope": "app", "topic": "Release process"})).await;
        save_json(&db, "a", json!({"title": "This chat", "content": "", "scope": "chat"})).await;
        // Chat a began before any of them: its system prompt stays as it was.
        assert!(topic_map(&db, "a", &rows(&db, "a").await).await.unwrap().is_none());
        assert!(build_memory_block(&db, "a").await.unwrap().is_none());
        sqlx::query("UPDATE chats SET created_at = ?1 WHERE id = 'b'").bind(i64::MAX / 2).execute(&db).await.unwrap();
        let map = topic_map(&db, "b", &rows(&db, "b").await).await.unwrap().unwrap();
        assert_eq!(map, format!("{MAP_HEADER}\nApp: Release process\nProject: Build"), "top level only, no chat topics");
        assert!(build_memory_block(&db, "b").await.unwrap().unwrap().contains("Project: Build"));
        sqlx::query("UPDATE settings SET value = '{\"memoryMap\":false}' WHERE key = 'app_settings'").execute(&db).await.unwrap();
        sqlx::query("INSERT OR IGNORE INTO settings (key, value) VALUES ('app_settings', '{\"memoryMap\":false}')").execute(&db).await.unwrap();
        assert!(topic_map(&db, "b", &rows(&db, "b").await).await.unwrap().is_none(), "memoryMap off");
    }

    #[tokio::test]
    async fn recall_finds_a_fact_by_its_topic_and_groups_it_under_the_breadcrumb() {
        let db = pool().await;
        save_json(&db, "a", json!({"content": "Use the team API key, not the personal one", "scope": "project", "topic": "Release process/Signing"})).await;
        save_json(&db, "a", json!({"content": "Signing happens on the Mac mini", "scope": "project"})).await;
        save_json(&db, "a", json!({"content": "The office plant needs water", "scope": "project"})).await;
        let r = recall(&db, "b", "how does signing work?").await.unwrap();
        let got: Vec<&str> = r.recalled.iter().map(|(m, _)| m.content.as_str()).collect();
        assert!(got.contains(&"Use the team API key, not the personal one"), "no shared word, but its path matches: {got:?}");
        assert!(!got.iter().any(|c| c.contains("plant")));
        let note = recall_note(&r).unwrap();
        assert!(note.contains("\nRelease process › Signing:\n- ["), "{note}");
        // The group header is paid for: what fits without it doesn't with it.
        let all = rows(&db, "b").await;
        let i = all.iter().position(|m| m.content.starts_with("Use the team")).unwrap();
        let bare = estimate_tokens(RECALL_HEADER.chars().count() as i64) + line_tokens(&all[i]);
        let only: Vec<Memory> = all.iter().filter(|m| m.title.is_some() || m.id == all[i].id).cloned().collect();
        assert_eq!(rank(&only, "signing", bare).0.len(), 0, "the breadcrumb header counts against the budget");
        assert_eq!(rank(&only, "signing", bare + crumb_tokens("Release process › Signing")).0.len(), 1);
    }

    #[tokio::test]
    async fn a_trim_that_empties_a_model_topic_takes_it_and_returns_it_first() {
        let db = pool().await;
        sqlx::query("INSERT INTO settings (key, value) VALUES ('app_settings', '{\"memoryScopeLimit\":1}')")
            .execute(&db)
            .await
            .unwrap();
        save_json(&db, "a", json!({"content": "The user drinks green tea", "scope": "app", "topic": "Drinks"})).await;
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        let r = save_json(&db, "a", json!({"content": "The office cat is called Biscuit", "scope": "app", "topic": ""})).await;
        let trimmed = r["trimmed"].as_array().unwrap();
        assert_eq!(trimmed.len(), 2, "{r}");
        assert_eq!(trimmed[0]["title"], "Drinks");
        assert_eq!(trimmed[1]["parentId"], trimmed[0]["id"], "so Undo puts it back under it");
        assert_eq!(rows(&db, "a").await.len(), 1);
    }

    #[test]
    fn a_fact_without_a_label_gets_its_first_meaningful_words() {
        assert_eq!(auto_label("Release builds are signed in CI"), "Release builds signed");
        assert_eq!(auto_label("the user prefers tabs over spaces"), "Prefers tabs spaces");
        // Nothing meaningful left: its first words, not an empty title.
        assert_eq!(auto_label("The user uses Go"), "The user uses");
        assert_eq!(auto_label("ok"), "Ok");
        assert_eq!(clean_label("  Signing   keys and more words "), Some("Signing keys and".into()));
        assert_eq!(clean_label("   "), None);
    }

    #[tokio::test]
    async fn the_top_level_lists_facts_by_label_and_counts_what_each_topic_holds() {
        let db = pool().await;
        save_json(&db, "a", json!({"title": "Release", "content": "", "scope": "app"})).await;
        for (c, t) in [
            ("Builds are notarised with the team key", "Release/Signing"),
            ("Tags start with v", "Release"),
            ("The changelog is written by hand", "Release"),
        ] {
            save_json(&db, "a", json!({"content": c, "scope": "app", "topic": t})).await;
        }
        let tea = save_json(&db, "a", json!({"content": "The user drinks green tea every morning", "scope": "app", "label": "Morning tea"})).await;
        assert_eq!(tea["label"], "Morning tea");
        save_json(&db, "a", json!({"content": "Prefers dark mode in every editor", "scope": "app"})).await;

        let top: Value = serde_json::from_str(&read(&json!({}), &db, "a").await.unwrap()).unwrap();
        let release = &top["topics"][0];
        assert_eq!((release["memories"].as_u64(), release["topics"].as_u64()), (Some(3), Some(1)), "{top}");
        let labels: Vec<&str> = top["memories"].as_array().unwrap().iter().map(|m| m["label"].as_str().unwrap()).collect();
        assert!(labels.contains(&"Morning tea") && labels.contains(&"Prefers dark mode"), "{labels:?}");
        assert!(top["memories"][0].get("content").is_none(), "the top level shows labels, not whole facts");
        assert!(top["hint"].as_str().unwrap().contains("read_memory {topic}"), "{top}");

        // Opening a topic with a sub-topic says the branch goes further, and shows its own facts in full.
        let rel: Value = serde_json::from_str(&read(&json!({"topic": "Release"}), &db, "a").await.unwrap()).unwrap();
        assert_eq!((rel["topics"][0]["title"].as_str(), rel["topics"][0]["memories"].as_u64()), (Some("Signing"), Some(1)));
        assert_eq!(rel["count"], 2);
        assert!(rel["memories"][0]["content"].is_string() && rel["hint"].is_string(), "{rel}");

        // A fact's id gives it in full; a label can be changed by id.
        let one: Value =
            serde_json::from_str(&read(&json!({"topic": tea["short_id"]}), &db, "a").await.unwrap()).unwrap();
        assert_eq!(one["memory"]["content"], "The user drinks green tea every morning");
        let re = save_json(&db, "a", json!({"id": tea["short_id"], "label": "Green tea"})).await;
        assert_eq!((re["action"].as_str(), re["label"].as_str(), re["previous_label"].as_str()), (Some("renamed"), Some("Green tea"), Some("Morning tea")));
    }

    /// The model files a memory while the user rewrites it in Settings.
    #[tokio::test]
    async fn a_memory_only_filed_or_labelled_keeps_words_the_user_wrote_meanwhile() {
        let db = pool().await;
        let id = new_row(&db, ("global", None), "ships on Friday", (None, None), None, false, "a", 1).await.unwrap();
        let read = sqlx::query_as::<_, Memory>(&format!("SELECT {MEMORY_COLS} FROM memories WHERE id = ?1")).bind(&id).fetch_one(&db).await.unwrap();
        sqlx::query("UPDATE memories SET content = 'ships on Monday', source = 'user' WHERE id = ?1").bind(&id).execute(&db).await.unwrap();
        update(&db, "a", read, "", (None, Some("Ship day")), None, false, 2, Overlap::Replaces).await.unwrap();
        let now: (String, String, String) = sqlx::query_as("SELECT content, source, label FROM memories WHERE id = ?1").bind(&id).fetch_one(&db).await.unwrap();
        assert_eq!(now, ("ships on Monday".into(), "user".into(), "Ship day".into()));
    }
}
