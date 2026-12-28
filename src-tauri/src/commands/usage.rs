//! Context accounting across a whole sub-agent session (0.9.12).
//!
//! Two things were invisible to the header's context meter, and both of them
//! matter more than what it did show:
//!
//! * **The baseline.** The meter counted the visible conversation. A request
//!   also carries the zone's system prompt, the skills catalog, injected
//!   memories, project and tag context, and every enabled tool's JSON schema —
//!   and the schemas are typically the largest item of the lot. All of it is
//!   re-sent on *every step* of every turn, so a chat reporting a few hundred
//!   tokens could never send a request under fifteen thousand.
//! * **The rest of the team.** A leader that fanned six specialists out over a
//!   codebase might be carrying 20k itself while the session carries a million,
//!   and none of that showed up in the one pane the user actually watches.
//!
//! This walks the session — the root chat of the sub-agent family plus every
//! descendant subchat — and measures both halves for each member.
//!
//! The conversation estimate deliberately mirrors `src/lib/tokens.ts` character
//! for character: same ~4 chars/token rule, same flat per-image cost, same
//! input/output split. Two estimators that disagree would make the popover's
//! "this chat" row contradict the button right above it. The baseline is built
//! from the same functions the turn builder uses, for the same reason.
//!
//! All of the above answers "how big is the context" — a snapshot of what the
//! next request will carry. It is not what the provider bills, and reading it as
//! if it were is how a session showing 1.1M turned up on a DeepSeek invoice at
//! 32M (0.9.13). Every step of an agentic turn re-sends the whole context, so
//! the bill is the sum over requests, not the size of the last one; a fifty-step
//! session is billed fifty times over. `spent` carries that second number,
//! accumulated per request as it happens by `llm::tokens` and taken from the
//! provider's own `usage` block wherever one is available.
//!
//! [`lifetime_token_usage`] widens that last number to every chat that has ever
//! run (0.9.14). Per-session spend answers "what is this costing"; nobody could
//! answer "what has all of this cost" without opening every chat in turn and
//! adding up by hand, which is the question a provider's monthly bill asks. It
//! is a separate command because it belongs in a separate place — Settings →
//! Data, with the other standing figures about the install.

use serde::Serialize;
use serde_json::Value;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use tauri::State;

use crate::error::AppResult;
use crate::llm::tokens::Chars;
use crate::state::AppState;

/// Flat per-image cost, matching `IMAGE_TOKEN_ESTIMATE` in the frontend.
pub(crate) const IMAGE_TOKEN_ESTIMATE: i64 = 1000;

/// Chars → tokens, matching `estimateTokens` in the frontend.
pub(crate) fn estimate_tokens(chars: i64) -> i64 {
    estimate_chars(Chars { all: chars.max(0), dense: 0 })
}

/// The same for text whose script is known.
pub(crate) fn estimate_chars(chars: Chars) -> i64 {
    chars.tokens(crate::llm::tokens::DEFAULT_CHARS_PER_TOKEN).max(i64::from(chars.all > 0))
}

/// One labelled component of a chat's fixed per-turn cost.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverheadPart {
    pub label: String,
    pub tokens: i64,
    /// What this part is made of — each tool in a tool group (0.18.1).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<OverheadPart>,
}

/// One chat's share of the session's context.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentUsage {
    pub chat_id: String,
    pub title: String,
    /// The zone answering in this chat, when it has one.
    pub zone_name: Option<String>,
    /// True for the chat the meter is being shown in.
    pub is_current: bool,
    /// How many subchat levels below the session root, 0 for the root itself.
    pub depth: i64,
    pub messages: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    /// Conversation only, as the next request carries it:
    /// `input_tokens + output_tokens - trimmed_tokens`. It drops after a
    /// compaction, the same as the meter.
    pub message_tokens: i64,
    /// The system prompt this chat's turns carry — zone prompt, skills catalog,
    /// memories, project and tag context, preambles.
    pub system_tokens: i64,
    /// The tool schemas sent alongside it.
    pub tools_tokens: i64,
    pub tool_count: i64,
    /// `system_tokens + tools_tokens` — what a turn costs before anyone speaks.
    pub overhead_tokens: i64,
    /// The system prompt broken down by what put each piece there, largest
    /// first. Empty pieces are dropped.
    pub overhead_parts: Vec<OverheadPart>,
    /// The tool schemas by the group that put them there, largest first — the
    /// unit the zone editor can switch off (0.18.1).
    pub tool_parts: Vec<OverheadPart>,
    /// What smart compaction and rolling context take out of the next request
    /// (0.18) — already subtracted from `total_tokens`, reported so the meter
    /// can subtract it from its own live estimate of the conversation.
    pub trimmed_tokens: i64,
    /// Everything: conversation plus baseline.
    pub total_tokens: i64,
    /// What the chat has actually spent, measured on the requests themselves
    /// rather than estimated from the transcript. Zero until it sends one.
    pub spent: SpentUsage,
    /// The model this chat's turns go to, when its zone resolves.
    pub model: Option<String>,
    /// How much that model can carry, when anything knows (0.17.9) — see
    /// `llm::context_window` for who is asked and in what order. `None` when
    /// the zone does not resolve or nothing has an answer; the meter then
    /// shows the load without a ceiling, as it always did.
    pub context_window: Option<crate::llm::context_window::ContextWindow>,
}

/// Tokens a chat has actually sent and received, accumulated one request at a
/// time (see `llm::tokens`).
///
/// This is the invoice number, and it is not the context number. Every step of
/// an agentic turn re-sends the whole context, so a chat whose context is 50k
/// and which took ten steps has spent 500k — and the meter, which only ever
/// showed the 50k, looked wrong by the number of steps taken.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpentUsage {
    /// API calls, not turns. One turn is many.
    pub requests: i64,
    /// How many of those came back with the provider's own counts. Below
    /// `requests` means the totals are partly estimated.
    pub reported_requests: i64,
    pub input_tokens: i64,
    /// Of `input_tokens`, the part served from the provider's prompt cache —
    /// billed at a fraction of the rate, so a raw total overstates the cost.
    pub cached_input_tokens: i64,
    pub output_tokens: i64,
    pub total_tokens: i64,
    /// The size of the most recent request. What the *next* one will cost, and
    /// the figure that matters for the context window rather than the bill.
    pub last_input_tokens: i64,
}

impl SpentUsage {
    fn from_recorded(r: crate::llm::tokens::RecordedUsage) -> Self {
        Self {
            requests: r.requests,
            reported_requests: r.reported_requests,
            input_tokens: r.input_tokens,
            cached_input_tokens: r.cached_input_tokens,
            output_tokens: r.output_tokens,
            total_tokens: r.input_tokens + r.output_tokens,
            last_input_tokens: r.last_input_tokens,
        }
    }

    fn add(&mut self, other: &SpentUsage) {
        self.requests += other.requests;
        self.reported_requests += other.reported_requests;
        self.input_tokens += other.input_tokens;
        self.cached_input_tokens += other.cached_input_tokens;
        self.output_tokens += other.output_tokens;
        self.total_tokens += other.total_tokens;
        self.last_input_tokens += other.last_input_tokens;
    }
}

/// Everything the app has ever sent, across every chat (0.9.14).
///
/// The session figures answer "what is this conversation costing"; a user who
/// runs a dozen sessions a day has no way to add those up by opening each one,
/// and the provider's dashboard is the only place the real number lives. This is
/// that number, kept locally: one sum over `chat_usage`, which has no foreign key
/// to `chats` precisely so a deleted chat's spend stays counted — money spent
/// doesn't become unspent when the transcript is tidied away.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LifetimeUsage {
    /// Chats that have ever sent a request, including deleted ones.
    pub chats: i64,
    /// Of `chats`, the ones since deleted: their spend stays in the totals.
    pub deleted_chats: i64,
    pub spent: SpentUsage,
    /// Input tokens written to the prompt cache, and of those the ones kept an
    /// hour (082). Chats recorded before 082 are not in them; null when no chat has one.
    pub cache_write_tokens: Option<i64>,
    pub cache_write_1h_tokens: Option<i64>,
}

/// Every chat in one sub-agent family, plus the totals across them.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUsage {
    pub root_chat_id: String,
    /// Root first, then descendants in creation order.
    pub agents: Vec<AgentUsage>,
    pub input_tokens: i64,
    pub output_tokens: i64,
    /// Every agent's system prompt and tool schemas added up. A team pays this
    /// once per member, which is most of why a six-agent session is expensive
    /// before it has done anything.
    pub overhead_tokens: i64,
    pub total_tokens: i64,
    /// Every member's actual spend added up — the number that should match a
    /// provider's dashboard, where `total_tokens` never could.
    pub spent: SpentUsage,
}

/// Text and image content of one stored message, split the way the meter
/// reports it. Characters rather than bytes so the number tracks
/// the frontend's UTF-16 `String.length` on ordinary prose.
pub(crate) fn content_chars(json: &str) -> (Chars, i64) {
    let Ok(Value::Array(parts)) = serde_json::from_str::<Value>(json) else {
        return (Chars::of(json), 0);
    };
    let mut chars = Chars::default();
    let mut images = 0i64;
    for p in &parts {
        match p.get("type").and_then(|t| t.as_str()) {
            Some("text") | Some("hidden_text") => {
                chars += p.get("text").and_then(|t| t.as_str()).map(Chars::of).unwrap_or_default();
            }
            Some("image_url") | Some("hidden_image") => images += 1,
            _ => {}
        }
    }
    (chars, images)
}

/// Name + argument characters of a message's tool calls — what the model
/// generated to make them, which is output, not input.
pub(crate) fn tool_call_chars(json: Option<&str>) -> Chars {
    let Some(json) = json else { return Chars::default() };
    let Ok(Value::Array(calls)) = serde_json::from_str::<Value>(json) else {
        return Chars::of(json);
    };
    calls
        .iter()
        .filter_map(|c| c.get("function"))
        .flat_map(|f| ["name", "arguments"].map(|k| f.get(k).and_then(|v| v.as_str()).map(Chars::of).unwrap_or_default()))
        .sum()
}

/// What each message came to when it was last read, by its id: (stored bytes, characters,
/// characters of thinking and tool calls, images). The meter asks every
/// few seconds while agents work, and reading a long chat with pictures in it takes most of a second.
static MEASURED: LazyLock<Mutex<HashMap<String, (i64, Chars, Chars, i64)>>> = LazyLock::new(Default::default);

/// Of these messages (id, role, stored bytes), the ones that are new or have changed since they were measured.
fn unmeasured(messages: &[(String, String, i64)]) -> Vec<&str> {
    let known = MEASURED.lock().unwrap_or_else(|e| e.into_inner());
    messages.iter().filter(|(id, _, bytes)| known.get(id).is_none_or(|m| m.0 != *bytes)).map(|(id, _, _)| id.as_str()).collect()
}

/// Estimate one chat's conversation from its stored messages.
async fn chat_usage(db: &SqlitePool, chat_id: &str) -> AppResult<(i64, i64, i64)> {
    use futures_util::TryStreamExt;
    // The sizes alone: SQLite knows them without reading the text.
    let rows: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT id, role, octet_length(content) + COALESCE(octet_length(reasoning), 0) + COALESCE(octet_length(tool_calls), 0)
           FROM messages WHERE chat_id = ?1",
    )
    .bind(chat_id)
    .fetch_all(db)
    .await?;
    let fresh = unmeasured(&rows);
    if !fresh.is_empty() {
        let sizes: HashMap<&str, i64> = rows.iter().map(|(id, _, bytes)| (id.as_str(), *bytes)).collect();
        // One at a time: a chat's pictures are not all held at once.
        let mut read = sqlx::query_as::<_, (String, String, Option<String>, Option<String>)>(
            "SELECT id, content, reasoning, tool_calls FROM messages WHERE id IN (SELECT value FROM json_each(?1))",
        )
        .bind(serde_json::to_string(&fresh)?)
        .fetch(db);
        while let Some((id, content, reasoning, tool_calls)) = read.try_next().await? {
            let (chars, images) = content_chars(&content);
            let own = [reasoning.as_deref().map(Chars::of).unwrap_or_default(), tool_call_chars(tool_calls.as_deref())].into_iter().sum();
            let bytes = sizes.get(id.as_str()).copied().unwrap_or(-1);
            let mut known = MEASURED.lock().unwrap_or_else(|e| e.into_inner());
            if known.len() >= 200_000 {
                known.clear(); // measured again when next asked for
            }
            known.insert(id, (bytes, chars, own, images));
        }
    }

    let messages = rows.len() as i64;
    let mut input_chars = Chars::default();
    let mut output_chars = Chars::default();
    let mut images = 0i64;

    let known = MEASURED.lock().unwrap_or_else(|e| e.into_inner());
    for (id, role, _) in &rows {
        let Some((_, chars, own, imgs)) = known.get(id) else { continue };
        images += imgs;
        if role == "assistant" {
            output_chars += *chars;
            output_chars += *own;
        } else {
            // user, tool results and system are all read by the model as input.
            input_chars += *chars;
        }
    }
    drop(known);

    let input = estimate_chars(input_chars) + images * IMAGE_TOKEN_ESTIMATE;
    let output = estimate_chars(output_chars);
    Ok((input, output, messages))
}

/// What one chat carries before a word is typed: its system prompt (zone
/// prompt, skills catalog, memories, project and tag context, preambles) and
/// the tool schemas offered with it.
///
/// Returns `(system_tokens, tools_tokens, tool_count, parts, tool_parts)`.
async fn chat_overhead(
    db: &SqlitePool,
    chat_id: &str,
) -> AppResult<(i64, i64, i64, Vec<OverheadPart>, Vec<OverheadPart>)> {
    let overhead = crate::commands::messages::turn_overhead(db, chat_id).await?;

    let mut parts: Vec<OverheadPart> = Vec::new();
    let mut system_tokens = 0i64;
    for (kind, text) in &overhead.snippets {
        let tokens = estimate_chars(Chars::of(text));
        if tokens == 0 {
            continue;
        }
        system_tokens += tokens;
        // Several tags each contribute their own snippet; they read as one line.
        match parts.iter_mut().find(|p| p.label == kind.label()) {
            Some(existing) => existing.tokens += tokens,
            None => parts.push(OverheadPart { label: kind.label().to_string(), tokens, parts: Vec::new() }),
        }
    }
    // Memory, entry by entry: the pinned ones inside the system prompt's
    // "Memories" part, and the ones the latest message recalled as their own
    // part — sent as a note after the message, but paid on every step the
    // same way.
    if let Some(r) = &overhead.recall {
        let entries = |v: &[(crate::db::models::Memory, i64)]| -> Vec<OverheadPart> {
            v.iter()
                .map(|(m, t)| OverheadPart { label: clip_label(&m.content), tokens: *t, parts: Vec::new() })
                .collect()
        };
        if let Some(p) = parts.iter_mut().find(|p| p.label == crate::commands::messages::SnippetKind::Memory.label()) {
            p.parts = entries(&r.pinned);
        }
        if r.recalled_tokens > 0 {
            system_tokens += r.recalled_tokens;
            parts.push(OverheadPart {
                label: format!("Recalled memories ({} of budget {})", r.recalled.len(), r.budget),
                tokens: r.recalled_tokens,
                parts: entries(&r.recalled),
            });
        }
    }
    // Largest first, so the reason a chat is expensive is the first line of the
    // breakdown rather than something to hunt for.
    parts.sort_by(|a, b| b.tokens.cmp(&a.tokens));

    let mut tool_parts: Vec<OverheadPart> = Vec::new();
    for (group, name, chars) in &overhead.tool_parts {
        let tokens = estimate_chars(*chars);
        let tool = OverheadPart { label: name.clone(), tokens, parts: Vec::new() };
        match tool_parts.iter_mut().find(|p| &p.label == group) {
            Some(existing) => {
                existing.tokens += tokens;
                existing.parts.push(tool);
            }
            None => tool_parts.push(OverheadPart { label: group.clone(), tokens, parts: vec![tool] }),
        }
    }
    tool_parts.sort_by(|a, b| b.tokens.cmp(&a.tokens));
    for group in &mut tool_parts {
        group.parts.sort_by(|a, b| b.tokens.cmp(&a.tokens));
    }

    let tools_tokens = estimate_chars(Chars::of(&overhead.tools_json));
    Ok((system_tokens, tools_tokens, overhead.tool_count as i64, parts, tool_parts))
}

/// A memory as a meter line: its first 60 characters.
fn clip_label(s: &str) -> String {
    let s = s.trim();
    match s.char_indices().nth(60) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

/// Every request the app has ever made, added up.
///
/// Lives in Settings → Data beside the row counts, not in the chat header: it is
/// a standing figure about the install, and next to a live context meter it read
/// as though it were something about *this* conversation.
#[tauri::command(root = "crate")]
pub async fn lifetime_token_usage(state: State<'_, AppState>) -> AppResult<LifetimeUsage> {
    lifetime_usage(&state.db).await
}

/// The command's body, over a plain pool so it can be exercised without an
/// `AppState`.
///
/// `last_input_tokens` is deliberately left at zero: summing the last request of
/// four hundred chats produces a number that looks like a context and is not one.
pub async fn lifetime_usage(db: &SqlitePool) -> AppResult<LifetimeUsage> {
    // COALESCE because SUM over no rows is NULL, and a fresh install has spent
    // nothing rather than an unknown amount.
    let row: (i64, i64, i64, i64, i64, i64, Option<i64>, Option<i64>, i64) = sqlx::query_as(
        "SELECT COUNT(*),
                COALESCE(SUM(requests), 0),
                COALESCE(SUM(reported_requests), 0),
                COALESCE(SUM(input_tokens), 0),
                COALESCE(SUM(cached_input_tokens), 0),
                COALESCE(SUM(output_tokens), 0),
                SUM(cache_write_tokens),
                SUM(cache_write_1h_tokens),
                COALESCE(SUM(chat_id NOT IN (SELECT id FROM chats)), 0)
           FROM chat_usage",
    )
    .fetch_one(db)
    .await?;

    Ok(LifetimeUsage {
        chats: row.0,
        deleted_chats: row.8,
        spent: SpentUsage {
            requests: row.1,
            reported_requests: row.2,
            input_tokens: row.3,
            cached_input_tokens: row.4,
            output_tokens: row.5,
            total_tokens: row.3 + row.5,
            last_input_tokens: 0,
        },
        cache_write_tokens: row.6,
        cache_write_1h_tokens: row.7,
    })
}

/// Context carried by every chat in `chat_id`'s sub-agent session.
///
/// Answers the same thing from anywhere in the family — asking from a subchat
/// walks up to the session root first — so the total doesn't change depending on
/// which pane you happen to have open.
#[tauri::command(root = "crate")]
pub async fn session_context_usage(
    state: State<'_, AppState>,
    chat_id: String,
) -> AppResult<SessionUsage> {
    crate::chat_lock::ensure_open(&state.db, &chat_id).await?;
    let mut usage = session_usage(&state.db, &chat_id).await?;
    attach_context_windows(&state, &mut usage).await;
    Ok(usage)
}

/// Fill in each agent's model and its context ceiling. Separate from
/// [`session_usage`] because it needs the HTTP client and the data dir, and
/// because it is the one part of the readout that may go to the network —
/// once, then from cache for an hour.
async fn attach_context_windows(state: &AppState, usage: &mut SessionUsage) {
    for agent in usage.agents.iter_mut() {
        let Ok((zone, provider)) =
            crate::commands::messages::effective_zone_and_provider(&state.db, &agent.chat_id).await
        else {
            continue;
        };
        agent.context_window = crate::llm::context_window::lookup(
            &state.http,
            &state.app_data_dir,
            &provider,
            &zone.model,
        )
        .await;
        agent.model = Some(zone.model);
    }
}

/// Billed tokens across this chat's whole sub-agent session (0.14.1).
///
/// A cheap sum rather than [`session_usage`], which builds a per-agent
/// breakdown with an overhead measurement per member — this runs at the top of
/// every step, and the caller only needs one number.
///
/// Billed, not context: `chat_usage` accumulates what each request actually
/// cost, so a ten-step turn that re-sent 50k of context ten times counts as
/// 500k. That is the number a spend cap is about.
pub async fn session_spent_tokens(db: &SqlitePool, chat_id: &str) -> AppResult<i64> {
    let root = crate::tools::teamwork::session_root(db, chat_id).await?;
    let total: i64 = sqlx::query_scalar(
        "WITH RECURSIVE descendants(id) AS (
            SELECT id FROM chats
              WHERE parent_chat_id = ?1 AND initiated_by_zone_id IS NOT NULL
            UNION ALL
            SELECT c.id FROM chats c
              JOIN descendants d ON c.parent_chat_id = d.id
              WHERE c.initiated_by_zone_id IS NOT NULL
         )
         SELECT COALESCE(SUM(u.input_tokens + u.output_tokens), 0)
           FROM chat_usage u
          WHERE u.chat_id = ?1 OR u.chat_id IN (SELECT id FROM descendants)",
    )
    .bind(&root)
    .fetch_one(db)
    .await?;
    Ok(total)
}

/// The command's body, over a plain pool so it can be exercised without an
/// `AppState`.
pub async fn session_usage(db: &SqlitePool, chat_id: &str) -> AppResult<SessionUsage> {
    let root = crate::tools::teamwork::session_root(db, chat_id).await?;

    // The root plus every descendant subchat. Branches share the
    // `parent_chat_id` link but have no owning zone, so they are their own
    // sessions and are excluded — same rule `get_subchat_tree` uses.
    let rows: Vec<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
        "WITH RECURSIVE descendants(id) AS (
            SELECT id FROM chats
              WHERE parent_chat_id = ?1 AND initiated_by_zone_id IS NOT NULL
            UNION ALL
            SELECT c.id FROM chats c
              JOIN descendants d ON c.parent_chat_id = d.id
              WHERE c.initiated_by_zone_id IS NOT NULL
         )
         SELECT c.id, c.title, c.parent_chat_id, z.name
           FROM chats c LEFT JOIN zones z ON z.id = c.zone_id
          WHERE c.id = ?1 OR c.id IN (SELECT id FROM descendants)
          ORDER BY CASE WHEN c.id = ?1 THEN 0 ELSE 1 END, c.created_at ASC",
    )
    .bind(&root)
    .fetch_all(db)
    .await?;

    let parents: HashMap<&str, Option<&str>> = rows
        .iter()
        .map(|(id, _, parent, _)| (id.as_str(), parent.as_deref()))
        .collect();

    let mut agents = Vec::with_capacity(rows.len());
    let mut input_tokens = 0i64;
    let mut output_tokens = 0i64;
    let mut overhead_total = 0i64;
    let mut spent_total = SpentUsage::default();

    for (id, title, _, zone_name) in &rows {
        let (input, output, messages) = chat_usage(db, id).await?;
        let (system_tokens, tools_tokens, tool_count, overhead_parts, tool_parts) =
            chat_overhead(db, id).await?;
        let overhead_tokens = system_tokens + tools_tokens;
        let spent = SpentUsage::from_recorded(crate::llm::tokens::recorded_usage(db, id).await?);
        input_tokens += input;
        output_tokens += output;
        overhead_total += overhead_tokens;
        spent_total.add(&spent);

        // Hops from this chat up to the root. Bounded so a cyclic parent link
        // can't spin here, the same guard the other tree walks use.
        let mut depth = 0i64;
        let mut cur = id.as_str();
        for _ in 0..64 {
            if cur == root {
                break;
            }
            match parents.get(cur).copied().flatten() {
                Some(p) => {
                    depth += 1;
                    cur = p;
                }
                None => break,
            }
        }

        let trimmed_tokens = crate::commands::messages::trimmed_tokens(db, &id).await;
        let message_tokens = (input + output - trimmed_tokens).max(0);
        agents.push(AgentUsage {
            chat_id: id.clone(),
            title: title.clone(),
            zone_name: zone_name.clone(),
            is_current: id == chat_id,
            depth,
            messages,
            input_tokens: input,
            output_tokens: output,
            message_tokens,
            system_tokens,
            tools_tokens,
            tool_count,
            overhead_tokens,
            overhead_parts,
            tool_parts,
            trimmed_tokens,
            total_tokens: message_tokens + overhead_tokens,
            spent,
            model: None,
            context_window: None,
        });
    }

    // The members' totals, so a compaction shows here as it does per chat.
    let total_tokens = agents.iter().map(|a| a.total_tokens).sum();
    Ok(SessionUsage {
        root_chat_id: root,
        agents,
        input_tokens,
        output_tokens,
        overhead_tokens: overhead_total,
        total_tokens,
        spent: spent_total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use sqlx::sqlite::SqlitePoolOptions;

    async fn pool() -> SqlitePool {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        crate::db::MIGRATOR.run(&pool).await.unwrap();
        pool
    }

    /// A chat whose zone has a real system prompt, a toolset, and a memory to
    /// inject — i.e. a chat that costs something before anyone types.
    async fn fixture() -> SqlitePool {
        let db = pool().await;
        sqlx::query(
            "INSERT INTO providers (id, name, base_url, api_key, default_model, created_at)
             VALUES ('p1', 'local', 'http://localhost:1234/v1', NULL, 'test-model', 1)",
        )
        .execute(&db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO zones (id, name, provider_id, model, system_prompt, temperature,
                                tools_enabled, tool_config, thinking_enabled,
                                include_thinking_in_context, is_leader, created_at, updated_at)
             VALUES ('z1', 'Coder', 'p1', 'test-model', ?1, 0.2,
                     '[\"file_system\",\"memory\",\"shell_exec\"]', '{}', 0, 0, 0, 1, 1)",
        )
        .bind("You are a careful engineer. ".repeat(40))
        .execute(&db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO chats (id, title, zone_id, created_at, updated_at)
             VALUES ('c1', 'Chat', 'z1', 1, 1)",
        )
        .execute(&db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO memories (id, scope, scope_id, content, created_at, updated_at, pinned)
             VALUES ('m1', 'global', NULL, ?1, 1, 1, 1)",
        )
        .bind("The test suite is run with `cargo test`. ".repeat(10))
        .execute(&db)
        .await
        .unwrap();
        db
    }

    async fn add_message(db: &SqlitePool, id: &str, role: &str, text: &str) {
        let content = json!([{ "type": "text", "text": text }]).to_string();
        sqlx::query(
            "INSERT INTO messages (id, chat_id, role, content, created_at)
             VALUES (?1, 'c1', ?2, ?3, 1)",
        )
        .bind(id)
        .bind(role)
        .bind(content)
        .execute(db)
        .await
        .unwrap();
    }

    /// The regression this exists for: the meter counted the visible
    /// conversation and nothing else, so a chat that never sends a request under
    /// 10k reported a few hundred tokens. The system prompt, the injected
    /// memories and the tool schemas are all part of what is sent.
    #[tokio::test]
    async fn baseline_counts_the_prompt_the_memories_and_the_tool_schemas() {
        let db = fixture().await;
        let usage = session_usage(&db, "c1").await.unwrap();
        let me = &usage.agents[0];

        assert!(me.system_tokens > 0, "system prompt must be counted");
        assert!(me.tools_tokens > 0, "tool schemas must be counted");
        assert!(me.tool_count >= 3, "file_system alone defines several tools");
        assert_eq!(me.overhead_tokens, me.system_tokens + me.tools_tokens);

        let labels: Vec<&str> = me.overhead_parts.iter().map(|p| p.label.as_str()).collect();
        assert!(labels.contains(&"Zone prompt"), "{labels:?}");
        assert!(labels.contains(&"Memories"), "{labels:?}");
        assert!(me.overhead_parts.iter().all(|p| p.tokens > 0), "{labels:?}");
        assert_eq!(
            me.overhead_parts.iter().map(|p| p.tokens).sum::<i64>(),
            me.system_tokens,
            "the breakdown has to add up to the total it breaks down",
        );
        assert!(me.overhead_parts.windows(2).all(|w| w[0].tokens >= w[1].tokens));

        // Sanity on magnitude, not just non-zero: schemas for three tool groups
        // run to four figures, which is the whole point — this is the item that
        // dwarfs a short conversation, not a rounding error on it.
        assert!(
            me.tools_tokens > 500,
            "eight tool schemas should be four figures, got {}",
            me.tools_tokens,
        );
    }

    /// Conversation and baseline are separate halves of one total — a chat with
    /// no messages still costs its baseline, and messages add on top.
    #[tokio::test]
    async fn conversation_adds_to_the_baseline_rather_than_replacing_it() {
        let db = fixture().await;
        let empty = session_usage(&db, "c1").await.unwrap();
        assert_eq!(empty.agents[0].message_tokens, 0);
        assert!(empty.total_tokens > 0, "an empty chat still carries its baseline");

        add_message(&db, "u1", "user", &"how does this work? ".repeat(50)).await;
        add_message(&db, "a1", "assistant", &"like so. ".repeat(50)).await;

        let after = session_usage(&db, "c1").await.unwrap();
        let me = &after.agents[0];
        assert_eq!(me.messages, 2);
        assert!(me.input_tokens > 0 && me.output_tokens > 0);
        assert_eq!(me.message_tokens, me.input_tokens + me.output_tokens);
        assert_eq!(me.total_tokens, me.message_tokens + me.overhead_tokens);
        assert_eq!(
            me.overhead_tokens, empty.agents[0].overhead_tokens,
            "talking does not change the baseline",
        );
    }

    /// After a smart compact the meter dropped but `messageTokens` did not, so
    /// a script reading `/api/chats/:id/usage` saw the old size (audit B).
    #[tokio::test]
    async fn message_tokens_drop_after_a_smart_compact() {
        let db = fixture().await;
        add_message(&db, "u1", "user", "read the log").await;
        add_message(&db, "t1", "tool", &"a line of build output\n".repeat(2000)).await;
        let before = session_usage(&db, "c1").await.unwrap();
        sqlx::query("UPDATE chats SET smart_compact_through = 1 WHERE id = 'c1'").execute(&db).await.unwrap();
        let after = session_usage(&db, "c1").await.unwrap();
        let (b, a) = (&before.agents[0], &after.agents[0]);
        assert!(a.trimmed_tokens > 0);
        assert_eq!(a.message_tokens, b.message_tokens - a.trimmed_tokens);
        assert!(a.message_tokens < b.message_tokens / 2, "{} -> {}", b.message_tokens, a.message_tokens);
        assert_eq!(after.total_tokens, a.total_tokens);
    }

    /// Each sub-agent pays its own baseline, which is most of why a team is
    /// expensive before it has done anything. The session total has to include
    /// every member's, not just the leader's.
    #[tokio::test]
    async fn every_subagent_carries_its_own_baseline() {
        let db = fixture().await;
        sqlx::query(
            "INSERT INTO chats (id, title, zone_id, parent_chat_id, initiated_by_zone_id,
                                created_at, updated_at)
             VALUES ('c2', 'sub', 'z1', 'c1', 'z1', 2, 2)",
        )
        .execute(&db)
        .await
        .unwrap();

        let usage = session_usage(&db, "c1").await.unwrap();
        assert_eq!(usage.agents.len(), 2);
        let leader = &usage.agents[0];
        let sub = &usage.agents[1];
        assert!(sub.overhead_tokens > 0, "a sub-agent pays the same baseline");
        assert_eq!(usage.overhead_tokens, leader.overhead_tokens + sub.overhead_tokens);
        assert_eq!(
            usage.total_tokens,
            usage.input_tokens + usage.output_tokens + usage.overhead_tokens,
        );

        // Asking from inside the subchat answers for the same session.
        let from_sub = session_usage(&db, "c2").await.unwrap();
        assert_eq!(from_sub.root_chat_id, "c1");
        assert_eq!(from_sub.total_tokens, usage.total_tokens);
        assert!(from_sub.agents.iter().find(|a| a.chat_id == "c2").unwrap().is_current);
    }

    /// The bug this release exists for. The meter showed context size and the
    /// invoice showed cumulative spend, and nothing in the app distinguished
    /// them — so a session reading 1.1M was billed 32M and the estimator got the
    /// blame. Ten steps over one context bills ten times; the context itself
    /// does not move. Both numbers have to survive the trip to the frontend.
    #[tokio::test]
    async fn spend_accumulates_per_request_while_context_stays_put() {
        let db = fixture().await;
        add_message(&db, "u1", "user", &"how does this work? ".repeat(50)).await;

        let before = session_usage(&db, "c1").await.unwrap();
        assert_eq!(before.spent.requests, 0, "nothing sent yet");
        assert!(before.total_tokens > 0, "but the context is already real");

        let measure = crate::llm::tokens::RequestMeasure {
            input_tokens: 50_000,
            payload_chars: 200_000,
            ..Default::default()
        };
        let usage = crate::llm::types::Usage {
            prompt_tokens: 50_000,
            completion_tokens: 400,
            prompt_cache_hit_tokens: Some(47_000),
            ..Default::default()
        };
        for _ in 0..10 {
            crate::llm::tokens::record_request(&db, "c1", "p1", "test-model", &measure, Some(&usage))
                .await;
        }

        let after = session_usage(&db, "c1").await.unwrap();
        assert_eq!(after.total_tokens, before.total_tokens, "no one said anything new");
        assert_eq!(after.spent.requests, 10);
        assert_eq!(after.spent.input_tokens, 500_000, "billed once per request");
        assert_eq!(after.spent.cached_input_tokens, 470_000);
        assert_eq!(after.spent.output_tokens, 4_000);
        assert_eq!(after.spent.last_input_tokens, 50_000, "the context is still one context");
        assert!(
            after.spent.total_tokens > after.total_tokens * 10,
            "spend {} must dwarf context {}",
            after.spent.total_tokens,
            after.total_tokens,
        );
        assert_eq!(after.agents[0].spent.requests, 10, "and it is attributed per agent");
    }

    /// A team's bill is every member's, the same way its context is.
    #[tokio::test]
    async fn session_spend_sums_every_agents_requests() {
        let db = fixture().await;
        sqlx::query(
            "INSERT INTO chats (id, title, zone_id, parent_chat_id, initiated_by_zone_id,
                                created_at, updated_at)
             VALUES ('c2', 'sub', 'z1', 'c1', 'z1', 2, 2)",
        )
        .execute(&db)
        .await
        .unwrap();

        let measure = crate::llm::tokens::RequestMeasure { input_tokens: 1_000, ..Default::default() };
        crate::llm::tokens::record_request(&db, "c1", "p1", "test-model", &measure, None).await;
        crate::llm::tokens::record_request(&db, "c2", "p1", "test-model", &measure, None).await;
        crate::llm::tokens::record_request(&db, "c2", "p1", "test-model", &measure, None).await;

        let usage = session_usage(&db, "c1").await.unwrap();
        assert_eq!(usage.spent.requests, 3);
        assert_eq!(usage.spent.input_tokens, 3_000);
        assert_eq!(
            usage.spent.reported_requests, 0,
            "a provider that reports nothing leaves these estimated, and says so",
        );
    }

    /// The spend cap's cheap sum and the meter's full breakdown are two
    /// implementations of one number, and the cap is enforced against a session
    /// the user reads in the meter. If they disagree, one of them is lying to
    /// somebody.
    #[tokio::test]
    async fn the_spend_cap_sum_agrees_with_the_meter_and_sees_sub_agents() {
        let db = fixture().await;
        sqlx::query(
            "INSERT INTO chats (id, title, zone_id, parent_chat_id, initiated_by_zone_id,
                                created_at, updated_at)
             VALUES ('c2', 'sub', 'z1', 'c1', 'z1', 2, 2)",
        )
        .execute(&db)
        .await
        .unwrap();

        let measure = crate::llm::tokens::RequestMeasure { input_tokens: 1_000, ..Default::default() };
        crate::llm::tokens::record_request(&db, "c1", "p1", "test-model", &measure, None).await;
        crate::llm::tokens::record_request(&db, "c2", "p1", "test-model", &measure, None).await;

        let meter = session_usage(&db, "c1").await.unwrap();
        let cap_sum = session_spent_tokens(&db, "c1").await.unwrap();
        assert_eq!(cap_sum, meter.spent.input_tokens + meter.spent.output_tokens);
        assert_eq!(cap_sum, 2_000, "the leader's request and the sub-agent's");

        // Asked from inside the sub-agent, the answer is the session's, not the
        // subchat's — otherwise a member could never be the one to hit the cap.
        assert_eq!(session_spent_tokens(&db, "c2").await.unwrap(), cap_sum);
    }

    /// The lifetime total counts chats no one session has heard of — that is the
    /// whole point of it. A session's own spend is a slice of the bill.
    #[tokio::test]
    async fn all_time_spans_every_chat_not_just_this_session() {
        let db = fixture().await;
        sqlx::query(
            "INSERT INTO chats (id, title, zone_id, created_at, updated_at)
             VALUES ('other', 'unrelated', 'z1', 2, 2)",
        )
        .execute(&db)
        .await
        .unwrap();

        let measure = crate::llm::tokens::RequestMeasure { input_tokens: 1_000, ..Default::default() };
        crate::llm::tokens::record_request(&db, "c1", "p1", "test-model", &measure, None).await;
        crate::llm::tokens::record_request(&db, "other", "p1", "test-model", &measure, None).await;
        crate::llm::tokens::record_request(&db, "other", "p1", "test-model", &measure, None).await;

        let session = session_usage(&db, "c1").await.unwrap();
        let all = lifetime_usage(&db).await.unwrap();
        assert_eq!(session.spent.requests, 1, "this session sent one");
        assert_eq!(all.spent.requests, 3, "the app sent three");
        assert_eq!(all.spent.input_tokens, 3_000);
        assert_eq!(all.chats, 2);
        assert_eq!(all.deleted_chats, 0);
        // A deleted chat's spend stays in, and is counted as deleted.
        sqlx::query("DELETE FROM chats WHERE id = 'other'").execute(&db).await.unwrap();
        let after = lifetime_usage(&db).await.unwrap();
        assert_eq!((after.chats, after.deleted_chats, after.spent.requests), (2, 1, 3));
        assert_eq!(
            all.spent.last_input_tokens, 0,
            "summing every chat's last request would look like a context and isn't one",
        );
    }

    /// `chat_usage` has no foreign key to `chats`, so deleting a conversation
    /// doesn't un-spend what it spent. A lifetime total that shrank when you
    /// tidied up would be worse than no lifetime total.
    #[tokio::test]
    async fn all_time_survives_the_chat_being_deleted() {
        let db = fixture().await;
        let measure = crate::llm::tokens::RequestMeasure { input_tokens: 7_000, ..Default::default() };
        crate::llm::tokens::record_request(&db, "c1", "p1", "test-model", &measure, None).await;
        crate::llm::tokens::record_request(&db, "gone", "p1", "test-model", &measure, None).await;
        sqlx::query("DELETE FROM chats WHERE id = 'gone'").execute(&db).await.unwrap();

        let all = lifetime_usage(&db).await.unwrap();
        assert_eq!(all.spent.requests, 2);
        assert_eq!(all.spent.input_tokens, 14_000);
    }

    /// Cache writes add up per chat since 082; a chat from before stays unknown
    /// rather than counting only its newer writes.
    #[tokio::test]
    async fn all_time_cache_writes_count_new_chats_and_leave_old_ones_unknown() {
        let db = fixture().await;
        let all = lifetime_usage(&db).await.unwrap();
        assert_eq!(all.cache_write_tokens, None, "nothing recorded reads as unknown");

        sqlx::query("INSERT INTO chat_usage (chat_id, requests, input_tokens, updated_at) VALUES ('old', 1, 500, 0)")
            .execute(&db).await.unwrap();
        let usage = crate::llm::types::Usage {
            prompt_tokens: 1_000,
            completion_tokens: 10,
            prompt_tokens_details: Some(crate::llm::types::PromptTokensDetails {
                cache_write_tokens: Some(400),
                cache_write_1h_tokens: Some(100),
                ..Default::default()
            }),
            ..Default::default()
        };
        let measure = crate::llm::tokens::RequestMeasure::default();
        for chat in ["c1", "c1", "old"] {
            crate::llm::tokens::record_request(&db, chat, "p1", "test-model", &measure, Some(&usage)).await;
        }
        let all = lifetime_usage(&db).await.unwrap();
        assert_eq!((all.cache_write_tokens, all.cache_write_1h_tokens), (Some(800), Some(200)));
        let old: Option<i64> = sqlx::query_scalar("SELECT cache_write_tokens FROM chat_usage WHERE chat_id = 'old'")
            .fetch_one(&db).await.unwrap();
        assert_eq!(old, None);
    }

    /// A fresh install has spent nothing — SUM over no rows is NULL, and NULL
    /// must not reach the frontend as a missing figure.
    #[tokio::test]
    async fn all_time_is_zero_before_anything_is_sent() {
        let db = fixture().await;
        let all = lifetime_usage(&db).await.unwrap();
        assert_eq!(all.chats, 0);
        assert_eq!(all.spent.requests, 0);
        assert_eq!(all.spent.total_tokens, 0);
    }

    /// The frontend estimator is the reference: ~4 chars a token, never zero for
    /// non-empty text. A drift here shows up as the popover's conversation row
    /// disagreeing with the button directly above it.
    #[test]
    fn token_estimate_matches_the_frontend_rule() {
        assert_eq!(estimate_tokens(0), 0);
        assert_eq!(estimate_tokens(-5), 0);
        assert_eq!(estimate_tokens(1), 1, "non-empty text is never zero tokens");
        assert_eq!(estimate_tokens(2), 1);
        assert_eq!(estimate_tokens(4), 1);
        assert_eq!(estimate_tokens(400), 100);
        assert_eq!(estimate_tokens(402), 101, "rounds, not truncates");
    }

    #[test]
    fn only_text_parts_are_measured_and_images_are_counted() {
        let content = json!([
            { "type": "text", "text": "hello" },
            { "type": "hidden_text", "text": "hidden" },
            // A data URL is megabytes of base64 that the model never reads as
            // text — counting its length would swamp the whole estimate.
            { "type": "image_url", "image_url": { "url": "data:image/png;base64,AAAA" } },
            { "type": "hidden_image", "image_url": { "url": "data:image/png;base64,BBBB" } },
        ])
        .to_string();
        assert_eq!(content_chars(&content), (Chars { all: 11, dense: 0 }, 2));
    }

    #[test]
    fn tool_calls_measure_name_and_arguments_only() {
        let calls = json!([
            { "id": "call_1", "type": "function",
              "function": { "name": "read", "arguments": "{\"path\":\"a.rs\"}" } },
        ])
        .to_string();
        assert_eq!(tool_call_chars(Some(&calls)).all, 4 + 15);
        assert_eq!(tool_call_chars(None).all, 0);
    }

    /// Content that isn't the expected parts array still has to produce a
    /// number — a stored message the meter can't parse is not a reason to
    /// report zero for the whole session.
    #[test]
    fn unparseable_content_falls_back_to_its_length() {
        assert_eq!(content_chars("not json at all").0.all, 15);
        assert_eq!(tool_call_chars(Some("not json")).all, 8);
    }

    /// T462: the meter's count of Japanese, and of what the rewrites take out of it, is the request's.
    #[tokio::test]
    async fn the_meter_counts_japanese_as_the_request_does() {
        let db = fixture().await;
        let text = "会議の決定事項。".repeat(50);
        for (id, role) in [("jp-1", "user"), ("jp-2", "assistant")] {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, 'c1', ?2, ?3, 1)").bind(id).bind(role)
                .bind(json!([{ "type": "text", "text": text }]).to_string()).execute(&db).await.unwrap();
        }
        assert_eq!(chat_usage(&db, "c1").await.unwrap(), (400, 400, 2));
        assert_eq!(crate::tools::smart_compact::weight(&crate::tools::smart_compact::primary_rows(&db, "c1").await, 4.0), 800);
    }

    #[tokio::test]
    async fn the_meter_reads_only_messages_that_changed() {
        let db = fixture().await;
        let add = |id: &'static str, role: &'static str, content: String, reasoning: Option<&'static str>| {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, reasoning, created_at) VALUES (?1, 'c1', ?2, ?3, ?4, 1)").bind(id).bind(role).bind(content).bind(reasoning).execute(&db)
        };
        let sizes = || async { sqlx::query_as::<_, (String, String, i64)>("SELECT id, role, octet_length(content) + COALESCE(octet_length(reasoning), 0) FROM messages ORDER BY id").fetch_all(&db).await.unwrap() };
        add("meter-1", "user", json!([{ "type": "text", "text": "ā".repeat(400) }, { "type": "image_url", "image_url": { "url": "data:," } }]).to_string(), None).await.unwrap();
        add("meter-2", "assistant", "b".repeat(200), Some("why")).await.unwrap();
        let first = chat_usage(&db, "c1").await.unwrap();
        assert_eq!(first, (estimate_tokens(400) + IMAGE_TOKEN_ESTIMATE, estimate_tokens(203), 2));
        assert!(unmeasured(&sizes().await).is_empty());
        assert_eq!(chat_usage(&db, "c1").await.unwrap(), first);
        // An answer still being written, and one taken out.
        sqlx::query("UPDATE messages SET content = content || ?1 WHERE id = 'meter-2'").bind("b".repeat(100)).execute(&db).await.unwrap();
        assert_eq!(unmeasured(&sizes().await), ["meter-2"]);
        assert_eq!(chat_usage(&db, "c1").await.unwrap().1, estimate_tokens(303));
        sqlx::query("DELETE FROM messages WHERE id = 'meter-1'").execute(&db).await.unwrap();
        assert_eq!(chat_usage(&db, "c1").await.unwrap(), (0, estimate_tokens(303), 1));
    }
}
