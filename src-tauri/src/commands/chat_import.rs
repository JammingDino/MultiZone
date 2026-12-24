//! Import conversations from other apps (0.24): ChatGPT's and Claude.ai's data
//! exports (`conversations.json`, bare or inside the export zip) and Claude Code
//! and Codex session files (`.jsonl`). Each conversation becomes a chat with its
//! messages, timestamps and title; pictures that the export carries (ChatGPT's
//! zip) ride along. Importing the same file again adds nothing: a conversation is
//! remembered by its id in `imported_chats`.
use crate::commands::{new_id, now_ts};
use crate::error::{AppError, AppResult};
use crate::llm::types::{ContentPart, ImageUrl};
use crate::state::AppState;
use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::io::Read;
use std::sync::LazyLock;
use tauri::State;

const MAX_IMAGE: u64 = 6 * 1024 * 1024;
const MAX_IMAGES_TOTAL: u64 = 256 * 1024 * 1024;

pub struct ImpMsg {
    pub role: &'static str,
    pub parts: Vec<ContentPart>,
    /// Milliseconds since the epoch; 0 when the export has none.
    pub ts: i64,
}

pub struct ImpChat {
    pub source: &'static str,
    pub external_id: String,
    pub title: String,
    pub created: i64,
    pub updated: i64,
    pub messages: Vec<ImpMsg>,
}

/// Pictures found next to the conversations (the ChatGPT zip), by file name.
#[derive(Default)]
pub struct Images(HashMap<String, Vec<u8>>);

impl Images {
    /// The picture whose file name contains `id` (ChatGPT names them `file-<id>-<name>.png`).
    fn find(&self, id: &str) -> Option<ContentPart> {
        if id.len() < 8 {
            return None;
        }
        let (name, bytes) = self.0.iter().find(|(n, _)| n.contains(id))?;
        use base64::Engine;
        let ext = name.rsplit('.').next().unwrap_or("png").to_lowercase();
        let mime = match ext.as_str() { "jpg" | "jpeg" => "image/jpeg", "gif" => "image/gif", "webp" => "image/webp", _ => "image/png" };
        let url = format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes));
        Some(ContentPart::ImageUrl { image_url: ImageUrl { url, detail: None } })
    }
}

fn text(t: impl Into<String>) -> ContentPart {
    ContentPart::Text { text: t.into() }
}

fn ms_from_secs(v: Option<&Value>) -> i64 {
    v.and_then(Value::as_f64).map(|s| (s * 1000.0) as i64).unwrap_or(0)
}

fn ms_from_iso(v: Option<&Value>) -> i64 {
    v.and_then(Value::as_str)
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.timestamp_millis())
        .unwrap_or(0)
}

/// What the user first said, for naming a chat nobody named: not an attachment note.
fn first_user_text(messages: &[ImpMsg]) -> &str {
    messages
        .iter()
        .filter(|m| m.role == "user")
        .flat_map(|m| m.parts.iter())
        .find_map(|p| match p {
            ContentPart::Text { text } if !text.starts_with("[Attachment") && !text.starts_with("[File") => Some(text.as_str()),
            _ => None,
        })
        .unwrap_or("")
}

fn title_or(first_user: &str, title: &str) -> String {
    let t = title.trim();
    if !t.is_empty() {
        return t.to_string();
    }
    let line: String = first_user.lines().next().unwrap_or("").chars().take(60).collect();
    if line.trim().is_empty() { "Imported chat".into() } else { line.trim().to_string() }
}

// ─── ChatGPT ─────────────────────────────────────────────────────────────────

/// `conversations.json` of a ChatGPT export: a list of `{title, create_time,
/// update_time, mapping, current_node, conversation_id}`; `mapping` is a tree of
/// message nodes, and the chat as shown is the path from `current_node` to the root.
pub fn parse_chatgpt(v: &Value, images: &Images) -> Vec<ImpChat> {
    let mut out = Vec::new();
    for c in v.as_array().into_iter().flatten() {
        let Some(mapping) = c.get("mapping").and_then(Value::as_object) else { continue };
        let mut path = Vec::new();
        let mut cur = c.get("current_node").and_then(Value::as_str).map(String::from);
        while let Some(id) = cur {
            let Some(node) = mapping.get(&id) else { break };
            path.push(node);
            cur = node.get("parent").and_then(Value::as_str).map(String::from);
            if path.len() > 100_000 {
                break;
            }
        }
        path.reverse();
        let mut messages = Vec::new();
        for node in path {
            let Some(m) = node.get("message").filter(|m| m.is_object()) else { continue };
            let role = match m.pointer("/author/role").and_then(Value::as_str) {
                Some("user") => "user",
                Some("assistant") => "assistant",
                _ => continue,
            };
            // An assistant message addressed to a tool (python, browser, dalle) is a call, not something it said.
            if m.get("recipient").and_then(Value::as_str).is_some_and(|r| r != "all") {
                continue;
            }
            if m.pointer("/metadata/is_visually_hidden_from_conversation").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let mut parts = Vec::new();
            for p in m.pointer("/content/parts").and_then(Value::as_array).into_iter().flatten() {
                match p {
                    Value::String(s) if !s.trim().is_empty() => parts.push(text(s.clone())),
                    Value::Object(_) if p.get("content_type").and_then(Value::as_str) == Some("image_asset_pointer") => {
                        let ptr = p.get("asset_pointer").and_then(Value::as_str).unwrap_or("");
                        let id = ptr.rsplit("://").next().unwrap_or(ptr);
                        match images.find(id) {
                            Some(img) => parts.push(img),
                            None => parts.push(text("[An image that was in this conversation is not in the export]")),
                        }
                    }
                    _ => {}
                }
            }
            for a in m.pointer("/metadata/attachments").and_then(Value::as_array).into_iter().flatten() {
                if let Some(n) = a.get("name").and_then(Value::as_str) {
                    parts.push(text(format!("[Attachment: {n}]")));
                }
            }
            if parts.is_empty() {
                continue;
            }
            messages.push(ImpMsg { role, parts, ts: ms_from_secs(m.get("create_time")) });
        }
        if messages.is_empty() {
            continue;
        }
        let first_user = first_user_text(&messages);
        let id = c.get("conversation_id").or_else(|| c.get("id")).and_then(Value::as_str).unwrap_or("").to_string();
        if id.is_empty() {
            continue;
        }
        out.push(ImpChat {
            source: "chatgpt",
            external_id: id,
            title: title_or(first_user, c.get("title").and_then(Value::as_str).unwrap_or("")),
            created: ms_from_secs(c.get("create_time")),
            updated: ms_from_secs(c.get("update_time")),
            messages,
        });
    }
    out
}

// ─── Claude.ai ───────────────────────────────────────────────────────────────

/// `conversations.json` of a Claude.ai export: `{uuid, name, created_at,
/// updated_at, chat_messages: [{sender: human|assistant, text, content: [...],
/// created_at, attachments: [{file_name, extracted_content}], files}]}`.
pub fn parse_claude_ai(v: &Value) -> Vec<ImpChat> {
    let mut out = Vec::new();
    for c in v.as_array().into_iter().flatten() {
        let Some(msgs) = c.get("chat_messages").and_then(Value::as_array) else { continue };
        let mut messages = Vec::new();
        for m in msgs {
            let role = match m.get("sender").and_then(Value::as_str) {
                Some("human") => "user",
                Some("assistant") => "assistant",
                _ => continue,
            };
            let blocks: Vec<&str> = m
                .get("content")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("text")).filter_map(|b| b.get("text").and_then(Value::as_str)).collect())
                .unwrap_or_default();
            let body = if blocks.is_empty() { m.get("text").and_then(Value::as_str).unwrap_or("").to_string() } else { blocks.join("\n\n") };
            let mut parts = Vec::new();
            for a in m.get("attachments").and_then(Value::as_array).into_iter().flatten() {
                let name = a.get("file_name").and_then(Value::as_str).unwrap_or("attachment");
                match a.get("extracted_content").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
                    Some(t) => parts.push(text(format!("[Attachment: {name}]\n{t}"))),
                    None => parts.push(text(format!("[Attachment: {name}]"))),
                }
            }
            for f in m.get("files").and_then(Value::as_array).into_iter().flatten() {
                if let Some(n) = f.get("file_name").and_then(Value::as_str) {
                    parts.push(text(format!("[File: {n}]")));
                }
            }
            if !body.trim().is_empty() {
                parts.push(text(body));
            }
            if parts.is_empty() {
                continue;
            }
            messages.push(ImpMsg { role, parts, ts: ms_from_iso(m.get("created_at")) });
        }
        let Some(id) = c.get("uuid").and_then(Value::as_str) else { continue };
        if messages.is_empty() {
            continue;
        }
        let first_user = first_user_text(&messages);
        out.push(ImpChat {
            source: "claude_ai",
            external_id: id.to_string(),
            title: title_or(first_user, c.get("name").and_then(Value::as_str).unwrap_or("")),
            created: ms_from_iso(c.get("created_at")),
            updated: ms_from_iso(c.get("updated_at")),
            messages,
        });
    }
    out
}

// ─── Claude Code and Codex sessions (.jsonl) ─────────────────────────────────

fn blocks_text(content: &Value, kinds: &[&str]) -> String {
    match content {
        Value::String(s) => s.clone(),
        Value::Array(a) => a
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str).map_or(false, |t| kinds.contains(&t)))
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n\n"),
        _ => String::new(),
    }
}

/// What the user wrote of a session's message: without the blocks the tool put before it (slash-command echoes, the file open in
/// the editor, the environment): `<command-name>`, `<ide_opened_file>`, `<environment_context>`. A web page's own `<my-button>` is the user's.
fn own_words(body: &str) -> &str {
    static OPEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^<([A-Za-z]+_[\w-]*|(?:command|local-command|bash|system|task|user-prompt|user-memory|ide|teammate|agent|fork|persisted)-[\w-]+|skill)(?:\s[^>]*)?>").unwrap());
    let mut rest = body.trim();
    while let Some(tag) = OPEN.captures(rest) {
        let end = format!("</{}>", &tag[1]);
        match rest.find(&end) {
            // What follows a finished background task is the tool's too.
            Some(at) if &tag[1] != "task-notification" => rest = rest[at + end.len()..].trim_start(),
            _ => return "",
        }
    }
    rest
}

/// A Claude Code session file: one JSON object per line, `type` user/assistant,
/// `message.content` a string or blocks (tool calls and results are left out),
/// `timestamp` ISO, `sessionId`.
pub fn parse_claude_code(lines: &str, fallback_id: &str) -> Vec<ImpChat> {
    let mut messages = Vec::new();
    let mut session = String::new();
    for l in lines.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(v) = serde_json::from_str::<Value>(l) else { continue };
        if session.is_empty() {
            if let Some(s) = v.get("sessionId").and_then(Value::as_str) {
                session = s.to_string();
            }
        }
        let role = match v.get("type").and_then(Value::as_str) {
            Some("user") => "user",
            Some("assistant") => "assistant",
            _ => continue,
        };
        if v.get("isMeta").and_then(Value::as_bool) == Some(true) || v.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let body = blocks_text(v.pointer("/message/content").unwrap_or(&Value::Null), &["text"]);
        let body = if role == "user" { own_words(&body).to_string() } else { body };
        if body.trim().is_empty() {
            continue;
        }
        messages.push(ImpMsg { role, parts: vec![text(body)], ts: ms_from_iso(v.get("timestamp")) });
    }
    session_chat("claude_code", if session.is_empty() { fallback_id.to_string() } else { session }, messages)
}

/// A Codex rollout file: `{timestamp, type: "session_meta"|"response_item", payload}`;
/// messages are payloads of `type: "message"` with `input_text`/`output_text` blocks.
pub fn parse_codex(lines: &str, fallback_id: &str) -> Vec<ImpChat> {
    let mut messages = Vec::new();
    let mut session = String::new();
    for l in lines.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(v) = serde_json::from_str::<Value>(l) else { continue };
        if v.get("type").and_then(Value::as_str) == Some("session_meta") {
            if let Some(s) = v.pointer("/payload/id").and_then(Value::as_str) {
                session = s.to_string();
            }
            continue;
        }
        let p = v.get("payload").unwrap_or(&v);
        if p.get("type").and_then(Value::as_str) != Some("message") {
            continue;
        }
        let role = match p.get("role").and_then(Value::as_str) {
            Some("user") => "user",
            Some("assistant") => "assistant",
            _ => continue,
        };
        let body = blocks_text(p.get("content").unwrap_or(&Value::Null), &["input_text", "output_text"]);
        // The first user turn of a rollout is the environment context, in tags.
        let body = if role == "user" { own_words(&body).to_string() } else { body };
        if body.trim().is_empty() {
            continue;
        }
        messages.push(ImpMsg { role, parts: vec![text(body)], ts: ms_from_iso(v.get("timestamp")) });
    }
    session_chat("codex", if session.is_empty() { fallback_id.to_string() } else { session }, messages)
}

fn session_chat(source: &'static str, id: String, messages: Vec<ImpMsg>) -> Vec<ImpChat> {
    if messages.is_empty() {
        return vec![];
    }
    let first_user = first_user_text(&messages);
    let created = messages.iter().map(|m| m.ts).filter(|t| *t > 0).min().unwrap_or(0);
    let updated = messages.iter().map(|m| m.ts).max().unwrap_or(0);
    vec![ImpChat { source, external_id: id, title: title_or(first_user, ""), created, updated, messages }]
}

// ─── Reading a file ──────────────────────────────────────────────────────────

/// Work out what a file is and parse it. `name` is its file name; a zip is
/// searched for `conversations.json` and the pictures beside it.
pub fn parse_file(name: &str, bytes: &[u8]) -> AppResult<Vec<ImpChat>> {
    let lower = name.to_lowercase();
    let (json_bytes, images) = if lower.ends_with(".zip") || bytes.starts_with(b"PK") {
        read_zip(bytes, MAX_EXPORT)?
    } else {
        (bytes.to_vec(), Images::default())
    };
    let src = String::from_utf8_lossy(&json_bytes);
    let trimmed = src.trim_start();
    if trimmed.starts_with('[') {
        let v: Value = serde_json::from_str(trimmed).map_err(|e| AppError::Invalid(format!("not valid JSON: {e}")))?;
        let first = v.as_array().and_then(|a| a.first());
        return Ok(match first {
            Some(f) if f.get("mapping").is_some() => parse_chatgpt(&v, &images),
            Some(f) if f.get("chat_messages").is_some() => parse_claude_ai(&v),
            None => vec![],
            _ => return Err(AppError::Invalid("this JSON is not a ChatGPT or Claude.ai conversations export".into())),
        });
    }
    // Session files: JSON lines.
    let stem = name.rsplit(['/', '\\']).next().unwrap_or(name).trim_end_matches(".jsonl").to_string();
    let probe = trimmed.lines().find(|l| !l.trim().is_empty()).and_then(|l| serde_json::from_str::<Value>(l).ok());
    let Some(probe) = probe else {
        return Err(AppError::Invalid("this file isn't an exported or saved chat. Pick a different file".into()));
    };
    if probe.get("payload").is_some() {
        Ok(parse_codex(trimmed, &stem))
    } else if probe.get("type").is_some() || probe.get("sessionId").is_some() {
        Ok(parse_claude_code(trimmed, &stem))
    } else {
        Err(AppError::Invalid("this file isn't an exported or saved chat. Pick a different file".into()))
    }
}

fn read_zip(bytes: &[u8], cap: u64) -> AppResult<(Vec<u8>, Images)> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| AppError::Invalid(format!("not a readable zip: {e}")))?;
    // Newer ChatGPT exports split the chats over conversations-000.json, conversations-001.json, …
    let mut shards: Vec<(String, Vec<u8>)> = Vec::new();
    let mut images = Images::default();
    let (mut total, mut chats) = (0u64, 0u64);
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(|e| AppError::Invalid(format!("zip entry: {e}")))?;
        let name = f.name().to_string();
        let base = name.rsplit('/').next().unwrap_or(&name).to_string();
        let low = base.to_lowercase();
        if low.starts_with("conversations") && low.ends_with(".json") && (low == "conversations.json" || low[13..low.len() - 5].trim_start_matches('-').chars().all(|c| c.is_ascii_digit())) {
            let mut b = Vec::new();
            // The packed size says nothing of what comes out: a small file can hold more than the memory here.
            chats += f.by_ref().take(cap - chats + 1).read_to_end(&mut b).map_err(|e| AppError::Invalid(format!("reading {base}: {e}")))? as u64;
            if chats > cap {
                return Err(AppError::Invalid(format!("the conversations in this zip come to over {} MB: too large to import in one go", cap / 1_048_576)));
            }
            shards.push((low, b));
        } else if [".png", ".jpg", ".jpeg", ".gif", ".webp"].iter().any(|e| low.ends_with(e)) && f.size() <= MAX_IMAGE && total + f.size() <= MAX_IMAGES_TOTAL {
            let mut b = Vec::new();
            if f.by_ref().take(MAX_IMAGE + 1).read_to_end(&mut b).is_ok_and(|n| n as u64 <= MAX_IMAGE) {
                total += b.len() as u64;
                images.0.insert(base, b);
            }
        }
    }
    shards.sort();
    let json = match shards.len() {
        0 => return Err(AppError::Invalid("no conversations.json in this zip".into())),
        1 => shards.remove(0).1,
        // The arrays joined into one: "[a]" + "[b]" → "[a,b]".
        _ => {
            let parts: Vec<String> = shards
                .iter()
                .map(|(_, b)| String::from_utf8_lossy(b).trim().trim_start_matches('[').trim_end_matches(']').trim().to_string())
                .filter(|p| !p.is_empty())
                .collect();
            format!("[{}]", parts.join(",")).into_bytes()
        }
    };
    Ok((json, images))
}

// ─── Writing ─────────────────────────────────────────────────────────────────

#[derive(Serialize, Default, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    /// Conversations found in the file.
    pub found: usize,
    pub imported: usize,
    /// Already imported before.
    pub skipped: usize,
    pub source: Option<String>,
    pub chat_ids: Vec<String>,
}

pub async fn import_parsed(db: &SqlitePool, chats: Vec<ImpChat>, zone_id: Option<&str>, project_id: Option<&str>, dry_run: bool) -> AppResult<ImportReport> {
    let mut rep = ImportReport { found: chats.len(), source: chats.first().map(|c| c.source.to_string()), ..Default::default() };
    let now = now_ts();
    for c in chats {
        let known: Option<String> = sqlx::query_scalar(
            "SELECT i.chat_id FROM imported_chats i JOIN chats c ON c.id = i.chat_id WHERE i.source = ?1 AND i.external_id = ?2",
        )
        .bind(c.source)
        .bind(&c.external_id)
        .fetch_optional(db)
        .await?;
        if known.is_some() {
            rep.skipped += 1;
            continue;
        }
        rep.imported += 1;
        if dry_run {
            continue;
        }
        let chat_id = new_id();
        let created = if c.created > 0 { c.created } else { now };
        let updated = if c.updated > 0 { c.updated } else { c.messages.iter().map(|m| m.ts).max().filter(|t| *t > 0).unwrap_or(created) };
        let mut tx = db.begin_with(crate::db::WRITE).await?;
        sqlx::query(
            "INSERT INTO chats (id, title, zone_id, project_id, project_context_enabled, knowledge_enabled, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 0, 0, ?5, ?6)",
        )
        .bind(&chat_id)
        .bind(&c.title)
        .bind(zone_id)
        .bind(project_id)
        .bind(created)
        .bind(updated)
        .execute(&mut *tx)
        .await?;
        let mut prev = created - 1;
        for m in &c.messages {
            // Strictly increasing, so a tie in the export cannot reorder the chat.
            let ts = if m.ts > prev { m.ts } else { prev + 1 };
            prev = ts;
            let active_zone = if m.role == "assistant" { zone_id } else { None };
            sqlx::query(
                "INSERT INTO messages (id, chat_id, role, content, tool_calls, tool_call_id, reasoning, zone_id, active_zone_id, created_at)
                 VALUES (?1, ?2, ?3, ?4, NULL, NULL, NULL, NULL, ?5, ?6)",
            )
            .bind(new_id())
            .bind(&chat_id)
            .bind(m.role)
            .bind(serde_json::to_string(&m.parts)?)
            .bind(active_zone)
            .bind(ts)
            .execute(&mut *tx)
            .await?;
        }
        // The claim is made inside the transaction: two imports of one file at once (a double click, a retry over the
        // API) both pass the check above, and the second would add every chat again. Whoever's insert lands first
        // keeps the chat; the other rolls back. A deleted chat's row went with it (ON DELETE CASCADE), so it can come back.
        let claimed = sqlx::query("INSERT INTO imported_chats (source, external_id, chat_id, imported_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(source, external_id) DO NOTHING")
            .bind(c.source)
            .bind(&c.external_id)
            .bind(&chat_id)
            .bind(now)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        if claimed == 0 {
            tx.rollback().await?;
            rep.imported -= 1;
            rep.skipped += 1;
            continue;
        }
        tx.commit().await?;
        rep.chat_ids.push(chat_id);
    }
    Ok(rep)
}

/// The largest export read in one go: it is held in memory twice over (the bytes, then the parsed JSON).
const MAX_EXPORT: u64 = 1536 * 1024 * 1024;

pub async fn import_file(db: &SqlitePool, path: &str, zone_id: Option<String>, project_id: Option<String>, dry_run: bool) -> AppResult<ImportReport> {
    // Reading and parsing a large export takes seconds of CPU: off the async workers, so the window and the API stay answering.
    let p = path.to_string();
    let chats = tokio::task::spawn_blocking(move || -> AppResult<Vec<ImpChat>> {
        let len = std::fs::metadata(&p).map_err(|e| AppError::Invalid(format!("read {p}: {e}")))?.len();
        if len > MAX_EXPORT {
            return Err(AppError::Invalid(format!("{p} is {} MB: too large to import in one go (the limit is {} MB); split the export or import its conversations.json", len / 1_048_576, MAX_EXPORT / 1_048_576)));
        }
        let bytes = std::fs::read(&p).map_err(|e| AppError::Invalid(format!("read {p}: {e}")))?;
        parse_file(&p, &bytes)
    })
    .await
    .map_err(|e| AppError::Invalid(format!("import stopped: {e}")))??;
    import_parsed(db, chats, zone_id.as_deref().filter(|s| !s.is_empty()), project_id.as_deref().filter(|s| !s.is_empty()), dry_run).await
}

/// The same, for a file the caller holds (a phone's upload): `name` is its file name, `data` its bytes as base64.
pub async fn import_upload(db: &SqlitePool, name: &str, data: String, zone_id: Option<String>, project_id: Option<String>, dry_run: bool) -> AppResult<ImportReport> {
    // Owned, not copied: `data` can be a couple of hundred MB of base64.
    let name = name.to_string();
    let chats = tokio::task::spawn_blocking(move || -> AppResult<Vec<ImpChat>> {
        use base64::Engine;
        let bytes = base64::engine::general_purpose::STANDARD.decode(data.trim()).map_err(|e| AppError::Invalid(format!("the file's bytes are not base64: {e}")))?;
        parse_file(&name, &bytes)
    })
    .await
    .map_err(|e| AppError::Invalid(format!("import stopped: {e}")))??;
    import_parsed(db, chats, zone_id.as_deref().filter(|s| !s.is_empty()), project_id.as_deref().filter(|s| !s.is_empty()), dry_run).await
}

/// Import conversations from a ChatGPT or Claude.ai export (`.zip` or its
/// `conversations.json`) or a Claude Code / Codex session file (`.jsonl`), as
/// chats in `zone_id` and `project_id` when given. `dry_run` only counts.
#[tauri::command(root = "crate")]
pub async fn import_chats(app: tauri::AppHandle, state: State<'_, AppState>, path: String, zone_id: Option<String>, project_id: Option<String>, dry_run: Option<bool>) -> AppResult<ImportReport> {
    let dry = dry_run.unwrap_or(false);
    let rep = import_file(&state.db, &path, zone_id, project_id, dry).await?;
    if rep.imported > 0 && !dry {
        use tauri::Emitter;
        let _ = app.emit("chats-changed", serde_json::json!({}));
    }
    Ok(rep)
}

#[tauri::command(root = "crate")]
pub async fn import_chats_upload(app: tauri::AppHandle, state: State<'_, AppState>, name: String, data: String, zone_id: Option<String>, project_id: Option<String>, dry_run: Option<bool>) -> AppResult<ImportReport> {
    let dry = dry_run.unwrap_or(false);
    let rep = import_upload(&state.db, &name, data, zone_id, project_id, dry).await?;
    if rep.imported > 0 && !dry {
        use tauri::Emitter;
        let _ = app.emit("chats-changed", serde_json::json!({}));
    }
    Ok(rep)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_message_that_starts_with_a_tag_is_kept_and_the_tools_own_blocks_are_not() {
        let line = |text: &str| json!({ "type": "user", "sessionId": "s", "message": { "content": text } }).to_string();
        let said = [
            "<Button> doesn't render",
            "<my-button>x</my-button> is blank",
            "<ide_opened_file>The user opened a.ts</ide_opened_file>\n\nfix this",
            "<command-name>/clear</command-name>\n<command-args></command-args>",
            "<system-reminder>cut off",
        ].map(|t| line(t)).join("\n");
        let chat = parse_claude_code(&said, "f").remove(0);
        let texts: Vec<&str> = chat.messages.iter().filter_map(|m| match &m.parts[0] { ContentPart::Text { text } => Some(text.as_str()), _ => None }).collect();
        assert_eq!(texts, ["<Button> doesn't render", "<my-button>x</my-button> is blank", "fix this"]);
    }

    #[test]
    fn a_zip_that_unpacks_to_too_much_is_refused() {
        use std::io::Write;
        let mut buf = std::io::Cursor::new(Vec::new());
        let mut z = zip::ZipWriter::new(&mut buf);
        for n in ["conversations-000.json", "conversations-001.json"] {
            z.start_file(n, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(&[b' '; 700_000]).unwrap();
        }
        z.finish().unwrap();
        assert!(buf.get_ref().len() < 10_000, "small until it is unpacked");
        assert!(read_zip(buf.get_ref(), 1_048_576).err().unwrap().to_string().contains("too large"));
        assert!(read_zip(buf.get_ref(), 1_400_000).is_ok());
    }

    // Shapes as ChatGPT's export writes them: a `mapping` tree, the live branch ending at `current_node`.
    fn chatgpt() -> Value {
        json!([{
            "title": "Trip to Taupo", "create_time": 1700000000.5, "update_time": 1700000100.0,
            "conversation_id": "conv-1", "current_node": "n4",
            "mapping": {
                "root": {"id": "root", "message": null, "parent": null, "children": ["n1"]},
                "n1": {"id": "n1", "parent": "root", "children": ["n2"], "message": {"id": "n1", "author": {"role": "system"}, "create_time": null,
                    "content": {"content_type": "text", "parts": [""]}, "metadata": {"is_visually_hidden_from_conversation": true}}},
                "n2": {"id": "n2", "parent": "n1", "children": ["n3", "n3b"], "message": {"id": "n2", "author": {"role": "user"}, "create_time": 1700000010.0,
                    "content": {"content_type": "multimodal_text", "parts": ["What should I pack?", {"content_type": "image_asset_pointer", "asset_pointer": "file-service://file-ABCDEFGH1234", "width": 10, "height": 10}]}, "metadata": {}}},
                "n3b": {"id": "n3b", "parent": "n2", "children": [], "message": {"id": "n3b", "author": {"role": "assistant"}, "create_time": 1700000020.0,
                    "content": {"content_type": "text", "parts": ["An abandoned branch"]}, "metadata": {}}},
                "n3": {"id": "n3", "parent": "n2", "children": ["n4"], "message": {"id": "n3", "author": {"role": "tool"}, "create_time": 1700000021.0,
                    "content": {"content_type": "text", "parts": ["tool output"]}, "metadata": {}}},
                "n4": {"id": "n4", "parent": "n3", "children": [], "message": {"id": "n4", "author": {"role": "assistant"}, "create_time": 1700000030.0,
                    "content": {"content_type": "text", "parts": ["Pack a jacket."]}, "metadata": {}}}
            }
        }])
    }

    #[test]
    fn chatgpt_follows_the_live_branch_and_keeps_pictures() {
        let mut imgs = Images::default();
        imgs.0.insert("file-ABCDEFGH1234-photo.png".into(), vec![137, 80, 78, 71]);
        let c = &parse_chatgpt(&chatgpt(), &imgs)[0];
        assert_eq!((c.source, c.external_id.as_str(), c.title.as_str()), ("chatgpt", "conv-1", "Trip to Taupo"));
        assert_eq!(c.created, 1_700_000_000_500);
        let roles: Vec<_> = c.messages.iter().map(|m| m.role).collect();
        assert_eq!(roles, ["user", "assistant"]);
        assert!(matches!(&c.messages[0].parts[1], ContentPart::ImageUrl { image_url } if image_url.url.starts_with("data:image/png;base64,")));
        assert!(matches!(&c.messages[1].parts[0], ContentPart::Text { text } if text == "Pack a jacket."));
        // Without the picture in the export, a note stands in for it.
        let c = &parse_chatgpt(&chatgpt(), &Images::default())[0];
        assert!(matches!(&c.messages[0].parts[1], ContentPart::Text { text } if text.contains("not in the export")));
    }

    fn claude() -> Value {
        json!([{
            "uuid": "u-1", "name": "", "created_at": "2024-05-01T10:00:00.000000Z", "updated_at": "2024-05-01T10:05:00.000000Z",
            "account": {"uuid": "a"},
            "chat_messages": [
                {"uuid": "m1", "sender": "human", "text": "Summarise this file please", "created_at": "2024-05-01T10:00:01.000000Z",
                 "content": [{"type": "text", "text": "Summarise this file please"}],
                 "attachments": [{"file_name": "notes.txt", "file_size": 5, "file_type": "txt", "extracted_content": "hello"}], "files": []},
                {"uuid": "m2", "sender": "assistant", "text": "Here you go.", "created_at": "2024-05-01T10:00:09.000000Z",
                 "content": [{"type": "text", "text": "Here you go."}], "attachments": [], "files": []}
            ]
        }])
    }

    #[test]
    fn claude_ai_keeps_text_attachments_and_dates_and_names_an_unnamed_chat() {
        let c = &parse_claude_ai(&claude())[0];
        assert_eq!((c.source, c.external_id.as_str()), ("claude_ai", "u-1"));
        assert_eq!(c.title, "Summarise this file please");
        assert_eq!(c.created, 1_714_557_600_000);
        assert_eq!(c.messages.len(), 2);
        assert!(matches!(&c.messages[0].parts[0], ContentPart::Text { text } if text == "[Attachment: notes.txt]\nhello"));
    }

    #[test]
    fn claude_code_and_codex_sessions_read_their_messages_only() {
        let cc = [
            r#"{"type":"summary","summary":"x"}"#,
            r#"{"type":"user","sessionId":"s-1","timestamp":"2024-05-01T10:00:00.000Z","message":{"role":"user","content":"fix the bug"}}"#,
            r#"{"type":"assistant","sessionId":"s-1","timestamp":"2024-05-01T10:00:05.000Z","message":{"role":"assistant","content":[{"type":"thinking","thinking":"hm"},{"type":"text","text":"Looking."},{"type":"tool_use","id":"t","name":"Read","input":{}}]}}"#,
            r#"{"type":"user","sessionId":"s-1","timestamp":"2024-05-01T10:00:06.000Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t","content":"file"}]}}"#,
        ].join("\n");
        let c = &parse_claude_code(&cc, "f")[0];
        assert_eq!((c.source, c.external_id.as_str(), c.messages.len()), ("claude_code", "s-1", 2));
        let cx = [
            r#"{"timestamp":"2024-05-01T10:00:00.000Z","type":"session_meta","payload":{"id":"r-1"}}"#,
            r#"{"timestamp":"2024-05-01T10:00:01.000Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>x</environment_context>"}]}}"#,
            r#"{"timestamp":"2024-05-01T10:00:02.000Z","type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"add a test"}]}}"#,
            r#"{"timestamp":"2024-05-01T10:00:03.000Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Done."}]}}"#,
        ].join("\n");
        let c = &parse_file("rollout-x.jsonl", cx.as_bytes()).unwrap()[0];
        assert_eq!((c.source, c.external_id.as_str(), c.messages.len()), ("codex", "r-1", 2));
    }

    #[tokio::test]
    async fn an_upload_is_base64_bytes_with_a_name() {
        use base64::Engine;
        let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let data = base64::engine::general_purpose::STANDARD.encode(claude().to_string());
        let dry = import_upload(&pool, "conversations.json", data.clone(), None, None, true).await.unwrap();
        assert_eq!((dry.found, dry.imported), (1, 1));
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chats").fetch_one(&pool).await.unwrap();
        assert_eq!(n, 0);
        assert_eq!(import_upload(&pool, "conversations.json", data.clone(), None, None, false).await.unwrap().imported, 1);
        assert!(import_upload(&pool, "x.json", "not base64!!".to_string(), None, None, false).await.is_err());
    }

    #[tokio::test]
    async fn two_imports_at_once_add_each_chat_once() {
        let dir = std::env::temp_dir().join(format!("mz-import-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("t.db");
        let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(4).connect_with(sqlx::sqlite::SqliteConnectOptions::new().filename(&db).create_if_missing(true).busy_timeout(std::time::Duration::from_secs(10)).foreign_keys(true)).await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        let go = |p: SqlitePool| async move { import_parsed(&p, parse_file("conversations.json", claude().to_string().as_bytes()).unwrap(), None, None, false).await.unwrap() };
        let (a, b) = tokio::join!(go(pool.clone()), go(pool.clone()));
        assert_eq!(a.imported + b.imported, 1, "one of them imports it, the other finds it taken");
        assert_eq!(a.skipped + b.skipped, 1);
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM chats").fetch_one(&pool).await.unwrap();
        assert_eq!(n, 1);
        let ix: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_imported_chats_chat'").fetch_one(&pool).await.unwrap();
        assert_eq!(ix, 1, "deleting a chat finds its imported row by an index");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_that_is_neither_is_refused() {
        assert!(parse_file("x.json", br#"[{"foo":1}]"#).is_err());
        assert!(parse_file("x.txt", b"hello").is_err());
    }

    #[tokio::test]
    async fn importing_twice_adds_nothing_and_a_deleted_chat_can_come_back() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        sqlx::query("PRAGMA foreign_keys = ON").execute(&pool).await.unwrap();
        let go = |p: &SqlitePool| {
            let chats = parse_file("conversations.json", claude().to_string().as_bytes()).unwrap();
            let p = p.clone();
            async move { import_parsed(&p, chats, None, None, false).await.unwrap() }
        };
        let first = go(&pool).await;
        assert_eq!((first.found, first.imported, first.skipped), (1, 1, 0));
        let again = go(&pool).await;
        assert_eq!((again.imported, again.skipped), (0, 1));
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages").fetch_one(&pool).await.unwrap();
        assert_eq!(n, 2);
        let ts: Vec<i64> = sqlx::query_scalar("SELECT created_at FROM messages ORDER BY created_at").fetch_all(&pool).await.unwrap();
        assert!(ts[0] < ts[1] && ts[0] > 1_714_000_000_000);
        sqlx::query("DELETE FROM chats").execute(&pool).await.unwrap();
        assert_eq!(go(&pool).await.imported, 1);
    }

    #[test]
    fn a_zip_is_searched_for_conversations_and_pictures() {
        use std::io::Write;
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            z.start_file("conversations.json", o).unwrap();
            z.write_all(chatgpt().to_string().as_bytes()).unwrap();
            z.start_file("file-ABCDEFGH1234-photo.png", o).unwrap();
            z.write_all(&[137, 80, 78, 71]).unwrap();
            z.finish().unwrap();
        }
        let c = &parse_file("export.zip", buf.get_ref()).unwrap()[0];
        assert!(matches!(&c.messages[0].parts[1], ContentPart::ImageUrl { .. }));
    }

    #[test]
    fn a_message_to_a_tool_is_not_part_of_the_chat() {
        let mut c = chatgpt();
        let msg = c[0]["mapping"]["n4"]["message"].clone();
        let mut call = msg.clone();
        call["recipient"] = json!("python");
        let before = parse_chatgpt(&c, &Images::default())[0].messages.len();
        c[0]["mapping"]["n4"]["message"] = call;
        assert_eq!(parse_chatgpt(&c, &Images::default())[0].messages.len(), before - 1);
    }

    #[test]
    fn a_zip_with_shards_gives_every_conversation() {
        use std::io::Write;
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default();
            let mut second = chatgpt();
            second[0]["conversation_id"] = json!("other");
            for (name, body) in [("conversations-001.json", second), ("conversations-000.json", chatgpt()), ("conversations-empty.json", json!([]))] {
                z.start_file(name, o).unwrap();
                z.write_all(body.to_string().as_bytes()).unwrap();
            }
            z.finish().unwrap();
        }
        assert_eq!(parse_file("export.zip", buf.get_ref()).unwrap().len(), 2);
    }
}
