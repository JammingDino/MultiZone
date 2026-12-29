//! Import conversations from other apps (0.24): ChatGPT's and Claude.ai's data
//! exports (`conversations.json`, bare or inside the export zip) and Claude Code
//! and Codex session files (`.jsonl`). Each conversation becomes a chat with its
//! messages, timestamps and title; pictures that the export carries (ChatGPT's
//! zip) ride along. Importing the same file again adds nothing: a conversation is
//! remembered by its id in `imported_chats`. A newer export of one adds its new
//! messages at the end of the chat ([`add_new`]) and changes nothing else in it.
use crate::commands::{new_id, now_ts};
use crate::error::{AppError, AppResult};
use crate::llm::types::{ContentPart, ImageUrl};
use crate::state::AppState;
use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::sync::LazyLock;
use tauri::State;

const MAX_IMAGE: u64 = 6 * 1024 * 1024;
const MAX_IMAGES_TOTAL: u64 = 256 * 1024 * 1024;

pub struct ImpMsg {
    pub role: &'static str,
    pub parts: Vec<ContentPart>,
    /// What it thought before it said this, where the export has it.
    pub reasoning: Option<String>,
    /// The message's id in the export, where it has one.
    pub id: Option<String>,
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

    /// The picture a ChatGPT `file-service://…` or `sediment://…` address means, or a line that says it isn't here.
    fn part(&self, address: &str) -> ContentPart {
        self.find(address.rsplit("://").next().unwrap_or(address)).unwrap_or_else(|| text("[An image that was in this conversation is not in the export]"))
    }
}

/// `body` in a code block that no line of its own can close.
fn fenced(lang: &str, body: &str) -> String {
    let ticks = body.split(|c| c != '`').map(str::len).max().unwrap_or(0).max(2) + 1;
    let fence = "`".repeat(ticks);
    format!("{fence}{lang}\n{}\n{fence}", body.trim_end())
}

fn str_of(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from)
}

fn text(t: impl Into<String>) -> ContentPart {
    ContentPart::Text { text: t.into() }
}

/// Pieces of text as one, the empty ones left out; None when nothing is left.
fn joined<'a>(pieces: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let kept: Vec<&str> = pieces.into_iter().map(str::trim).filter(|p| !p.is_empty()).collect();
    (!kept.is_empty()).then(|| kept.join("\n\n"))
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
/// What it thought, the pictures it made and the code it ran (with what that printed)
/// are nodes of their own before an answer: they go with that answer.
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
        let mut messages: Vec<ImpMsg> = Vec::new();
        let mut thought: Vec<String> = Vec::new();
        // What was made before the answer it belongs to, as the first of those messages names and dates it.
        let mut made: Option<ImpMsg> = None;
        for node in path {
            let Some(m) = node.get("message").filter(|m| m.is_object()) else { continue };
            if m.pointer("/metadata/is_visually_hidden_from_conversation").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let kind = m.pointer("/content/content_type").and_then(Value::as_str).unwrap_or("");
            let to = m.get("recipient").and_then(Value::as_str).unwrap_or("all");
            let (id, ts) = (str_of(m, "id").or_else(|| str_of(node, "id")), ms_from_secs(m.get("create_time")));
            let role = match m.pointer("/author/role").and_then(Value::as_str) {
                Some("user") => "user",
                Some("assistant") if kind == "thoughts" => {
                    for t in m.pointer("/content/thoughts").and_then(Value::as_array).into_iter().flatten() {
                        let head = str_of(t, "summary").map(|s| format!("**{s}**")).unwrap_or_default();
                        thought.extend(joined([head.as_str(), t["content"].as_str().unwrap_or("")]));
                    }
                    continue;
                }
                Some("assistant") if to == "all" => "assistant",
                // Addressed to a tool (python, browser, dalle): a call, not something it said. The code it ran is kept.
                Some("assistant") if to == "python" => "code",
                Some("tool") => "tool",
                _ => continue,
            };
            if role == "code" || role == "tool" {
                let mut parts = Vec::new();
                match kind {
                    "code" if role == "code" => parts.extend(str_of(&m["content"], "text").map(|c| text(fenced("python", &c)))),
                    "execution_output" => parts.extend(str_of(&m["content"], "text").map(|c| text(fenced("", &c)))),
                    _ => {}
                }
                let shown = m.pointer("/content/parts").and_then(Value::as_array).into_iter().flatten().filter(|p| p["content_type"] == "image_asset_pointer").filter_map(|p| p["asset_pointer"].as_str());
                let plots = m.pointer("/metadata/aggregate_result/messages").and_then(Value::as_array).into_iter().flatten().filter_map(|p| p["image_url"].as_str());
                parts.extend(shown.chain(plots).map(|ptr| images.part(ptr)));
                if !parts.is_empty() {
                    made.get_or_insert_with(|| ImpMsg { role: "assistant", parts: vec![], reasoning: None, id, ts }).parts.extend(parts);
                }
                continue;
            }
            if role == "user" {
                // It answered with these alone.
                messages.extend(made.take().map(|m| ImpMsg { reasoning: joined(thought.iter().map(String::as_str)), ..m }));
                thought.clear();
            }
            let mut parts = Vec::new();
            for p in m.pointer("/content/parts").and_then(Value::as_array).into_iter().flatten() {
                match p {
                    Value::String(s) if !s.trim().is_empty() => parts.push(text(s.clone())),
                    Value::Object(_) if p.get("content_type").and_then(Value::as_str) == Some("image_asset_pointer") => {
                        parts.push(images.part(p.get("asset_pointer").and_then(Value::as_str).unwrap_or("")));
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
            let mut reasoning = None;
            if role == "assistant" {
                reasoning = joined(std::mem::take(&mut thought).iter().map(String::as_str));
                parts.splice(0..0, made.take().into_iter().flat_map(|m| m.parts));
            }
            messages.push(ImpMsg { role, parts, reasoning, id, ts });
        }
        messages.extend(made.map(|m| ImpMsg { reasoning: joined(thought.iter().map(String::as_str)), ..m }));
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
            let reasoning = joined(m["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "thinking").filter_map(|b| b["thinking"].as_str()));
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
            messages.push(ImpMsg { role, parts, reasoning, id: str_of(m, "uuid"), ts: ms_from_iso(m.get("created_at")) });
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

/// The tags Claude Code and Codex themselves write into a user's message, before the user's words. Only these: any other
/// tag a message starts with is the user's.
const TOOL_TAGS: &[&str] = &[
    "command-name", "command-message", "command-args", "local-command-stdout", "local-command-stderr", "local-command-caveat", "bash-input", "bash-stdout",
    "bash-stderr", "bash-exit-code", "system-reminder", "task-notification", "user-prompt-submit-hook", "user-memory-input", "ide_opened_file", "ide_selection",
    "ide_diagnostics", "new-diagnostics", "teammate-message", "agent-message", "cross-session-message", "webhook-payload", "fork-boilerplate",
    "persisted-output", "mcp-resource", "system-note",
    "environment_context", "user_instructions", "user_shell_command", "turn_aborted", "subagent_notification", "skill", "INSTRUCTIONS",
];

/// What the user wrote of a session's message: without the blocks the tool put before it ([`TOOL_TAGS`]). One that is never
/// closed is someone writing about the tag.
fn own_words(body: &str) -> &str {
    static OPEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^<([A-Za-z][\w-]*)(?:\s[^>]*)?>").unwrap());
    let mut rest = body.trim();
    while let Some(tag) = OPEN.captures(rest).map(|c| c.get(1).unwrap().as_str()).filter(|t| TOOL_TAGS.contains(t)) {
        let end = format!("</{tag}>");
        let Some(at) = rest.find(&end) else { break };
        // What follows a finished background task is the tool's too.
        if tag == "task-notification" {
            return "";
        }
        rest = rest[at + end.len()..].trim_start();
    }
    rest
}

/// A Claude Code session file: one JSON object per line, `type` user/assistant,
/// `message.content` a string or blocks (tool calls and results are left out),
/// `timestamp` ISO, `sessionId`. Thinking has a line of its own, before what it led to.
pub fn parse_claude_code(lines: &str, fallback_id: &str) -> Vec<ImpChat> {
    let mut messages = Vec::new();
    let mut thought: Vec<String> = Vec::new();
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
        let blocks = v.pointer("/message/content").and_then(Value::as_array).into_iter().flatten();
        thought.extend(blocks.filter(|b| role == "assistant" && b["type"] == "thinking").filter_map(|b| str_of(b, "thinking")));
        let body = blocks_text(v.pointer("/message/content").unwrap_or(&Value::Null), &["text"]);
        let body = if role == "user" { own_words(&body).to_string() } else { body };
        if body.trim().is_empty() {
            continue;
        }
        let reasoning = joined(std::mem::take(&mut thought).iter().map(String::as_str)).filter(|_| role == "assistant");
        messages.push(ImpMsg { role, parts: vec![text(body)], reasoning, id: None, ts: ms_from_iso(v.get("timestamp")) });
    }
    session_chat("claude_code", if session.is_empty() { fallback_id.to_string() } else { session }, messages)
}

/// A Codex rollout file: `{timestamp, type: "session_meta"|"response_item", payload}`;
/// messages are payloads of `type: "message"` with `input_text`/`output_text` blocks, and
/// the summary of what it thought comes before in `type: "reasoning"`.
pub fn parse_codex(lines: &str, fallback_id: &str) -> Vec<ImpChat> {
    let mut messages = Vec::new();
    let mut thought: Vec<String> = Vec::new();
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
        if p["type"] == "reasoning" {
            thought.extend(p["summary"].as_array().into_iter().flatten().filter_map(|b| str_of(b, "text")));
        }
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
        let reasoning = joined(std::mem::take(&mut thought).iter().map(String::as_str)).filter(|_| role == "assistant");
        messages.push(ImpMsg { role, parts: vec![text(body)], reasoning, id: None, ts: ms_from_iso(v.get("timestamp")) });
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
    /// Already imported before, and nothing new in it.
    pub skipped: usize,
    /// Already imported before, with new messages; and how many those are.
    pub updated: usize,
    pub added: usize,
    /// Of the skipped ones, those whose chat is locked now: whether they have anything new can't be told.
    pub locked: usize,
    /// And those deleted a moment ago, while Undo is still offered: once that is over, the file brings them back as new chats.
    pub deleted: usize,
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
        if let Some(chat) = known {
            match add_new(db, &chat, &c, dry_run).await? {
                Some(0) => rep.skipped += 1,
                None => {
                    rep.skipped += 1;
                    let deleted = crate::chat_lock::lock_root(db, &chat).await?.as_deref() == Some(crate::chat_lock::DELETED);
                    *(if deleted { &mut rep.deleted } else { &mut rep.locked }) += 1;
                }
                Some(n) => {
                    (rep.updated, rep.added) = (rep.updated + 1, rep.added + n);
                    if !dry_run {
                        crate::commands::mirror::mirror_chat_best_effort(db, &chat).await;
                        rep.chat_ids.push(chat);
                    }
                }
            }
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
        for (m, ts) in c.messages.iter().zip(times(&c.messages, created - 1)) {
            insert_message(&mut tx, &chat_id, m, zone_id, ts).await?;
        }
        remember(&mut tx, &chat_id, &c).await?;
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
        crate::commands::mirror::mirror_chat_best_effort(db, &chat_id).await;
        rep.chat_ids.push(chat_id);
    }
    Ok(rep)
}

/// When each message goes in a chat, after `prev`: strictly increasing, so a tie in the export cannot reorder the chat.
fn times<'a>(messages: impl IntoIterator<Item = &'a ImpMsg>, mut prev: i64) -> Vec<i64> {
    messages
        .into_iter()
        .map(|m| {
            prev = m.ts.max(prev + 1);
            prev
        })
        .collect()
}

async fn insert_message(tx: &mut SqliteConnection, chat_id: &str, m: &ImpMsg, zone_id: Option<&str>, ts: i64) -> AppResult<()> {
    let active_zone = if m.role == "assistant" { zone_id } else { None };
    sqlx::query(
        "INSERT INTO messages (id, chat_id, role, content, tool_calls, tool_call_id, reasoning, zone_id, active_zone_id, created_at)
         VALUES (?1, ?2, ?3, ?4, NULL, NULL, ?7, NULL, ?5, ?6)",
    )
    .bind(new_id())
    .bind(chat_id)
    .bind(m.role)
    .bind(serde_json::to_string(&m.parts)?)
    .bind(active_zone)
    .bind(ts)
    .bind(&m.reasoning)
    .execute(tx)
    .await?;
    Ok(())
}

/// All the export has of this chat is in it now, or was.
async fn remember(tx: &mut SqliteConnection, chat_id: &str, c: &ImpChat) -> AppResult<()> {
    let ids: Vec<&String> = c.messages.iter().filter_map(|m| m.id.as_ref()).collect();
    sqlx::query("INSERT OR IGNORE INTO imported_messages (chat_id, external_id) SELECT ?1, value FROM json_each(?2)")
        .bind(chat_id)
        .bind(serde_json::to_string(&ids)?)
        .execute(tx)
        .await?;
    Ok(())
}

/// Add what `c` has that an earlier import of it did not, at the end of the chat: after what the user wrote in it since.
/// How many messages; None: the chat is locked, or deleted a moment ago.
async fn add_new(db: &SqlitePool, chat: &str, c: &ImpChat, dry_run: bool) -> AppResult<Option<usize>> {
    if crate::chat_lock::by_agent() {
        return Ok(Some(0)); // a file it made would put words in any chat
    }
    if crate::chat_lock::ensure_open(db, chat).await.is_err() {
        return Ok(None);
    }
    let mut tx = db.begin_with(crate::db::WRITE).await?;
    let known: HashSet<String> = sqlx::query_scalar("SELECT external_id FROM imported_messages WHERE chat_id = ?1").bind(chat).fetch_all(&mut *tx).await?.into_iter().collect();
    let new: Vec<&ImpMsg> = if !known.is_empty() && c.messages.iter().all(|m| m.id.is_some()) {
        // One unknown among the known is what an older app left out (a picture ChatGPT made): the end of the chat is not its place.
        let last = c.messages.iter().rposition(|m| m.id.as_ref().is_some_and(|id| known.contains(id)));
        c.messages.iter().skip(last.map_or(0, |i| i + 1)).collect()
    } else {
        let here: Vec<Here> = sqlx::query_as("SELECT role, content, created_at FROM messages WHERE chat_id = ?1 ORDER BY created_at, id").bind(chat).fetch_all(&mut *tx).await?;
        if here.iter().any(|h| crate::chat_lock::seal::is_sealed(&h.1)) {
            return Ok(None);
        }
        let imported_at: i64 = sqlx::query_scalar("SELECT imported_at FROM imported_chats WHERE chat_id = ?1").bind(chat).fetch_one(&mut *tx).await?;
        let removed: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT IFNULL(json_extract(detail, '$.from'), 0), IFNULL(json_extract(detail, '$.count'), 0) FROM session_events
              WHERE chat_id = ?1 AND kind = 'messages_removed' AND json_valid(detail) ORDER BY created_at",
        )
        .bind(chat)
        .fetch_all(&mut *tx)
        .await?;
        new_by_content(&here, c, imported_at, &removed)?
    };
    let n = new.len();
    if dry_run {
        return Ok(Some(n));
    }
    if n > 0 {
        let (last, zone): (Option<i64>, Option<String>) =
            sqlx::query_as("SELECT (SELECT MAX(created_at) FROM messages WHERE chat_id = ?1), zone_id FROM chats WHERE id = ?1").bind(chat).fetch_one(&mut *tx).await?;
        let at = times(new.iter().copied(), last.unwrap_or(0));
        for (m, ts) in new.iter().zip(&at) {
            insert_message(&mut tx, chat, m, zone.as_deref(), *ts).await?;
        }
        sqlx::query("UPDATE chats SET updated_at = MAX(updated_at, ?1) WHERE id = ?2").bind(at.last()).bind(chat).execute(&mut *tx).await?;
    }
    remember(&mut tx, chat, c).await?;
    tx.commit().await?;
    Ok(Some(n))
}

/// A message of the chat here: role, content, when.
type Here = (String, String, i64);

/// The messages of `c` its first import didn't have, for a chat from before their ids were kept (or an export with none).
/// Each keeps its place and its time, so what comes after the last one that is still here is new; the ones between that
/// are gone from here were deleted by the user. `removed`: each time the user deleted
/// the end of the chat, from when, and how many messages.
fn new_by_content<'a>(here: &[Here], c: &'a ImpChat, imported_at: i64, removed: &[(i64, i64)]) -> AppResult<Vec<&'a ImpMsg>> {
    let at = times(&c.messages, c.created - 1);
    let (mut next, mut last) = (0, None);
    for (i, m) in c.messages.iter().enumerate() {
        let content = serde_json::to_string(&m.parts)?;
        let rest = || here.iter().enumerate().skip(next).filter(|(_, h)| h.0 == m.role);
        // What the user typed here since may read the same: that is not the export's.
        let same = rest().find(|(_, h)| m.ts > 0 && h.2 == at[i]).or_else(|| rest().find(|(_, h)| h.1 == content && (h.2 < imported_at || m.ts == 0)));
        if let Some((j, _)) = same {
            (next, last) = (j + 1, Some(i));
        }
    }
    let mut new: Vec<(usize, &ImpMsg)> = c.messages.iter().enumerate().skip(last.map_or(0, |i| i + 1)).collect();
    if last.is_none() {
        new.retain(|(i, _)| at[*i] > imported_at); // nothing to go by: only what can't have been there
    }
    // Its last answer was made again here: the export's own is the one it replaced.
    if last.is_some_and(|i| c.messages[i].role == "user") && here.get(next).is_some_and(|h| h.0 == "assistant" && h.2 >= imported_at) {
        let answers = new.iter().take_while(|(_, m)| m.role == "assistant").count();
        new.drain(..answers);
    }
    for (from, count) in removed {
        let mut left = *count;
        new.retain(|(i, _)| {
            let gone = left > 0 && at[*i] >= *from && at[*i] < imported_at;
            left -= i64::from(gone);
            !gone
        });
    }
    Ok(new.into_iter().map(|(_, m)| m).collect())
}

/// The largest export read in one go: it is held in memory twice over (the bytes, then the parsed JSON).
const MAX_EXPORT: u64 = 1536 * 1024 * 1024;

fn check_size(name: &str, len: u64) -> AppResult<()> {
    if len > MAX_EXPORT {
        return Err(AppError::Invalid(format!("{name} is {} MB: too large to import in one go (the limit is {} MB); split the export or import its conversations.json", len / 1_048_576, MAX_EXPORT / 1_048_576)));
    }
    Ok(())
}

pub async fn import_file(db: &SqlitePool, path: &str, zone_id: Option<String>, project_id: Option<String>, dry_run: bool) -> AppResult<ImportReport> {
    // Reading and parsing a large export takes seconds of CPU: off the async workers, so the window and the API stay answering.
    let p = path.to_string();
    let chats = tokio::task::spawn_blocking(move || -> AppResult<Vec<ImpChat>> {
        let len = std::fs::metadata(&p).map_err(|e| AppError::Invalid(format!("read {p}: {e}")))?.len();
        check_size(&p, len)?;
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
        check_size(&name, data.len() as u64 / 4 * 3)?; // before it is held a second time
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
    if rep.imported + rep.updated > 0 && !dry {
        use tauri::Emitter;
        let _ = app.emit("chats-changed", serde_json::json!({}));
    }
    Ok(rep)
}

#[tauri::command(root = "crate")]
pub async fn import_chats_upload(app: tauri::AppHandle, state: State<'_, AppState>, name: String, data: String, zone_id: Option<String>, project_id: Option<String>, dry_run: Option<bool>) -> AppResult<ImportReport> {
    let dry = dry_run.unwrap_or(false);
    let rep = import_upload(&state.db, &name, data, zone_id, project_id, dry).await?;
    if rep.imported + rep.updated > 0 && !dry {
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
            "<user_id> is missing in the log",
            "<user_id>7</user_id> is what I get",
            "<pasted_content>my notes</pasted_content>",
            "<system-reminder> shows up in my chat, why?",
            "<system-reminder>x</system-reminder><ide_selection>y</ide_selection>",
        ].map(|t| line(t)).join("\n");
        let chat = parse_claude_code(&said, "f").remove(0);
        let texts: Vec<&str> = chat.messages.iter().filter_map(|m| match &m.parts[0] { ContentPart::Text { text } => Some(text.as_str()), _ => None }).collect();
        assert_eq!(texts, ["<Button> doesn't render", "<my-button>x</my-button> is blank", "fix this", "<user_id> is missing in the log", "<user_id>7</user_id> is what I get",
            "<pasted_content>my notes</pasted_content>", "<system-reminder> shows up in my chat, why?"]);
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

    async fn db() -> SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&pool).await.unwrap();
        pool
    }

    /// Both kinds of export with `words` as its messages: "u:…" the user's, "a:…" the answers, an hour apart.
    fn exports(words: &[&str]) -> [Vec<ImpChat>; 2] {
        let day = 1_700_000_000i64;
        let role = |w: &str| w.starts_with("u:");
        let id = |w: &str| format!("id {w}");
        let mut map = json!({ "root": { "id": "root", "message": null, "parent": null } });
        let mut parent = "root".to_string();
        for (i, w) in words.iter().enumerate() {
            map[id(w)] = json!({ "id": id(w), "parent": parent, "message": { "id": id(w), "author": { "role": if role(w) { "user" } else { "assistant" } }, "create_time": day + 3600 * i as i64,
                "content": { "content_type": "text", "parts": [w] }, "metadata": {} } });
            parent = id(w);
        }
        let gpt = json!([{ "title": "T", "create_time": day, "update_time": day, "conversation_id": "conv", "current_node": parent, "mapping": map }]);
        let iso = |s: i64| chrono::DateTime::from_timestamp(s, 0).unwrap().to_rfc3339();
        let msgs: Vec<Value> = words
            .iter()
            .enumerate()
            .map(|(i, w)| json!({ "uuid": id(w), "sender": if role(w) { "human" } else { "assistant" }, "text": w, "content": [{ "type": "text", "text": w }], "created_at": iso(day + 3600 * i as i64) }))
            .collect();
        let claude = json!([{ "uuid": "conv", "name": "T", "created_at": iso(day), "updated_at": iso(day), "chat_messages": msgs }]);
        [parse_chatgpt(&gpt, &Images::default()), parse_claude_ai(&claude)]
    }

    async fn words(db: &SqlitePool) -> Vec<String> {
        let rows: Vec<String> = sqlx::query_scalar("SELECT content FROM messages ORDER BY created_at").fetch_all(db).await.unwrap();
        rows.iter().map(|c| serde_json::from_str::<Value>(c).unwrap()[0]["text"].as_str().unwrap().to_string()).collect()
    }

    async fn write(db: &SqlitePool, role: &str, word: &str) {
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) SELECT ?1, id, ?2, ?3, ?4 FROM chats")
            .bind(new_id()).bind(role).bind(json!([{ "type": "text", "text": word }]).to_string()).bind(now_ts() + 1000).execute(db).await.unwrap();
    }

    /// `legacy`: imported by an app that didn't keep the messages' ids.
    #[tokio::test]
    async fn a_newer_export_adds_its_new_messages_after_what_was_written_here() {
        for (kind, legacy) in [(0, false), (1, false), (0, true), (1, true)] {
            let db = db().await;
            let take = |w: &[&str]| exports(w)[kind].drain(..).collect::<Vec<_>>();
            import_parsed(&db, take(&["u:hi", "a:hello", "u:yes", "a:good", "a:gone"]), None, None, false).await.unwrap();
            if legacy {
                sqlx::query("DELETE FROM imported_messages").execute(&db).await.unwrap();
            }
            // Since then the user edited one, deleted one and went on here, with words the export has too.
            sqlx::raw_sql("UPDATE messages SET content = replace(content, 'a:hello', 'edited') WHERE content LIKE '%a:hello%'; DELETE FROM messages WHERE content LIKE '%a:good%'").execute(&db).await.unwrap();
            write(&db, "user", "u:thanks").await;
            write(&db, "assistant", "mine").await;
            let newer = ["u:hi", "a:hello", "u:yes", "a:good", "a:gone", "u:thanks", "a:welcome"];
            let dry = import_parsed(&db, take(&newer), None, None, true).await.unwrap();
            assert_eq!((dry.imported, dry.updated, dry.added, dry.skipped), (0, 1, 2, 0), "{kind} {legacy}");
            assert_eq!(words(&db).await.len(), 6);
            let done = import_parsed(&db, take(&newer), None, None, false).await.unwrap();
            assert_eq!((done.updated, done.added, done.chat_ids.len()), (1, 2, 1));
            let want = ["u:hi", "edited", "u:yes", "a:gone", "u:thanks", "mine", "u:thanks", "a:welcome"];
            assert_eq!(words(&db).await, want, "{kind} {legacy}");
            for w in [&newer[..], &newer[..5]] {
                let again = import_parsed(&db, take(w), None, None, false).await.unwrap();
                assert_eq!((again.imported, again.updated, again.added, again.skipped), (0, 0, 0, 1), "{kind} {legacy}");
            }
            assert_eq!(words(&db).await, want);
            // One the user deletes doesn't come back with the next.
            sqlx::query("DELETE FROM messages WHERE content LIKE '%a:welcome%'").execute(&db).await.unwrap();
            let next = [&newer[..], &["u:more"]].concat();
            assert_eq!(import_parsed(&db, take(&next), None, None, false).await.unwrap().added, 1);
            assert_eq!(words(&db).await.last().unwrap(), "u:more");
            assert!(!words(&db).await.contains(&"a:welcome".to_string()));
        }
    }

    /// Before the ids were kept: what the user deleted at the end, or had answered again, isn't taken for new.
    #[tokio::test]
    async fn what_was_deleted_or_answered_again_here_does_not_come_back() {
        for again in [false, true] {
            let db = db().await;
            let take = |w: &[&str]| exports(w)[0].drain(..).collect::<Vec<_>>();
            import_parsed(&db, take(&["u:hi", "a:hello", "u:yes", "a:good"]), None, None, false).await.unwrap();
            sqlx::query("DELETE FROM imported_messages").execute(&db).await.unwrap();
            let chat: String = sqlx::query_scalar("SELECT id FROM chats").fetch_one(&db).await.unwrap();
            if again {
                crate::commands::chats::remove_answer(&db, &chat, None).await.unwrap();
                write(&db, "assistant", "better").await;
            } else {
                let from: String = sqlx::query_scalar("SELECT id FROM messages WHERE content LIKE '%u:yes%'").fetch_one(&db).await.unwrap();
                crate::commands::chats::delete_from(&db, &chat, &from).await.unwrap();
            }
            let done = import_parsed(&db, take(&["u:hi", "a:hello", "u:yes", "a:good", "u:more"]), None, None, false).await.unwrap();
            assert_eq!(done.added, 1);
            assert_eq!(words(&db).await, if again { vec!["u:hi", "a:hello", "u:yes", "better", "u:more"] } else { vec!["u:hi", "a:hello", "u:more"] });
        }
    }

    /// A locked chat is left alone and said so; an agent's file adds nothing to a chat that is here.
    #[tokio::test]
    async fn a_locked_chat_takes_nothing_and_an_agent_writes_in_none() {
        let db = db().await;
        let take = |w: &[&str]| exports(w)[1].drain(..).collect::<Vec<_>>();
        import_parsed(&db, take(&["u:hi"]), None, None, false).await.unwrap();
        let by_agent = crate::chat_lock::as_agent(import_parsed(&db, take(&["u:hi", "a:planted"]), None, None, false)).await.unwrap();
        assert_eq!((by_agent.updated, by_agent.skipped), (0, 1));
        sqlx::query("UPDATE chats SET lock_kind = 'app'").execute(&db).await.unwrap();
        let shut = import_parsed(&db, take(&["u:hi", "a:hello"]), None, None, false).await.unwrap();
        assert_eq!((shut.updated, shut.skipped, shut.locked, shut.deleted), (0, 1, 1, 0));
        sqlx::query("UPDATE chats SET lock_kind = NULL, deleting_at = 5").execute(&db).await.unwrap();
        let gone = import_parsed(&db, take(&["u:hi", "a:hello"]), None, None, false).await.unwrap();
        assert_eq!((gone.updated, gone.skipped, gone.locked, gone.deleted), (0, 1, 0, 1), "deleted with Undo on offer is not locked");
        assert_eq!(words(&db).await, ["u:hi"]);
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

    /// Role, content and thinking of each message, in order.
    async fn rows(db: &SqlitePool) -> Vec<(String, String, Option<String>)> {
        sqlx::query_as("SELECT role, content, reasoning FROM messages ORDER BY created_at").fetch_all(db).await.unwrap()
    }

    #[tokio::test]
    async fn thinking_comes_along_from_every_export_that_has_it() {
        let node = |id: &str, parent: &str, role: &str, content: Value| json!({ "id": id, "parent": parent, "message": { "id": id, "author": { "role": role }, "create_time": 1700000000.0, "content": content, "metadata": {} } });
        let said = |t: &str| json!({ "content_type": "text", "parts": [t] });
        let gpt = json!([{ "title": "T", "conversation_id": "g", "current_node": "d", "mapping": {
            "a": node("a", "", "user", said("why?")),
            "b": node("b", "a", "assistant", json!({ "content_type": "thoughts", "thoughts": [{ "summary": "Weighing", "content": "First this." }, { "summary": "", "content": "Then that." }] })),
            "c": node("c", "b", "assistant", json!({ "content_type": "reasoning_recap", "content": "Thought for 4 seconds" })),
            "d": node("d", "c", "assistant", said("Because.")) } }]);
        let mut claude = claude();
        claude[0]["chat_messages"][1]["content"] = json!([{ "type": "thinking", "thinking": "Reading it." }, { "type": "text", "text": "Here you go." }]);
        let code = [json!({ "type": "user", "sessionId": "s", "message": { "content": "go" } }),
            json!({ "type": "assistant", "message": { "content": [{ "type": "thinking", "thinking": "Look first." }] } }),
            json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use", "id": "t", "name": "Read", "input": {} }] } }),
            json!({ "type": "user", "message": { "content": [{ "type": "tool_result", "tool_use_id": "t", "content": "x" }] } }),
            json!({ "type": "assistant", "message": { "content": [{ "type": "thinking", "thinking": "Now answer." }, { "type": "text", "text": "Done." }] } }),
            json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "Bye." }] } })].map(|l| l.to_string()).join("\n");
        let item = |p: Value| json!({ "type": "response_item", "payload": p }).to_string();
        let codex = [json!({ "type": "session_meta", "payload": { "id": "r" } }).to_string(),
            item(json!({ "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "go" }] })),
            item(json!({ "type": "reasoning", "summary": [{ "type": "summary_text", "text": "**Plan**" }], "encrypted_content": "zzz" })),
            item(json!({ "type": "message", "role": "assistant", "content": [{ "type": "output_text", "text": "Done." }] }))].join("\n");
        for (name, file, want) in [("conversations.json", gpt.to_string(), vec![None, Some("**Weighing**\n\nFirst this.\n\nThen that.")]), ("conversations.json", claude.to_string(), vec![None, Some("Reading it.")]),
            ("s.jsonl", code, vec![None, Some("Look first.\n\nNow answer."), None]), ("r.jsonl", codex, vec![None, Some("**Plan**")])] {
            let db = db().await;
            import_parsed(&db, parse_file(name, file.as_bytes()).unwrap(), None, None, false).await.unwrap();
            let got = rows(&db).await;
            assert_eq!(got.iter().map(|r| r.2.as_deref()).collect::<Vec<_>>(), want, "{got:?}");
        }
    }

    /// A picture ChatGPT made and what its code printed belong to the answer after them; a chat imported before they came over isn't added to.
    #[tokio::test]
    async fn chatgpts_own_pictures_and_code_come_with_the_answer() {
        let node = |id: &str, parent: &str, author: Value, to: &str, content: Value| json!({ "id": id, "parent": parent, "message": { "id": id, "author": author, "recipient": to, "create_time": 1700000000.0, "content": content, "metadata": {} } });
        let (user, me, tool) = (json!({ "role": "user" }), json!({ "role": "assistant" }), |n: &str| json!({ "role": "tool", "name": n }));
        let said = |t: &str| json!({ "content_type": "text", "parts": [t] });
        let pic = |id: &str| json!({ "content_type": "multimodal_text", "parts": [{ "content_type": "image_asset_pointer", "asset_pointer": format!("sediment://{id}") }] });
        let export = |last: &str| json!([{ "title": "T", "conversation_id": "g", "current_node": last, "mapping": {
            "a": node("a", "", user.clone(), "all", said("plot it")),
            "b": node("b", "a", me.clone(), "python", json!({ "content_type": "code", "language": "unknown", "text": "print(6*7)" })),
            "c": node("c", "b", tool("python"), "all", json!({ "content_type": "execution_output", "text": "42" })),
            "s": node("s", "c", tool("web.run"), "all", said("a page it read")),
            "d": node("d", "s", me.clone(), "all", said("It is 42.")),
            "e": node("e", "d", user.clone(), "all", said("draw a fox")),
            "f": node("f", "e", me.clone(), "dalle.text2im", json!({ "content_type": "text", "parts": ["{\"prompt\":\"fox\"}"] })),
            "g": node("g", "f", tool("dalle.text2im"), "all", pic("file_0000abcd1234")),
            "h": node("h", "g", user.clone(), "all", said("thanks")) } }]);
        let mut imgs = Images::default();
        imgs.0.insert("file_0000abcd1234-x.png".into(), vec![137, 80, 78, 71]);
        let db = db().await;
        import_parsed(&db, parse_chatgpt(&export("h"), &imgs), None, None, false).await.unwrap();
        let got = rows(&db).await;
        assert_eq!(got.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["user", "assistant", "user", "assistant", "user"], "{got:?}");
        assert!(got[1].1.contains("print(6*7)") && got[1].1.contains("42") && got[1].1.contains("It is 42.") && !got[1].1.contains("a page it read"), "{}", got[1].1);
        assert!(got[3].1.contains("data:image/png;base64,") && !got[3].1.contains("prompt"), "{}", got[3].1);
        // Imported by an app that left them out: its messages' ids are the same, so nothing is put at the end of the chat.
        sqlx::query("DELETE FROM imported_messages WHERE external_id = 'g'").execute(&db).await.unwrap();
        let again = import_parsed(&db, parse_chatgpt(&export("h"), &imgs), None, None, false).await.unwrap();
        assert_eq!((again.added, again.skipped), (0, 1));
    }

    #[tokio::test]
    async fn an_imported_chat_is_in_the_markdown_mirror_at_once() {
        let (db, dir) = (db().await, tempfile::tempdir().unwrap());
        sqlx::query("INSERT OR REPLACE INTO settings (key, value) VALUES ('app_settings', ?1)").bind(json!({ "markdownMirrorEnabled": true, "markdownMirrorDir": dir.path() }).to_string()).execute(&db).await.unwrap();
        import_parsed(&db, parse_claude_ai(&claude()), None, None, false).await.unwrap();
        let files: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "md")).collect();
        assert_eq!(files.len(), 1);
        assert!(std::fs::read_to_string(files[0].path()).unwrap().contains("Here you go."));
    }

    #[test]
    fn a_file_over_the_limit_is_refused_by_its_size_alone() {
        assert!(check_size("a.zip", MAX_EXPORT).is_ok());
        assert!(check_size("a.zip", MAX_EXPORT + 1).unwrap_err().to_string().contains("1536 MB"));
    }

    #[test]
    fn a_code_block_holds_code_with_code_blocks_in_it() {
        assert_eq!(fenced("python", "x = 1\n"), "```python\nx = 1\n```");
        assert_eq!(fenced("", "```\nhi\n```"), "````\n```\nhi\n```\n````");
    }
}
