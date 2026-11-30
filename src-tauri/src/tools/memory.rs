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

pub const MEMORY_COLS: &str = "id, scope, scope_id, content, created_at, updated_at, pinned, source, origin_chat_id";

/// How many characters of an id the model sees and may pass back.
const SHORT_ID: usize = 8;

pub fn definitions() -> Vec<Tool> {
    vec![
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "save_memory".into(),
                description:
                    "Call this when you learn a stable preference, decision, or piece of context \
                     worth recalling in later turns and future chats — not for transient details. \
                     One concise fact per entry. Pick the narrowest scope that fits; the user can \
                     move it later. A fact close to one already saved updates it instead of \
                     adding a copy; pass `id` to rewrite a specific memory (e.g. when it changed)."
                        .into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "content": { "type": "string", "description": "The fact, as one sentence." },
                        "scope": {
                            "type": "string",
                            "enum": ["chat", "project", "app"],
                            "default": "chat",
                            "description": "Who sees it. 'chat': only this conversation. 'project': every chat in this project (none: stays in this chat, the result says so). 'app': every chat."
                        },
                        "user_stated": {
                            "type": "boolean",
                            "description": "True when the user said this themselves (\"remember that…\", \"I prefer…\"), false when you inferred it."
                        },
                        "id": { "type": "string", "description": "Id of a memory to rewrite instead of saving a new one." }
                    },
                    "required": ["content"]
                }),
            },
        },
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "read_memory".into(),
                description:
                    "The memories relevant to each message are already in your context, so call \
                     this only to search for one that wasn't, or to list everything stored."
                        .into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Words to search for. Omit to list everything." },
                        "scope": {
                            "type": "string",
                            "enum": ["chat", "project", "app"],
                            "description": "Restrict to one scope. Omit for everything that applies here."
                        }
                    }
                }),
            },
        },
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "delete_memory".into(),
                description: "Forget a memory that is stale or wrong, by the id shown beside it.".into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "id": { "type": "string", "description": "The memory's id (the short form is fine)." }
                    },
                    "required": ["id"]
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

/// Every memory that applies in a chat: global, its project's, its own —
/// less what a locked chat keeps hidden.
pub async fn applicable(db: &SqlitePool, chat_id: &str) -> AppResult<Vec<Memory>> {
    let project_id = chat_project_id(db, chat_id).await;
    let hidden = crate::chat_lock::hidden_chats_json(db).await?;
    Ok(sqlx::query_as::<_, Memory>(&format!(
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
    .await?)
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

fn word_set(text: &str) -> HashSet<String> {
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

/// Near-identical by content words: Jaccard ≥ 0.8, or one wholly contains the
/// other (at three words or more, so "uses rust" doesn't swallow everything).
pub fn overlap(new: &str, saved: &str) -> Overlap {
    let norm = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    if norm(new) == norm(saved) {
        return Overlap::Covered;
    }
    let (a, b) = (word_set(new), word_set(saved));
    if a.is_empty() || b.is_empty() {
        return Overlap::None;
    }
    let inter = a.intersection(&b).count();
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

/// Rank unpinned memories against a message and fill `budget` tokens, header
/// included. Returns the chosen indices into `cands`, best first, and what
/// they cost.
///
/// Score: the IDF of each message word the memory shares, ×1.5 when the user
/// stated it. Chat-scope memories are about this conversation and stay
/// eligible with no overlap at all, behind every match. Project and global
/// memories need at least one shared word — that is what keeps an unrelated
/// fact out.
pub fn rank(cands: &[Memory], query: &str, budget: i64) -> (Vec<usize>, i64) {
    let q = word_set(query);
    let sets: Vec<HashSet<String>> = cands.iter().map(|m| word_set(&m.content)).collect();
    let mut df: HashMap<&str, f64> = HashMap::new();
    for s in &sets {
        for w in s {
            *df.entry(w.as_str()).or_default() += 1.0;
        }
    }
    let n = cands.len() as f64;
    let mut scored: Vec<(usize, f64)> = cands
        .iter()
        .enumerate()
        .filter(|(_, m)| !m.pinned)
        .filter_map(|(i, m)| {
            let hit: f64 = sets[i]
                .iter()
                .filter(|w| q.contains(*w))
                .map(|w| (1.0 + n / df[w.as_str()]).ln())
                .sum();
            let base = if hit > 0.0 {
                hit
            } else if m.scope == "chat" {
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
    for (i, _) in scored {
        let cost = line_tokens(&cands[i]) + if picked.is_empty() { header } else { 0 };
        // Skip one that doesn't fit and keep looking: a shorter one might.
        if used.saturating_add(cost) <= budget {
            used += cost;
            picked.push(i);
        }
    }
    (picked, used)
}

/// What one turn carries from memory.
#[derive(Debug, Default)]
pub struct Recall {
    pub pinned: Vec<(Memory, i64)>,
    pub recalled: Vec<(Memory, i64)>,
    /// The pinned block, header included.
    pub pinned_tokens: i64,
    /// The recall note, header included.
    pub recalled_tokens: i64,
    pub budget: i64,
    /// Applicable memories that were neither pinned nor recalled.
    pub left_out: usize,
}

/// Pinned memories, then the most relevant others in what the budget leaves.
pub async fn recall(db: &SqlitePool, chat_id: &str, query: &str) -> AppResult<Recall> {
    let all = applicable(db, chat_id).await?;
    let budget = budget(db).await;
    let pinned: Vec<(Memory, i64)> =
        all.iter().filter(|m| m.pinned).map(|m| (m.clone(), line_tokens(m))).collect();
    let pinned_tokens = if pinned.is_empty() {
        0
    } else {
        estimate_tokens(PINNED_HEADER.chars().count() as i64) + pinned.iter().map(|(_, t)| t).sum::<i64>()
    };
    let (picked, recalled_tokens) = rank(&all, query, (budget - pinned_tokens).max(0));
    let recalled: Vec<(Memory, i64)> =
        picked.iter().map(|&i| (all[i].clone(), line_tokens(&all[i]))).collect();
    Ok(Recall {
        left_out: all.len() - pinned.len() - recalled.len(),
        pinned,
        recalled,
        pinned_tokens,
        recalled_tokens,
        budget,
    })
}

/// The per-turn note, or `None` when nothing was recalled.
pub fn recall_note(r: &Recall) -> Option<String> {
    if r.recalled.is_empty() {
        return None;
    }
    let mut out = String::from(RECALL_HEADER);
    for (m, _) in &r.recalled {
        out.push('\n');
        out.push_str(&line(m));
    }
    Some(out)
}

/// The system-prompt block: pinned memories only, so it changes when the user
/// pins or edits one and not with every message. `None` when none are pinned.
pub async fn build_memory_block(db: &SqlitePool, chat_id: &str) -> AppResult<Option<String>> {
    let pinned: Vec<Memory> = applicable(db, chat_id).await?.into_iter().filter(|m| m.pinned).collect();
    if pinned.is_empty() {
        return Ok(None);
    }
    let mut out = String::from(PINNED_HEADER);
    for m in &pinned {
        out.push('\n');
        out.push_str(&line(m));
    }
    Ok(Some(out))
}

// ─── Tools ───────────────────────────────────────────────────────────────────

pub async fn save(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if content.is_empty() {
        return Ok(json!({ "error": "save_memory requires non-empty content" }).to_string());
    }
    let user_stated = args.get("user_stated").and_then(Value::as_bool).unwrap_or(false);
    let now = chrono::Utc::now().timestamp_millis();

    // An explicit rewrite, or the near-duplicate this would otherwise copy.
    let (m, how) = match args.get("id").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
        Some(id) => match by_id(db, chat_id, id).await? {
            Some(m) => (m, Overlap::Replaces),
            None => return Ok(json!({ "error": format!("no memory with id {id}") }).to_string()),
        },
        None => {
            let requested = args.get("scope").and_then(|v| v.as_str()).unwrap_or("chat");
            let (scope, scope_id, note) = resolve_scope(db, chat_id, requested).await;
            let hidden = crate::chat_lock::hidden_chats_json(db).await?;
            let siblings = sqlx::query_as::<_, Memory>(&format!(
                "SELECT {MEMORY_COLS} FROM memories
                 WHERE scope = ?1 AND ((?2 IS NULL AND scope_id IS NULL) OR scope_id = ?2) AND {}
                 ORDER BY updated_at DESC",
                visible_sql(3)
            ))
            .bind(&scope)
            .bind(&scope_id)
            .bind(&hidden)
            .fetch_all(db)
            .await?;
            let dup = siblings.into_iter().find_map(|m| match overlap(&content, &m.content) {
                Overlap::None => None,
                o => Some((m, o)),
            });
            match dup {
                Some(d) => d,
                None => return insert(db, chat_id, &scope, scope_id, &content, user_stated, now, note).await,
            }
        }
    };
    let source = if user_stated || is_user(&m) { "user" } else { "model" };
    let changed = how == Overlap::Replaces && m.content.trim() != content;
    let new_content = if changed { content.as_str() } else { m.content.as_str() };
    // New wording learnt here is this chat's: it locks with it.
    let origin = if changed { Some(chat_id) } else { m.origin_chat_id.as_deref() };
    sqlx::query("UPDATE memories SET content = ?2, source = ?3, updated_at = ?4, origin_chat_id = ?5 WHERE id = ?1")
        .bind(&m.id)
        .bind(new_content)
        .bind(source)
        .bind(now)
        .bind(origin)
        .execute(db)
        .await?;
    Ok(json!({
        "status": "ok",
        "action": if changed { "updated" } else { "unchanged" },
        "id": m.id,
        "short_id": short(&m.id),
        "scope": m.scope,
        "scope_id": m.scope_id,
        "saved_to": saved_to(&m.scope),
        "content": new_content,
        "previous": if changed { Value::String(m.content.clone()) } else { Value::Null },
        "previous_source": m.source.as_deref().unwrap_or("model"),
    })
    .to_string())
}

#[allow(clippy::too_many_arguments)]
async fn insert(
    db: &SqlitePool,
    chat_id: &str,
    scope: &str,
    scope_id: Option<String>,
    content: &str,
    user_stated: bool,
    now: i64,
    note: Option<&str>,
) -> AppResult<String> {
    let id = uuid::Uuid::new_v4().to_string();
    sqlx::query(
        "INSERT INTO memories (id, scope, scope_id, content, created_at, updated_at, source, origin_chat_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6, ?7)",
    )
    .bind(&id)
    .bind(scope)
    .bind(&scope_id)
    .bind(content)
    .bind(now)
    .bind(if user_stated { "user" } else { "model" })
    .bind(chat_id)
    .execute(db)
    .await?;

    // The soft per-scope cap. Pinned and user-stated entries are the last to go.
    // What it drops goes back in the result, so the chat's Undo can restore it.
    // Only among what this turn may see: a locked chat's memories are neither
    // counted nor dropped (nor returned) from outside it.
    let trimmed = sqlx::query_as::<_, Memory>(&format!(
        "DELETE FROM memories
         WHERE scope = ?1
           AND ((?2 IS NULL AND scope_id IS NULL) OR scope_id = ?2)
           AND {vis}
           AND id NOT IN (
             SELECT id FROM memories
             WHERE scope = ?1 AND ((?2 IS NULL AND scope_id IS NULL) OR scope_id = ?2) AND {vis}
             ORDER BY pinned DESC, (source = 'user') DESC, updated_at DESC LIMIT ?3
           )
         RETURNING {MEMORY_COLS}",
        vis = visible_sql(4)
    ))
    .bind(scope)
    .bind(&scope_id)
    .bind(scope_limit(db).await)
    .bind(crate::chat_lock::hidden_chats_json(db).await?)
    .fetch_all(db)
    .await?;

    Ok(json!({
        "status": "ok",
        "action": "added",
        "id": id,
        "short_id": short(&id),
        "scope": scope,
        "scope_id": scope_id,
        "saved_to": saved_to(scope),
        "note": note,
        "content": content,
        "trimmed_oldest": trimmed.len(),
        "trimmed": trimmed,
    })
    .to_string())
}

pub async fn read(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let scope = args.get("scope").and_then(|v| v.as_str()).map(|s| stored_scope(s).unwrap_or("chat"));
    let query = args.get("query").and_then(|v| v.as_str()).map(str::trim).unwrap_or("");
    let mut all: Vec<Memory> =
        applicable(db, chat_id).await?.into_iter().filter(|m| scope.is_none_or(|s| m.scope == s)).collect();
    if !query.is_empty() {
        all = search(all, query);
    }
    let entries: Vec<Value> = all
        .iter()
        .map(|m| json!({ "id": short(&m.id), "scope": tool_scope(&m.scope), "content": m.content, "pinned": m.pinned }))
        .collect();
    Ok(json!({ "memories": entries, "count": entries.len() }).to_string())
}

/// Memories sharing a word with `query`, best first. Unlike recall, pins and
/// the budget don't apply: a pinned memory that matches is still an answer.
pub fn search(mut all: Vec<Memory>, query: &str) -> Vec<Memory> {
    let q = word_set(query);
    all.retain(|m| !word_set(&m.content).is_disjoint(&q));
    let unpinned: Vec<Memory> = all.iter().cloned().map(|m| Memory { pinned: false, ..m }).collect();
    let (picked, _) = rank(&unpinned, query, i64::MAX);
    picked.into_iter().map(|i| all[i].clone()).collect()
}

pub async fn delete(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("");
    if id.is_empty() {
        return Ok(json!({ "error": "delete_memory requires an id" }).to_string());
    }
    let Some(m) = by_id(db, chat_id, id).await? else {
        return Ok(json!({ "error": format!("no memory with id {id}") }).to_string());
    };
    sqlx::query("DELETE FROM memories WHERE id = ?1").bind(&m.id).execute(db).await?;
    Ok(json!({ "status": "ok", "deleted": 1, "content": m.content }).to_string())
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
                r["memories"].as_array().unwrap().iter().map(|m| (m["scope"].as_str().unwrap().to_string(), m["content"].as_str().unwrap().to_string())).collect::<Vec<_>>()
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
}
