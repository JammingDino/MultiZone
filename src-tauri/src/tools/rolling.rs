//! Rolling context (0.18) — a conversation kept under a fixed size by
//! forgetting its oldest part, except what the model marked important.
//!
//! Compaction condenses a chat once it is nearly full. A rolling chat never
//! gets there: past its limit, the history builder moves a cutoff forward and
//! everything before it drops out of the request. The cutoff jumps to 70% of
//! the limit rather than creeping one message at a time, so the request prefix
//! — and the provider's cache of it — holds still for a while between moves.
//!
//! What survives is what the model chose to keep. `mark_important` writes a
//! note (and can pin the last tool result itself); every note is shown at the
//! top of the kept history, whatever has been forgotten. The standing prompt
//! for a rolling chat is mostly about using that well — above all, not
//! re-reading and re-testing work a note already records as done, which is
//! the loop a forgetting agent otherwise falls into.
//!
//! Like compaction, nothing is deleted: the messages stay in the database and
//! on screen. The latest user message is never forgotten — in a long agentic
//! turn it is the task.

use crate::db::models::Message;
use crate::error::AppResult;
use crate::llm::tokens::Chars;
use crate::llm::types::{ChatMessage, ContentPart, MessageContent, Tool, ToolFunction};
use serde_json::{json, Value};
use sqlx::SqlitePool;

pub fn definitions() -> Vec<Tool> {
    vec![
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "mark_important".into(),
                description: "Keep something through rolling context. Your oldest messages are \
                              forgotten as the conversation grows; notes made here are always \
                              shown to you. Use it for decisions, findings, and work you have \
                              finished and verified."
                    .into(),
                parameters: json!({
                    "type": "object",
                    "properties": {
                        "note": {
                            "type": "string",
                            "description": "One specific fact, e.g. \"Verified: login flow works, tests in auth.test.ts pass\"."
                        },
                        "keep_last_result": {
                            "type": "boolean",
                            "description": "Also keep the full text of your most recent tool result with the note."
                        }
                    },
                    "required": ["note"]
                }),
            },
        },
        Tool {
            tool_type: "function".into(),
            function: ToolFunction {
                name: "forget_important".into(),
                description: "Remove a note you marked important once it is no longer true."
                    .into(),
                parameters: json!({
                    "type": "object",
                    "properties": { "id": { "type": "string", "description": "The note's id, as shown beside it." } },
                    "required": ["id"]
                }),
            },
        },
    ]
}

/// The standing instructions for a rolling chat.
pub const INSTRUCTIONS: &str = "# Rolling context\n\
This conversation is kept under a fixed size. As it grows, its oldest messages — including old \
tool results — are forgotten automatically, and you will not see them again. Work with that:\n\
- When you establish something you will need later, call `mark_important` with a short, \
specific note: a decision and its reason, what a file is for, a command that works, that a \
feature is implemented and verified. Use `keep_last_result` when the exact output matters.\n\
- Notes you marked important are always shown to you. Treat them as done and true. Do not \
re-read files, re-run tests or re-verify work a note records as complete unless something has \
changed since — exploring, then testing, then forgetting and exploring again is how a rolling \
context goes in circles.\n\
- Before exploring or testing, check your notes first.\n\
- Remove a note with `forget_important` once it stops being true.";

/// This chat's limit in tokens, or 0 when rolling is off: the chat's own value
/// when it has one, otherwise the `rollingContextTokens` default.
pub async fn limit(db: &SqlitePool, chat_id: &str) -> i64 {
    let own: Option<Option<i64>> =
        sqlx::query_scalar("SELECT rolling_context_tokens FROM chats WHERE id = ?1")
            .bind(chat_id)
            .fetch_optional(db)
            .await
            .ok()
            .flatten();
    if let Some(n) = own.flatten() {
        return n.max(0);
    }
    let raw: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
            .fetch_optional(db)
            .await
            .ok()
            .flatten();
    raw.and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("rollingContextTokens").and_then(Value::as_i64))
        .unwrap_or(0)
        .max(0)
}

#[derive(Debug, Clone, serde::Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Pin {
    pub id: String,
    pub note: String,
    pub message_id: Option<String>,
    pub created_at: i64,
}

pub async fn pins(db: &SqlitePool, chat_id: &str) -> Vec<Pin> {
    sqlx::query_as(
        "SELECT id, note, message_id, created_at FROM context_pins
          WHERE chat_id = ?1 ORDER BY created_at ASC",
    )
    .bind(chat_id)
    .fetch_all(db)
    .await
    .unwrap_or_default()
}

/// The short form of a pin id the model is shown and may answer with.
fn short(id: &str) -> &str {
    &id[..id.len().min(8)]
}

pub async fn mark(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let note: String = args
        .get("note")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .chars()
        .take(1_000)
        .collect();
    if note.is_empty() {
        return Ok(json!({ "error": "Write the note: one specific fact worth keeping." }).to_string());
    }
    // The newest result on disk is the previous call's: this call's own result
    // is written after it returns.
    let message_id: Option<String> = if args.get("keep_last_result").and_then(Value::as_bool) == Some(true) {
        sqlx::query_scalar(
            "SELECT id FROM messages WHERE chat_id = ?1 AND zone_id IS NULL AND role = 'tool'
              ORDER BY created_at DESC LIMIT 1",
        )
        .bind(chat_id)
        .fetch_optional(db)
        .await?
    } else {
        None
    };
    let id = crate::commands::new_id();
    sqlx::query(
        "INSERT INTO context_pins (id, chat_id, note, message_id, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
    )
    .bind(&id)
    .bind(chat_id)
    .bind(&note)
    .bind(&message_id)
    .bind(crate::commands::now_ts())
    .execute(db)
    .await?;
    Ok(json!({ "ok": true, "id": short(&id), "kept_result": message_id.is_some() }).to_string())
}

pub async fn forget(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let id = args.get("id").and_then(Value::as_str).unwrap_or("").trim();
    if id.is_empty() {
        return Ok(json!({ "error": "Give the id shown beside the note." }).to_string());
    }
    let n = delete(db, chat_id, id).await?;
    Ok(if n > 0 {
        json!({ "ok": true })
    } else {
        json!({ "error": format!("No note with id {id} in this chat.") })
    }
    .to_string())
}

/// Delete a pin by its full id or the short form. Returns rows removed.
pub async fn delete(db: &SqlitePool, chat_id: &str, id: &str) -> AppResult<u64> {
    // An empty prefix would match every pin, and unescaped SQL LIKE wildcards (`%`, `_`) would too.
    if id.is_empty() {
        return Ok(0);
    }
    let escaped = id.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    let r = sqlx::query(
        "DELETE FROM context_pins WHERE chat_id = ?1 AND (id = ?2 OR id LIKE ?3 || '%' ESCAPE '\\')",
    )
    .bind(chat_id)
    .bind(id)
    .bind(&escaped)
    .execute(db)
    .await?;
    Ok(r.rows_affected())
}

/// Where the cutoff has to move so the rows after it fit, or `None` when they
/// already do. Pure, so the arithmetic is testable without a database.
///
/// Cuts only at a unit boundary — never between a call and its results — and
/// aims for 70% of the limit so it does not move again on the next step. The
/// latest user message is exempt (it is kept wherever the cut lands) and so
/// does not count toward what a cut removes. The final row is never cut: it is
/// the work in progress, however large.
pub fn advance(rows: &[Message], through: Option<i64>, limit: i64, cpt: f64) -> Option<i64> {
    let kept: Vec<&Message> = rows.iter().filter(|m| through.map_or(true, |t| m.created_at > t)).collect();
    let w = |m: &Message| crate::tools::smart_compact::weight(std::slice::from_ref(m), cpt);
    let total: i64 = kept.iter().map(|m| w(m)).sum();
    if total <= limit {
        return None;
    }
    let task = rows.iter().rposition(|m| m.role == "user").map(|i| rows[i].id.as_str());
    let target = limit * 7 / 10;
    let mut removed = 0i64;
    let mut best = None;
    for i in 0..kept.len().saturating_sub(1) {
        if Some(kept[i].id.as_str()) != task {
            removed += w(kept[i]);
        }
        if kept[i + 1].role == "tool" {
            continue;
        }
        best = Some(kept[i].created_at);
        if total - removed <= target {
            break;
        }
    }
    best
}

pub async fn stored_through(db: &SqlitePool, chat_id: &str) -> Option<i64> {
    sqlx::query_scalar::<_, Option<i64>>("SELECT rolling_through FROM chats WHERE id = ?1")
        .bind(chat_id)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .flatten()
}

/// Take the forgotten rows out of `rows` and return them: everything at or
/// before `through` except the latest user message.
pub fn split(rows: &mut Vec<Message>, through: Option<i64>) -> Vec<Message> {
    let Some(t) = through else { return Vec::new() };
    let task = rows.iter().rposition(|m| m.role == "user").map(|i| rows[i].id.clone());
    let (forgotten, kept): (Vec<Message>, Vec<Message>) = std::mem::take(rows)
        .into_iter()
        .partition(|m| m.created_at <= t && Some(&m.id) != task.as_ref());
    *rows = kept;
    forgotten
}

fn text_of(content_json: &str) -> String {
    let parts: Vec<ContentPart> = serde_json::from_str(content_json).unwrap_or_default();
    parts
        .into_iter()
        .filter_map(|p| match p {
            ContentPart::Text { text } | ContentPart::HiddenText { text } => Some(text),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The characters a token of `model` is counted as: what its provider's own counts have shown, for a script or code that
/// packs more tokens into the same text. Never more than the default, so a limit never lets more through than it did.
pub async fn rate(db: &SqlitePool, model: &str) -> f64 {
    crate::llm::tokens::chars_per_token(db, model).await.min(crate::llm::tokens::DEFAULT_CHARS_PER_TOKEN)
}

/// Apply the chat's rolling limit to `rows` (the primary conversation, already
/// past any summary and smart-compacted), moving and saving the cutoff when
/// they have outgrown it. Returns the block to put in front of what is left:
/// how much was forgotten, and the notes marked important. `None` when rolling
/// is off, or when nothing is forgotten and nothing is marked.
pub async fn apply(db: &SqlitePool, chat_id: &str, model: &str, rows: &mut Vec<Message>) -> Option<String> {
    let limit = limit(db, chat_id).await;
    if limit <= 0 {
        return None;
    }
    let cpt = rate(db, model).await;
    let mut through = stored_through(db, chat_id).await;
    if let Some(next) = advance(rows, through, limit, cpt) {
        through = Some(next);
        let _ = sqlx::query("UPDATE chats SET rolling_through = ?1 WHERE id = ?2")
            .bind(next)
            .bind(chat_id)
            .execute(db)
            .await;
    }

    let forgotten = split(rows, through);

    let pins = pins(db, chat_id).await;
    if forgotten.is_empty() && pins.is_empty() {
        return None;
    }
    let mut block = format!(
        "# Rolling context\nThis conversation is kept under about {limit} tokens."
    );
    if !forgotten.is_empty() {
        block.push_str(&format!(
            " {} earlier messages have been forgotten and are no longer visible to you (the user \
             can still see them).",
            forgotten.len()
        ));
    }
    if pins.is_empty() {
        block.push_str("\n\nNothing is marked important yet.");
    } else {
        block.push_str(
            "\n\n## Marked important\nYour own notes, kept whatever is forgotten. Treat them as \
             established — do not redo or re-verify what they record as done.\n",
        );
        for p in &pins {
            block.push_str(&format!("- [{}] {}\n", short(&p.id), p.note));
            // A pinned result that has been forgotten comes back as text: the
            // call it answered is gone, and a bare tool message would be
            // rejected by every provider.
            if let Some(m) = p.message_id.as_ref().and_then(|id| forgotten.iter().find(|m| &m.id == id)) {
                let text: String = text_of(&m.content).chars().take(4_000).collect();
                block.push_str(&format!("  Kept result:\n  ```\n{text}\n  ```\n"));
            }
        }
    }
    Some(block)
}

/// What a request may take of `window`: the answer needs room too.
fn room(window: i64) -> i64 {
    window - (window / 4).min(crate::tools::compact::RESERVE_TOKENS / 2)
}

/// The step a cut moves on by, and how much must be free before what is out comes back: between the two a cut stays where it is.
fn step(window: i64) -> i64 {
    (room(window) * 3 / 10).max(1)
}

/// Whether a request of `input` tokens is big enough for a cut made before to matter to it.
pub fn nearly_full(input: i64, window: i64) -> bool {
    input > room(window) - step(window) / 2
}

/// What was left out of the chat's last request with a cut, from its event.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LeftOut {
    pub count: usize,
    /// How many were out when the user was last told.
    pub told: usize,
    pub window: i64,
    pub model: String,
}

impl LeftOut {
    /// As it stands for `lane`; none after the chat was summed up or trimmed, or for another model or window.
    pub async fn of(db: &SqlitePool, chat_id: &str, lane: Option<&str>, model: &str, window: i64) -> Self {
        let detail: Option<Option<String>> = sqlx::query_scalar(
            "SELECT detail FROM session_events WHERE chat_id = ?1 AND kind = 'compacted' AND zone_id IS ?2 ORDER BY created_at DESC, rowid DESC LIMIT 1",
        )
        .bind(chat_id)
        .bind(lane)
        .fetch_optional(db)
        .await
        .unwrap_or_default();
        let last = detail.flatten().and_then(|d| serde_json::from_str::<Self>(&d).ok()).filter(|l| l.model == model && l.window == window);
        last.unwrap_or_else(|| Self { model: model.into(), window, ..Self::default() })
    }

    /// Is this worth telling: it starts, or twice as many went as when it was last told, and at least 20 more? `Some(true)`
    /// for the start.
    pub fn news(&mut self) -> Option<bool> {
        let first = self.told == 0;
        if self.count == 0 || !first && self.count < (2 * self.told).max(self.told + 20) {
            return None;
        }
        self.told = self.count;
        Some(first)
    }
}

pub fn outgrown(input: i64, window: i64) -> bool {
    input > room(window)
}

/// Take the oldest messages out of a request of `input` tokens that has outgrown `window`, for a server that would leave
/// them out itself, the question with them, and say nothing. It goes in steps of 30% of the room, so the same messages stay
/// out while the chat grows by that much: a server reads again all that follows a change. What is kept: the system prompt,
/// the app's notes, the latest question and the newest step. Returns how many went.
pub fn make_room(msgs: &mut Vec<ChatMessage>, input: i64, window: i64, cpt: f64) -> usize {
    if !outgrown(input, window) {
        return 0;
    }
    let step = step(window);
    let (gone, _) = oldest(msgs, (input - room(window) + step - 1) / step * step, 0, cpt);
    leave_out(msgs, gone)
}

/// The `count` messages left out of the chat's last request are left out of this one too, so that the server has the rest
/// as it was, whatever the model's rate has become since. [`make_room`] moves on from there once that no longer fits.
/// Nothing goes when all of it fits again, or when far less would stay than has room (messages were deleted).
pub fn hold_cut(msgs: &mut Vec<ChatMessage>, input: i64, window: i64, cpt: f64, count: usize) -> usize {
    if count == 0 || !nearly_full(input, window) {
        return 0;
    }
    let (gone, weight) = oldest(msgs, 0, count, cpt);
    if input - weight < room(window) - 2 * step(window) {
        return 0;
    }
    leave_out(msgs, gone)
}

/// The oldest messages, of `over` tokens or more and `count` or more, and what they weigh.
fn oldest(msgs: &[ChatMessage], mut over: i64, count: usize, cpt: f64) -> (Vec<bool>, i64) {
    let ours = |m: &ChatMessage| m.role != "system" && !crate::llm::cli::is_note(m);
    let question = msgs.iter().rposition(|m| m.role == "user" && ours(m));
    let last = msgs.iter().rposition(ours).unwrap_or(0);
    let (mut gone, mut out, mut weight, mut i) = (vec![false; msgs.len()], 0, 0, 0);
    while i < msgs.len() {
        // A call goes with its results.
        let end = i + 1 + msgs[i + 1..].iter().take_while(|m| m.role == "tool").count();
        if end > last {
            break;
        }
        // Not from an answer on: some models want a question first.
        let half = msgs[i].role == "assistant" && question.is_some_and(|q| i < q) && out > 0;
        if over <= 0 && out >= count && !half {
            break;
        }
        if ours(&msgs[i]) && Some(i) != question {
            let w = conversation_weight(&msgs[i..end], cpt);
            (over, weight, out) = (over - w, weight + w, out + end - i);
            gone[i..end].fill(true);
        }
        i = end;
    }
    (gone, weight)
}

fn leave_out(msgs: &mut Vec<ChatMessage>, gone: Vec<bool>) -> usize {
    let left_out = gone.iter().filter(|g| **g).count();
    if left_out > 0 {
        let at = gone.iter().position(|g| *g).unwrap_or(0);
        let mut gone = gone.into_iter();
        msgs.retain(|_| !gone.next().unwrap_or(false));
        let note = ChatMessage { role: "user".into(), content: Some(MessageContent::Text(LEFT_OUT.into())), tool_calls: None, tool_call_id: None, name: None, reasoning_content: None };
        crate::llm::cli::mark_note(&note);
        if !is_cut(msgs) {
            msgs.insert(at, note);
        }
    }
    left_out
}
/// Whether older messages are left out of these already.
pub fn is_cut(msgs: &[ChatMessage]) -> bool {
    msgs.iter().any(|m| matches!(&m.content, Some(MessageContent::Text(t)) if t == LEFT_OUT))
}
const LEFT_OUT: &str = "[Older messages of this chat are left out here: there is no room for them. The user can still see them.]";

/// Rough size of a request's conversation, as [`advance`] counts it. The system prompt is not the conversation.
pub fn conversation_weight(msgs: &[ChatMessage], cpt: f64) -> i64 {
    let mut chars = Chars::default();
    let mut images = 0i64;
    for m in msgs.iter().filter(|m| m.role != "system") {
        match &m.content {
            Some(MessageContent::Text(t)) => chars += Chars::of(t),
            Some(MessageContent::Parts(parts)) => {
                for p in parts {
                    match p {
                        ContentPart::Text { text } | ContentPart::HiddenText { text } => chars += Chars::of(text),
                        _ => images += 1,
                    }
                }
            }
            None => {}
        }
        for tc in m.tool_calls.iter().flatten() {
            chars += Chars::of(&tc.function.name);
            chars += Chars::of(&tc.function.arguments);
        }
    }
    chars.tokens(cpt) + images * crate::llm::tokens::IMAGE_TOKENS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: &str, role: &str, chars: usize, at: i64) -> Message {
        Message {
            id: id.into(),
            chat_id: "c".into(),
            role: role.into(),
            content: json!([{ "type": "text", "text": "x".repeat(chars) }]).to_string(),
            tool_calls: None,
            tool_call_id: None,
            reasoning: None,
            zone_id: None,
            active_zone_id: None,
            edited: false,
            consult_id: None,
            agents_asked: false,
            author: None,
            author_id: None,
            author_icon: None,
            recalled_memories: None,
            created_at: at,
        }
    }

    // T327: Ollama leaves out the oldest itself, the question with them, and keeps only the last message.
    #[test]
    fn a_small_window_keeps_the_question_and_the_newest_step() {
        let call = |id: &str| crate::llm::types::ToolCall { id: id.into(), call_type: "function".into(), function: crate::llm::types::FunctionCall { name: "read".into(), arguments: "{}".into() }, replay: None };
        let m = |role: &str, name: &str, chars: usize, id: Option<&str>| ChatMessage {
            role: role.into(),
            content: Some(MessageContent::Text(format!("{name} {}", "x".repeat(chars)))),
            tool_calls: id.filter(|_| role == "assistant").map(|i| vec![call(i)]),
            tool_call_id: id.filter(|_| role == "tool").map(String::from),
            name: None,
            reasoning_content: None,
        };
        let chat = || {
            vec![
                m("system", "S", 400, None),
                m("user", "old", 4_000, None),
                m("assistant", "reply", 4_000, None),
                m("user", "QUESTION", 40, None),
                m("assistant", "one", 10, Some("1")),
                m("tool", "r1", 6_000, Some("1")),
                m("assistant", "two", 10, Some("2")),
                m("tool", "r2", 4_000, Some("2")),
            ]
        };
        let names = |v: &[ChatMessage]| v.iter().map(|m| match &m.content { Some(MessageContent::Text(t)) => t.split(' ').next().unwrap().to_string(), _ => String::new() }).collect::<Vec<_>>();
        let size = |v: &[ChatMessage]| conversation_weight(v, 4.0);
        let mut v = chat();
        assert_eq!(make_room(&mut v, size(&chat()), 8_192, 4.0), 0);
        assert_eq!(v.len(), 8, "it fits");
        assert_eq!(make_room(&mut v, size(&chat()), 4_096, 4.0), 2);
        assert_eq!(names(&v), ["S", "[Older", "QUESTION", "one", "r1", "two", "r2"], "no more than it takes");
        assert!(size(&v) < 3_072);
        // Too big whatever goes: the question and the newest step stay.
        let mut v = chat();
        make_room(&mut v, size(&chat()), 500, 4.0);
        assert_eq!(names(&v), ["S", "[Older", "QUESTION", "two", "r2"]);
        let before = v.len();
        assert_eq!((make_room(&mut v, 9_000, 500, 4.0), v.len()), (0, before), "one note, and nothing more to take");
    }

    #[test]
    fn nothing_moves_under_the_limit() {
        let rows = vec![msg("u", "user", 400, 1), msg("a", "assistant", 400, 2)];
        assert_eq!(advance(&rows, None, 1_000, 4.0), None);
    }

    #[test]
    fn the_cut_aims_below_the_limit_and_never_splits_a_call_from_its_result() {
        // 100 tokens each; limit 500 → target 350.
        let rows = vec![
            msg("u", "user", 400, 1),
            msg("a1", "assistant", 400, 2),
            msg("t1", "tool", 400, 3),
            msg("a2", "assistant", 400, 4),
            msg("t2", "tool", 400, 5),
            msg("a3", "assistant", 400, 6),
            msg("t3", "tool", 400, 7),
            msg("a4", "assistant", 400, 8),
        ];
        let cut = advance(&rows, None, 500, 4.0).unwrap();
        // The user message is exempt, so removing a1..t2 leaves u + a3 t3 a4 = 400,
        // then a3/t3 go too: u + a4 = 200 ≤ 350. The cut lands after t3, not
        // between a call and its result.
        assert_eq!(cut, 7);
        assert!(rows.iter().find(|m| m.created_at == cut + 1).unwrap().role != "tool");
    }

    /// The whole pass against a real database: the cutoff is saved, the task
    /// survives it, and a pinned result that was forgotten comes back as text.
    #[tokio::test]
    async fn apply_forgets_keeps_the_task_and_restores_pinned_results() {
        let db = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        sqlx::query(
            "INSERT INTO chats (id, title, created_at, updated_at, rolling_context_tokens)
             VALUES ('c','t',0,0,500)",
        )
        .execute(&db)
        .await
        .unwrap();
        let mut rows: Vec<Message> = vec![msg("u", "user", 40, 1)];
        rows.extend((2..10).map(|i| msg(&format!("m{i}"), "assistant", 400, i)));
        rows[3].content = json!([{ "type": "text", "text": "THE-PINNED-OUTPUT" }]).to_string();
        sqlx::query("INSERT INTO context_pins (id, chat_id, note, message_id, created_at) VALUES ('p1','c','tests pass','m4',0)")
            .execute(&db)
            .await
            .unwrap();

        let text = apply(&db, "c", "m", &mut rows).await.expect("a notice block");
        assert!(text.contains("tests pass") && text.contains("THE-PINNED-OUTPUT"), "{text}");
        assert!(text.contains("earlier messages have been forgotten"));
        assert_eq!(rows[0].id, "u", "the task is never forgotten");
        assert!(rows.len() < 9);
        assert!(stored_through(&db, "c").await.is_some(), "the cutoff is saved");
    }

    /// T446: at a fixed four characters a token, a chat in a script that packs more in ran well past its limit.
    #[tokio::test]
    async fn a_denser_script_is_forgotten_by_its_own_count() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at, rolling_context_tokens) VALUES ('c','t',0,0,1000)").execute(&db).await.unwrap();
        for (model, chars, tokens) in [("dense", 15_000, 10_000), ("loose", 60_000, 10_000)] {
            sqlx::query("INSERT INTO model_token_calibration (model, payload_chars, prompt_tokens, updated_at) VALUES (?1, ?2, ?3, 0)")
                .bind(model).bind(chars).bind(tokens).execute(&db).await.unwrap();
        }
        // 2,000 characters: 500 tokens at four each, about 1,400 at the 1.5 measured.
        let chat = || (0..5).map(|i| msg(&format!("m{i}"), if i == 0 { "user" } else { "assistant" }, 400, i)).collect::<Vec<_>>();
        for model in ["unseen", "loose"] {
            let mut rows = chat();
            assert!(apply(&db, "c", model, &mut rows).await.is_none(), "{model}");
            assert_eq!(rows.len(), 5);
        }
        let mut rows = chat();
        assert!(apply(&db, "c", "dense", &mut rows).await.is_some());
        assert!(rows.len() < 5 && rows[0].id == "m0", "the oldest went, the question stays");
    }

    /// T464: cut anew to 70% of the room every turn, the cut moved with every message, and the user's own server had to read
    /// all that was left again each time instead of only what was new.
    #[test]
    fn a_full_window_is_cut_in_steps_so_a_server_need_not_read_it_all_again() {
        let word = |role: &str, i: usize| ChatMessage { role: role.into(), content: Some(MessageContent::Text(format!("{i:04}{}", "x".repeat(396)))), tool_calls: None, tool_call_id: None, name: None, reasoning_content: None };
        let first = |v: &[ChatMessage]| match &v[1].content { Some(MessageContent::Text(t)) => t[..4].to_string(), _ => String::new() };
        let mut starts: Vec<String> = vec![];
        for turns in 40..70 {
            let mut v: Vec<ChatMessage> = (0..turns).flat_map(|i| [word("user", i), word("assistant", i)]).chain([word("user", turns)]).collect();
            let size = conversation_weight(&v, 4.0);
            assert!(make_room(&mut v, size, 8_192, 4.0) > 0);
            assert!(!outgrown(conversation_weight(&v, 4.0), 8_192), "it fits after {turns} turns");
            starts.push(first(&v));
        }
        starts.dedup();
        assert!(starts.len() <= 5, "30 turns of 200 tokens, the cut moved {} times", starts.len() - 1);
    }

    /// T467: the rate is learned with every answer, and the cut went back and forth with it, each time for the server to read
    /// all of the chat again.
    #[test]
    fn a_cut_stays_where_it_is_while_the_learned_rate_wobbles() {
        let word = |role: &str, i: usize| ChatMessage { role: role.into(), content: Some(MessageContent::Text(format!("{i:04}{}", "x".repeat(396)))), tool_calls: None, tool_call_id: None, name: None, reasoning_content: None };
        let chat = |turns: usize| (0..turns).flat_map(|i| [word("user", i), word("assistant", i)]).chain([word("user", turns)]).collect::<Vec<_>>();
        let (mut out, mut moves, mut told, mut most) = (LeftOut::default(), 0, 0, 0);
        for turns in 28..128 {
            let cpt = [4.0, 3.7, 3.9, 3.6][turns % 4];
            let mut v = chat(turns);
            let whole = conversation_weight(&v, cpt);
            let held = hold_cut(&mut v, whole, 8_192, cpt, out.count);
            assert!(held == out.count, "{turns}: {held} of {}", out.count);
            let size = conversation_weight(&v, cpt);
            let more = make_room(&mut v, size, 8_192, cpt);
            assert!(!outgrown(conversation_weight(&v, cpt), 8_192), "it fits after {turns} turns");
            assert_eq!(v.iter().filter(|m| is_cut(std::slice::from_ref(m))).count(), usize::from(held + more > 0));
            out.count += more;
            moves += usize::from(more > 0);
            told += usize::from(out.news().is_some());
            most = most.max(size);
        }
        assert!((8..=16).contains(&moves), "100 turns of 200 tokens, the cut moved {moves} times");
        assert!((2..=5).contains(&told), "told {told} times");
        // Most of the chat deleted since, or all of it fitting again: nothing stays out for nothing.
        for (turns, window) in [(31, 8_192), (127, 32_768)] {
            let mut v = chat(turns);
            let whole = conversation_weight(&v, 4.0);
            assert!(hold_cut(&mut v, whole, window, 4.0, out.count) == 0 && !is_cut(&v), "{turns}");
        }
    }

    /// A server with hardly any room leaves two more out every turn: the user hears of it a few times, not all the time.
    #[test]
    fn many_turns_are_told_a_few_times() {
        let mut out = LeftOut::default();
        let told: Vec<usize> = (1..=100).filter(|_| { out.count += 2; out.news().is_some() }).collect();
        assert_eq!(told, [1, 11, 22, 44, 88]);
    }

    /// The cut is read back for the next turn, each lane its own, until the chat is summed up.
    #[tokio::test]
    async fn what_was_left_out_is_known_to_the_next_turn() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c','t',0,0)").execute(&db).await.unwrap();
        let out = LeftOut { count: 12, told: 12, window: 4096, model: "m".into() };
        crate::events::record(&db, "c", None, None, "compacted", "Older messages left out: 12", serde_json::to_value(&out).ok()).await;
        assert_eq!(LeftOut::of(&db, "c", None, "m", 4096).await, out);
        for (lane, model, window) in [(Some("z"), "m", 4096), (None, "other", 4096), (None, "m", 8192)] {
            assert_eq!(LeftOut::of(&db, "c", lane, model, window).await.count, 0);
        }
        crate::events::record(&db, "c", None, None, "compacted", "Summed up", Some(json!({ "contextTokens": 1, "window": 4096 }))).await;
        assert_eq!(LeftOut::of(&db, "c", None, "m", 4096).await.count, 0);
    }

    /// T459: a model's rate is mostly learned from English instructions, so a chat in Japanese ran to twice its limit.
    #[test]
    fn japanese_counts_for_what_it_is_whatever_the_model_learned_on_english() {
        let rows: Vec<Message> = (0..10).map(|i| Message { content: json!([{ "type": "text", "text": "会議".repeat(100) }]).to_string(), ..msg(&format!("m{i}"), "assistant", 0, i) }).collect();
        for cpt in [1.5, 4.0] {
            assert_eq!(advance(&rows, None, 2_100, cpt), None, "about 200 tokens each");
            assert_eq!(advance(&rows, None, 1_000, cpt), Some(6), "700 are left");
        }
        let sent = ChatMessage { role: "user".into(), content: Some(MessageContent::Text("会議".repeat(100))), tool_calls: None, tool_call_id: None, name: None, reasoning_content: None };
        assert_eq!(conversation_weight(&[sent], 4.0), 200, "the same between two steps");
    }

    /// T462: a chat in Japanese is trimmed when it doesn't fit, to what a chat in English of as many tokens keeps, and then fits.
    #[test]
    fn a_small_window_keeps_as_much_of_a_japanese_chat_and_it_fits() {
        // A token a character, or 200 tokens a message in both.
        let chat = |text: &str| -> Vec<ChatMessage> {
            (0..60).map(|i| ChatMessage { role: if i % 2 == 0 { "user" } else { "assistant" }.into(), content: Some(MessageContent::Text(text.into())), tool_calls: None, tool_call_id: None, name: None, reasoning_content: None }).collect()
        };
        let req = |messages| crate::llm::types::ChatRequest { model: "m".into(), messages, temperature: None, max_tokens: None, top_p: None, tools: None, tool_choice: None, reasoning_effort: None, chat_template_kwargs: None, thinking_extra: Default::default(), thinking_ask: None, stream_options: None, stream: true };
        let kept = |text: String, window: i64| {
            let mut v = chat(&text);
            let size = crate::llm::tokens::measure_request(&req(v.clone()), 4.0).input_tokens;
            make_room(&mut v, size, window, 4.0);
            v.iter().filter(|m| matches!(&m.content, Some(MessageContent::Text(t)) if *t == text)).count()
        };
        for window in [8_192, 10_000, 14_000, 32_768] {
            let (japanese, english) = (kept("会議".repeat(100), window), kept("x".repeat(800), window));
            assert_eq!(japanese, english, "of 60, in {window}");
            assert!(japanese as i64 * 200 <= window, "{japanese} messages don't fit in {window}");
        }
    }

    #[test]
    fn a_later_cut_starts_from_the_existing_one() {
        let rows: Vec<Message> = (0..10).map(|i| msg(&format!("m{i}"), "assistant", 400, i)).collect();
        assert_eq!(advance(&rows, Some(6), 1_000, 4.0), None, "only 3 rows left, 300 tokens");
        let cut = advance(&rows, Some(2), 500, 4.0).unwrap();
        assert!(cut > 2);
    }

    #[tokio::test]
    async fn delete_escapes_like_wildcards() {
        let db = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c','t',0,0)")
            .execute(&db)
            .await
            .unwrap();
        sqlx::query("INSERT INTO context_pins (id, chat_id, note, created_at) VALUES ('abcd1234-rest','c','keep me',0)")
            .execute(&db)
            .await
            .unwrap();
        assert_eq!(delete(&db, "c", "%").await.unwrap(), 0);
        assert_eq!(delete(&db, "c", "_").await.unwrap(), 0);
        assert_eq!(pins(&db, "c").await.len(), 1);
        assert_eq!(delete(&db, "c", "abcd1234").await.unwrap(), 1);
        assert!(pins(&db, "c").await.is_empty());
    }
}
