//! `compact_context` — the model summarizes its own older turns so a long chat
//! stops silently shedding its beginning (0.9.3).
//!
//! Without this, a chat that outgrows the model's context window degrades
//! quietly: the provider truncates the oldest messages and the model starts
//! contradicting things it agreed to twenty turns ago, with no signal to anyone.
//! Here the model writes a summary of everything up to now, and from the next
//! turn on that summary *replaces* those turns in the history that gets sent.
//!
//! Nothing is destroyed. The messages stay in the DB and stay on screen — only
//! the request body changes. Re-compacting later simply moves the cutoff forward
//! and overwrites the summary (the model is told to fold the previous summary
//! into the new one, so nothing is lost across compactions).
//!
//! Moderate safety: it is a lossy rewrite of what the model can see, so the user
//! approves it rather than having it happen behind their back.

use crate::error::AppResult;
use crate::llm::types::{Tool, ToolFunction};
use serde_json::{json, Value};
use sqlx::SqlitePool;

pub fn definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "compact_context".into(),
            description:
                "Condense the earlier part of this conversation into a summary, so a long chat \
                 keeps working instead of quietly losing its oldest messages as it outgrows your \
                 context window. Call this when the user asks you to, or when the conversation \
                 has clearly grown long.\n\n\
                 From your next turn on, the turns you are summarizing are replaced by your \
                 summary. So the summary must be able to stand in for them: carry over the user's \
                 goal, every decision and constraint agreed so far, key facts established, what \
                 has been done, and what is still outstanding. Prefer specifics over description \
                 — names, paths, numbers, exact wording of anything that must not drift. If a \
                 previous summary is already in the conversation, fold it into the new one rather \
                 than dropping it.\n\n\
                 The user still sees the full conversation; only your working context is condensed."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "summary": {
                        "type": "string",
                        "description": "The summary that will stand in for the earlier conversation. Markdown is fine. Be thorough — this is all you will retain of those turns."
                    }
                },
                "required": ["summary"]
            }),
        },
    }
}

/// Minimum length for a summary that is about to replace an entire conversation
/// history. A one-liner here would be a silent data loss.
const MIN_SUMMARY_CHARS: usize = 80;

pub async fn run(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let summary = args
        .get("summary")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    if summary.len() < MIN_SUMMARY_CHARS {
        return Ok(json!({
            "error": "The summary is too short to replace the conversation. Write a full summary: \
                      the goal, decisions and constraints agreed, key facts, what is done, and \
                      what is outstanding."
        })
        .to_string());
    }

    let compacted = match store_summary(db, chat_id, summary, None).await? {
        Some(n) => n,
        None => return Ok(json!({ "error": "nothing to compact — this chat has no messages yet" }).to_string()),
    };

    Ok(json!({
        "rendered": "compact_context",
        "ok": true,
        "messages_compacted": compacted,
        "summary": summary,
        "note": "Done. From your next turn, the earlier messages are replaced by this summary in \
                 your context. The user still sees the full conversation.",
    })
    .to_string())
}

/// Write `summary` as the chat's compacted prefix and move the cutoff to the
/// newest message it can stand in for. Returns how many messages that is, or
/// `None` for a chat with nothing to compact. Shared by the tool and by the
/// harness-driven compaction in [`auto_compact`]. `through`: the newest message it was made from, when that isn't all of them.
pub async fn store_summary(db: &SqlitePool, chat_id: &str, summary: &str, through: Option<i64>) -> AppResult<Option<i64>> {
    // Cut off at the newest message that isn't an assistant turn holding tool
    // calls. That message and everything before it is what the summary stands in
    // for.
    //
    // The cutoff must never land *on* a message with `tool_calls`, because the
    // tool results answering it are written later and would survive into the
    // next turn without the call they answer — which every provider rejects
    // outright ("Messages with role 'tool' must be a response to a preceding
    // message with 'tool_calls'"), permanently, since the cutoff is stored.
    //
    // This call is the live example: the assistant message carrying it is
    // already on disk (it is written before its tools run), so it is the newest
    // row right now, and its own result lands a few milliseconds after this
    // returns. Skipping past it keeps the pair together above the cutoff.
    //
    // Scoped to the primary conversation, because that is the only history the
    // cutoff is ever applied to (`build_message_history` filters perspective
    // messages out first, and a multi-model chat never sees the cutoff at all).
    let cutoff: Option<i64> = sqlx::query_scalar(
        "SELECT MAX(created_at) FROM messages
         WHERE chat_id = ?1 AND zone_id IS NULL
           AND NOT (role = 'assistant' AND tool_calls IS NOT NULL)
           AND (?2 IS NULL OR created_at <= ?2)",
    )
    .bind(chat_id)
    .bind(through)
    .fetch_one(db)
    .await
    .unwrap_or(None);
    let cutoff = match cutoff {
        Some(c) => c,
        None => return Ok(None),
    };

    let compacted: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM messages WHERE chat_id = ?1 AND zone_id IS NULL AND created_at <= ?2",
    )
    .bind(chat_id)
    .bind(cutoff)
    .fetch_one(db)
    .await
    .unwrap_or(0);

    sqlx::query(
        "UPDATE chats SET context_summary = ?1, context_summary_through = ?2, updated_at = ?3
         WHERE id = ?4",
    )
    .bind(summary)
    .bind(cutoff)
    .bind(crate::commands::now_ts())
    .bind(chat_id)
    .execute(db)
    .await?;

    Ok(Some(compacted))
}

/// The `# Conversation so far` block that stands in for the compacted turns, and
/// the cutoff those turns are identified by. `None` when this chat has never been
/// compacted.
pub async fn compacted_prefix(db: &SqlitePool, chat_id: &str) -> Option<(String, i64)> {
    let row: Option<(Option<String>, Option<i64>)> = sqlx::query_as(
        "SELECT context_summary, context_summary_through FROM chats WHERE id = ?1",
    )
    .bind(chat_id)
    .fetch_optional(db)
    .await
    .ok()
    .flatten();

    match row {
        Some((Some(summary), Some(through))) if !summary.trim().is_empty() => Some((
            format!(
                "# Conversation so far\nThe earlier part of this conversation was condensed to \
                 keep it within your context window. This summary stands in for those turns — \
                 treat it as established fact, and do not tell the user their history is \
                 missing (they can still see all of it).\n\n{}",
                summary.trim()
            ),
            through,
        )),
        _ => None,
    }
}

/// Tokens kept free below the window for the next turn's output and tool
/// results on large windows. pi's figure.
pub const RESERVE_TOKENS: i64 = 16_384;

/// Smallest window worth compacting: below this, the system prompt and the
/// summary itself leave too little room to gain anything.
pub const MIN_COMPACT_WINDOW: i64 = 8_192;

/// Reserve that fits `window`: `RESERVE_TOKENS` on large windows, scaled to a
/// quarter of the window on 8k–32k models so they still compact in time.
pub fn reserve_for(window: i64) -> i64 {
    RESERVE_TOKENS.min(window / 4)
}

/// The model's context window, found the way the meter finds it (0.17.9):
/// the provider's model entry, a local server's native API, the models.dev
/// catalogue, a family table. `None` when nothing knows — then only a
/// provider's overflow error can trigger compaction.
pub async fn context_window_tokens(
    http: &reqwest::Client,
    provider: &crate::db::models::Provider,
    model: &str,
) -> Option<i64> {
    crate::llm::context_window::lookup_default(http, provider, model)
        .await
        .map(|w| w.tokens)
}

/// Skip the window lookup when the prompt is too small to need compacting.
/// On hosted providers the lookup is a network call (models.dev) the first time
/// per model and runs inside the turn's busy window: a slow catalogue left the
/// chat "still answering" for seconds, refusing a shared chat's next question.
/// Keep the 16k floor for hosted providers and use the lower 6k floor only on
/// local/private servers (where 8k–32k windows are common and models.dev is
/// never fetched).
pub fn worth_checking(context_tokens: i64, base_url: &str) -> bool {
    let floor = if crate::llm::context_window::is_private_host(base_url) {
        MIN_COMPACT_WINDOW - reserve_for(MIN_COMPACT_WINDOW)
    } else {
        RESERVE_TOKENS
    };
    context_tokens >= floor
}

/// Whether `context_tokens` — the last request's measured or estimated prompt
/// size — is past the point where the next turn risks overflowing.
pub fn should_compact(context_tokens: i64, window: Option<i64>) -> bool {
    let Some(window) = window else { return false };
    window >= MIN_COMPACT_WINDOW && context_tokens >= window - reserve_for(window)
}

/// Whether a provider error is the request being too long for the model.
/// Wording varies by server — OpenAI, vLLM, llama.cpp, LM Studio, Ollama and
/// Anthropic-compatible shims all say it differently — so this is a phrase
/// list, kept short and lower-case.
pub fn is_context_overflow(error: &str) -> bool {
    let e = error.to_lowercase();
    [
        "context length",
        "context_length",
        "context size",
        "n_ctx", // LM Studio: "Cannot truncate prompt with n_keep (X) >= n_ctx (Y)"
        "input token count",
        "context window",
        "maximum context",
        "too many tokens",
        "prompt is too long",
        "prompt too long",
        "input is too long",
        "reduce the length",
        "exceeds the limit",
        "request too large",
        "maximum prompt length",       // Grok
        "exceeded model token limit",  // Kimi
        "input token length too long", // Kimi
        "prompt exceeds max length",   // GLM
    ]
    .iter()
    .any(|p| e.contains(p))
}

/// How a chat was brought back under its window.
pub enum Condensed {
    /// Smart compaction was enough — no model call (0.18).
    Trimmed(i64),
    /// A model-written summary now stands in for this many messages.
    Summarized(i64),
}

/// Harness-driven condensing after a turn (0.18): the free rewrite first, and
/// a summary — a full-context request — only when trimming was not enough,
/// and not after a turn a guest pays: the summary would be made with the host's key.
/// `None` when neither changed anything.
pub async fn condense(
    db: &SqlitePool,
    http: &reqwest::Client,
    chat_id: &str,
    zone: &crate::db::models::Zone,
    provider: &crate::db::models::Provider,
    context_tokens: i64,
    window: Option<i64>,
) -> AppResult<Option<Condensed>> {
    use crate::tools::smart_compact as smart;
    let cpt = crate::llm::tokens::chars_per_token(db, &zone.model).await;
    let before = smart::saved_tokens(db, chat_id, cpt).await;
    let only_trim = crate::remote::share::on_own_key(chat_id);
    if let Some(n) = smart::compact(db, chat_id, smart::DEFAULT_KEEP_RECENT).await? {
        let freed = smart::saved_tokens(db, chat_id, cpt).await - before;
        if only_trim || !should_compact(context_tokens - freed, window) {
            return Ok(Some(Condensed::Trimmed(n)));
        }
    }
    if only_trim {
        return Ok(None);
    }
    // Only pay for a summary when the unsummarised conversation itself is large
    // enough to gain meaningful room; otherwise a big system prompt + tool list
    // on an 8k–16k window would re-summarise after every single turn.
    let unsummarised = unsummarised_tokens(db, chat_id, cpt).await;
    if unsummarised < min_history_to_summarise(window) {
        return Ok(None);
    }
    Ok(auto_compact_for_window(db, http, chat_id, zone, provider, window).await?.map(Condensed::Summarized))
}

fn min_history_to_summarise(window: Option<i64>) -> i64 {
    window.map(|w| reserve_for(w).max(2_048)).unwrap_or(4_096)
}

async fn unsummarised_tokens(db: &SqlitePool, chat_id: &str, cpt: f64) -> i64 {
    let through = compacted_prefix(db, chat_id).await.map(|(_, t)| t);
    let rows: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT content, tool_calls FROM messages
         WHERE chat_id = ?1 AND zone_id IS NULL
           AND (?2 IS NULL OR created_at > ?2)",
    )
    .bind(chat_id)
    .bind(through)
    .fetch_all(db)
    .await
    .unwrap_or_default();
    let chars: crate::llm::tokens::Chars = rows.iter().flat_map(|(c, tc)| [Some(c.as_str()), tc.as_deref()]).flatten().map(crate::llm::tokens::Chars::of).sum();
    chars.tokens(cpt)
}

/// The summarisation instruction. pi's template: structured, and explicit that
/// exact names, paths and error text must survive.
const SUMMARY_INSTRUCTION: &str = "The conversation above is being condensed so it fits in your \
context window. Write the summary that will stand in for it from the next turn on. Use these \
sections:\n\n\
## Goal\nWhat the user is trying to get done, in their terms.\n\n\
## Decisions and constraints\nEverything agreed or ruled out, with the reason.\n\n\
## Established facts\nWhat has been found out — exact file paths, function names, commands, \
version numbers, error messages, verbatim.\n\n\
## Done\nWhat has been changed or produced, and where.\n\n\
## Outstanding\nWhat is still to do, in order, and any open questions.\n\n\
If the conversation already opens with a summary from an earlier condensation, fold it in \
rather than dropping it. Be thorough — this is all you will retain. Reply with the summary \
only.";

/// Harness-driven compaction (0.18): condense the chat from outside the turn,
/// the way pi and opencode do, rather than waiting for the model to decide to
/// call `compact_context`. Runs after a turn whose last request was within
/// [`RESERVE_TOKENS`] of the window. One extra request, no tools, plain text.
///
/// Returns how many messages the summary now stands in for, or `None` when
/// nothing was stored (the model produced nothing usable).
///
/// A chat that is itself too long for the request (it moved to a model with a smaller window) is condensed from its older
/// end, each summary folded into the next, until the whole of it is covered.
pub async fn auto_compact(
    db: &SqlitePool,
    http: &reqwest::Client,
    chat_id: &str,
    zone: &crate::db::models::Zone,
    provider: &crate::db::models::Provider,
) -> AppResult<Option<i64>> {
    auto_compact_for_window(db, http, chat_id, zone, provider, None).await
}

async fn auto_compact_for_window(
    db: &SqlitePool,
    http: &reqwest::Client,
    chat_id: &str,
    zone: &crate::db::models::Zone,
    provider: &crate::db::models::Provider,
    window: Option<i64>,
) -> AppResult<Option<i64>> {
    let (mut upto, mut stored) = (None, None);
    loop {
        let covered = compacted_prefix(db, chat_id).await.map(|(_, t)| t);
        let e = match summarise(db, http, chat_id, zone, provider, upto, window).await {
            Ok(Some(n)) => {
                stored = Some(n);
                // A part that ends on a stopped call covers nothing new: asking on would pay for the same one for ever.
                if upto.take().is_none() || compacted_prefix(db, chat_id).await.map(|(_, t)| t) <= covered {
                    return Ok(stored);
                }
                continue;
            }
            Ok(None) => return Ok(stored),
            Err(e) => e,
        };
        upto = if is_context_overflow(&e.to_string()) { older_half(db, chat_id, upto).await } else { None };
        if upto.is_none() {
            return stored.map(Some).ok_or(e);
        }
    }
}

/// The message to summarise up to when everything up to `upto` was too much: the middle one of those not summarised yet,
/// never between a call and its results. `None` when there is nothing to leave out.
async fn older_half(db: &SqlitePool, chat_id: &str, upto: Option<i64>) -> Option<i64> {
    let through = compacted_prefix(db, chat_id).await.map(|(_, t)| t);
    let cuts: Vec<i64> = sqlx::query_scalar(
        "SELECT created_at FROM (SELECT created_at, LEAD(role) OVER (ORDER BY created_at) AS next
                                   FROM messages WHERE chat_id = ?1 AND zone_id IS NULL)
          WHERE next != 'tool' AND (?2 IS NULL OR created_at > ?2) AND (?3 IS NULL OR created_at < ?3) ORDER BY created_at",
    )
    .bind(chat_id)
    .bind(through)
    .bind(upto)
    .fetch_all(db)
    .await
    .ok()?;
    cuts.get(cuts.len().saturating_sub(1) / 2).copied()
}

/// One summary of the chat, up to the message at `upto` when given.
async fn summarise(
    db: &SqlitePool,
    http: &reqwest::Client,
    chat_id: &str,
    zone: &crate::db::models::Zone,
    provider: &crate::db::models::Provider,
    upto: Option<i64>,
    window: Option<i64>,
) -> AppResult<Option<i64>> {
    use crate::llm::types::{ChatMessage, ChatRequest, MessageContent};

    crate::remote::share::refuse_cli(db, chat_id, &provider.base_url).await?;
    // From the whole history even on a guest's turn: it stands in for it on the host's (and is never given to a guest's).
    let mut messages = crate::commands::messages::history_for(db, chat_id, zone, None, None, upto).await?;
    messages.push(ChatMessage {
        role: "user".into(),
        content: Some(MessageContent::Text(SUMMARY_INSTRUCTION.into())),
        tool_calls: None,
        tool_call_id: None,
        name: None,
        reasoning_content: None,
    });
    let summary_cap = window.map(|w| reserve_for(w).clamp(1_000, 4_000)).unwrap_or(4_000);
    let req = ChatRequest {
        model: zone.model.clone(),
        messages,
        temperature: Some(0.2),
        max_tokens: Some(summary_cap),
        top_p: None,
        tools: None,
        tool_choice: None,
        reasoning_effort: None,
        chat_template_kwargs: None,
        thinking_extra: Default::default(),
        thinking_ask: None,
        stream_options: None,
        stream: false,
    };
    let cpt = crate::llm::tokens::chars_per_token(db, &req.model).await;
    let measure = crate::llm::tokens::measure_request(&req, cpt);
    // The user's own server would refuse this, or leave the oldest out of the summary and say nothing. What it counted
    // before may have been cut short too, so that isn't trusted to make this one smaller.
    let size = crate::llm::tokens::measure_request(&req, cpt.min(crate::llm::tokens::DEFAULT_CHARS_PER_TOKEN)).input_tokens;
    if crate::llm::context_window::loaded(&provider.base_url, &zone.model).is_some_and(|w| size > w.tokens * 3 / 4) {
        return Err(crate::error::AppError::Provider(format!("This chat is longer than the context window {} is loaded with.", zone.model)));
    }
    let client = crate::llm::client::LlmClient::new(http, &provider.base_url, provider.api_key.as_deref()).waits_for_load();
    let resp = client.chat_completion(&req).await?;
    crate::llm::tokens::record_request(db, chat_id, &provider.id, &zone.model, &measure, resp.usage.as_ref()).await;

    let text = resp
        .choices
        .first()
        .and_then(|c| match &c.message.content {
            Some(MessageContent::Text(s)) => Some(s.clone()),
            Some(MessageContent::Parts(parts)) => Some(
                parts
                    .iter()
                    .filter_map(|p| match p {
                        crate::llm::types::ContentPart::Text { text } => Some(text.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            None => None,
        })
        .unwrap_or_default();
    let summary = crate::llm::thinking::strip_thinking_of_reply(&text);
    let summary = summary.trim();
    if summary.len() < MIN_SUMMARY_CHARS {
        tracing::warn!("auto-compaction of {chat_id} produced no usable summary");
        return Ok(None);
    }
    store_summary(db, chat_id, summary, upto).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;

    async fn pool_with_chat() -> sqlx::SqlitePool {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c1','t',0,0)")
            .execute(&pool)
            .await
            .unwrap();
        pool
    }

    async fn insert(pool: &sqlx::SqlitePool, id: &str, role: &str, calls: Option<&str>, at: i64) {
        sqlx::query(
            "INSERT INTO messages (id, chat_id, role, content, tool_calls, created_at)
             VALUES (?1, 'c1', ?2, '[]', ?3, ?4)",
        )
        .bind(id)
        .bind(role)
        .bind(calls)
        .bind(at)
        .execute(pool)
        .await
        .unwrap();
    }

    /// T464: it was written in seconds, so a chat just summed up fell to the end of the list, dated January 1970.
    #[tokio::test]
    async fn a_chat_that_was_summed_up_keeps_its_place_in_the_list() {
        let pool = pool_with_chat().await;
        insert(&pool, "m1", "user", None, 1).await;
        store_summary(&pool, "c1", "They agreed on the fence.", None).await.unwrap();
        let at: i64 = sqlx::query_scalar("SELECT updated_at FROM chats WHERE id = 'c1'").fetch_one(&pool).await.unwrap();
        assert!((crate::commands::now_ts() - at).abs() < 60_000, "{at}");
    }

    #[tokio::test]
    async fn after_a_turn_a_guest_pays_no_summary_is_made_with_the_hosts_key() {
        use crate::remote::share::{GuestRef, GuestTurn};
        let pool = pool_with_chat().await;
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('c-pays','t',0,0)").execute(&pool).await.unwrap();
        // Nothing listens at the provider's address: asking it for a summary would be an error.
        let provider = crate::db::models::Provider { id: "p".into(), name: "P".into(), base_url: "http://127.0.0.1:1/v1".into(), api_key: Some("host-key".into()), default_model: None, created_at: 0, max_parallel: None, updated_at: 0 };
        let zone = crate::commands::messages::quick_zone(&provider, "m".into());
        let _turn = GuestTurn::enter("c-pays", Some(&GuestRef { id: "g".into(), name: "Gina".into(), icon: None, own_key: Some("p".into()) }));
        let done = condense(&pool, &reqwest::Client::new(), "c-pays", &zone, &provider, 99_000, Some(100_000)).await;
        assert!(matches!(done, Ok(None)));
    }

    /// A command-line agent sums up nothing that others have a say in.
    #[tokio::test]
    async fn a_joined_boards_chat_is_not_summed_up_by_a_command_line_agent() {
        let pool = pool_with_chat().await;
        for (i, role) in ["user", "assistant", "user", "assistant"].iter().enumerate() {
            sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES (?1, 'c1', ?2, '[{\"type\":\"text\",\"text\":\"hi\"}]', ?3)").bind(format!("m{i}")).bind(role).bind(i as i64).execute(&pool).await.unwrap();
        }
        sqlx::query("INSERT INTO boards (id, title, created_at, updated_at) VALUES ('b', 'Plan', 0, 0)").execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO joined_boards (board_id, host, guest_id, name, chat_id, created_at) VALUES ('b', 'http://127.0.0.1:9', 'g', 'Ben', 'c1', 0)").execute(&pool).await.unwrap();
        let provider = crate::db::models::Provider { id: "p".into(), name: "P".into(), base_url: "cli://claude".into(), api_key: None, default_model: None, created_at: 0, max_parallel: None, updated_at: 0 };
        let zone = crate::commands::messages::quick_zone(&provider, "m".into());
        let e = auto_compact(&pool, &reqwest::Client::new(), "c1", &zone, &provider).await.unwrap_err().to_string();
        assert!(e.contains(crate::remote::share::CLI_REFUSAL_JOINED), "{e}");
    }

    /// The cutoff must not land on the assistant message carrying this very
    /// call. That message is already on disk when the tool runs — it is written
    /// before its tools execute — while the result answering it is written a few
    /// milliseconds later. A cutoff of "the newest message right now" therefore
    /// dropped the call and kept its answer, and the provider rejected every
    /// later turn in the chat with "Messages with role 'tool' must be a response
    /// to a preceding message with 'tool_calls'".
    #[tokio::test]
    async fn the_cutoff_never_splits_the_turn_that_compacts() {
        let pool = pool_with_chat().await;
        let calls = r#"[{"id":"call_1","type":"function","function":{"name":"compact_context","arguments":"{}"}}]"#;
        insert(&pool, "m1", "user", None, 100).await;
        insert(&pool, "m2", "assistant", Some(calls), 200).await;
        insert(&pool, "m3", "tool", None, 300).await;
        insert(&pool, "m4", "assistant", None, 400).await;
        insert(&pool, "m5", "user", None, 500).await;
        // …and the turn now in flight: its result does not exist yet.
        insert(&pool, "m6", "assistant", Some(calls), 600).await;

        let summary = "x".repeat(super::MIN_SUMMARY_CHARS + 1);
        let out = super::run(&serde_json::json!({ "summary": summary }), &pool, "c1")
            .await
            .unwrap();
        assert!(out.contains("\"ok\":true"), "{out}");

        let cutoff: i64 =
            sqlx::query_scalar("SELECT context_summary_through FROM chats WHERE id = 'c1'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(cutoff, 500, "the cutoff must stop at the last message before the live turn");

        // What the next turn's history keeps: the compacting turn, whole.
        let kept: Vec<String> = sqlx::query_scalar(
            "SELECT id FROM messages WHERE created_at > ?1 ORDER BY created_at",
        )
        .bind(cutoff)
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(kept, ["m6"], "the call that compacted must survive to answer its own result");
    }

    /// A server that refuses a request over `window` bytes of messages, as a small model does, and otherwise answers with
    /// a summary that says what it was shown.
    async fn small_model(window: usize) -> crate::db::models::Provider {
        let app = axum::Router::new().route("/v1/chat/completions", axum::routing::post(move |axum::Json(b): axum::Json<serde_json::Value>| async move {
            let said = b["messages"].to_string();
            if said.len() > window {
                return (axum::http::StatusCode::BAD_REQUEST, axum::Json(serde_json::json!({ "error": { "message": "This model's maximum context length is exceeded" } })));
            }
            let seen: Vec<&str> = said.split(|c: char| !c.is_alphanumeric()).filter(|w| w.starts_with("fact")).collect();
            let text = format!("{} {}", seen.join(" "), "-".repeat(100));
            (axum::http::StatusCode::OK, axum::Json(serde_json::json!({ "choices": [{ "message": { "role": "assistant", "content": text }, "finish_reason": "stop" }] })))
        }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}/v1", l.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(l, app).await });
        crate::db::models::Provider { id: "p".into(), name: "P".into(), base_url, api_key: None, default_model: None, created_at: 0, max_parallel: None, updated_at: 0 }
    }

    async fn say(pool: &sqlx::SqlitePool, at: i64, role: &str, text: &str) {
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('s' || ?1, 'c1', ?2, ?3, ?1)")
            .bind(at)
            .bind(role)
            .bind(serde_json::json!([{ "type": "text", "text": text }]).to_string())
            .execute(pool)
            .await
            .unwrap();
    }

    async fn sent(pool: &sqlx::SqlitePool, zone: &crate::db::models::Zone) -> String {
        serde_json::to_string(&crate::commands::messages::history_for(pool, "c1", zone, None, None, None).await.unwrap()).unwrap()
    }

    /// Refused as too long on the message just sent: the summary stands in for what came before it, and the message itself
    /// is still there to be answered.
    #[tokio::test]
    async fn the_message_waiting_for_an_answer_outlives_the_condensing() {
        let pool = pool_with_chat().await;
        say(&pool, 1, "user", "fact1").await;
        say(&pool, 2, "assistant", "fact2").await;
        say(&pool, 3, "user", "Why is the sky blue?").await;
        let provider = small_model(100_000).await;
        let zone = crate::commands::messages::quick_zone(&provider, "m".into());
        auto_compact(&pool, &reqwest::Client::new(), "c1", &zone, &provider).await.unwrap().unwrap();
        let now = sent(&pool, &zone).await;
        assert!(now.contains(r#""role":"user","content":"Why is the sky blue?""#) && now.contains("fact1 fact2 "), "{now}");
        assert!(now.starts_with(r#"[{"role":"system""#) && now.matches(r#""role":"system""#).count() <= 1, "some models' templates refuse a second: {now}");
        // Answered, and the next one asked: the old question is in the summary alone.
        say(&pool, 4, "assistant", "Scattering.").await;
        say(&pool, 5, "user", "And at dusk?").await;
        let now = sent(&pool, &zone).await;
        assert!(!now.contains(r#""content":"Why is"#) && now.contains("And at dusk?") && now.contains("Scattering."), "{now}");
    }

    /// The chat moved to a model with a smaller window: the whole of it doesn't fit in the request for its summary either.
    #[tokio::test]
    async fn a_chat_too_long_to_be_summarised_at_once_is_summarised_in_parts() {
        let pool = pool_with_chat().await;
        for i in 1..=20 {
            say(&pool, i, if i % 2 == 1 { "user" } else { "assistant" }, &format!("fact{i} {}", "x".repeat(1_000))).await;
        }
        let provider = small_model(9_000).await;
        let zone = crate::commands::messages::quick_zone(&provider, "m".into());
        auto_compact(&pool, &reqwest::Client::new(), "c1", &zone, &provider).await.expect("not refused").unwrap();
        let now = sent(&pool, &zone).await;
        assert!((1..=20).all(|i| now.contains(&format!("fact{i} "))) && now.len() < 9_000, "nothing left out: {now}");
    }

    /// The last message alone is too long, and before it stands a call that was stopped, which no summary may end on: there is
    /// nothing more to gain, so it must not go on paying for the same summary.
    #[tokio::test]
    async fn condensing_in_parts_ends_when_a_part_gains_nothing() {
        let pool = pool_with_chat().await;
        say(&pool, 1, "user", "fact1").await;
        say(&pool, 2, "assistant", "fact2").await;
        sqlx::query(r#"UPDATE messages SET tool_calls = '[{"id":"x","type":"function","function":{"name":"bash","arguments":"{}"}}]' WHERE id = 's2'"#).execute(&pool).await.unwrap();
        say(&pool, 3, "user", &"x".repeat(20_000)).await;
        let provider = small_model(9_000).await;
        let zone = crate::commands::messages::quick_zone(&provider, "m".into());
        let http = reqwest::Client::new();
        let ended = tokio::time::timeout(std::time::Duration::from_secs(10), auto_compact(&pool, &http, "c1", &zone, &provider)).await;
        assert!(ended.expect("it ends").unwrap().is_some());
    }

    #[test]
    fn compaction_triggers_inside_the_reserve_and_never_with_the_window_off() {
        let local = "http://127.0.0.1:11434/v1";
        let hosted = "https://api.openai.com/v1";
        // The cheap pre-check never hides a context that should compact on a local server.
        for w in [4_096, 8_192, 16_384, 20_000, 32_768, 128_000, 1_000_000] {
            for c in (0..=w + 5_000).step_by(1_000) {
                assert!(!should_compact(c, Some(w)) || worth_checking(c, local), "{c} of {w}");
            }
        }
        assert!(!worth_checking(2_000, local));
        assert!(!worth_checking(6_000, local));
        assert!(worth_checking(6_144, local));
        // Hosted providers keep the 16k floor so short chats never trigger a slow catalogue lookup.
        assert!(!worth_checking(10_000, hosted));
        assert!(!worth_checking(16_000, hosted));
        assert!(worth_checking(RESERVE_TOKENS, hosted));
        assert!(!should_compact(200_000, None));
        assert!(!should_compact(100_000, Some(128_000)));
        assert!(should_compact(128_000 - RESERVE_TOKENS, Some(128_000)));
        assert!(should_compact(140_000, Some(128_000)));
        // 32k, 16k, and 8k windows compact with a scaled quarter-window reserve.
        assert!(!should_compact(24_000, Some(32_768)));
        assert!(should_compact(24_576, Some(32_768)));
        assert!(!should_compact(12_000, Some(16_384)));
        assert!(should_compact(12_288, Some(16_384)));
        assert!(should_compact(6_144, Some(8_192)));
        // A window below MIN_COMPACT_WINDOW cannot fit a useful summary.
        assert!(!should_compact(4_000, Some(4_096)));
        assert!(!should_compact(7_000, Some(6_000)));
    }

    #[tokio::test]
    async fn condense_does_not_loop_when_nothing_new_landed_since_last_summary() {
        let pool = pool_with_chat().await;
        say(&pool, 1, "user", &format!("fact1 {}", "a".repeat(12_000))).await;
        say(&pool, 2, "assistant", &format!("fact2 {}", "b".repeat(12_000))).await;
        let provider = small_model(100_000).await;
        let zone = crate::commands::messages::quick_zone(&provider, "m".into());
        let http = reqwest::Client::new();
        let first = condense(&pool, &http, "c1", &zone, &provider, 13_000, Some(16_384)).await.unwrap();
        assert!(matches!(first, Some(Condensed::Summarized(_))));
        // Calling condense again with no new messages (or just one short reply) must not call the model again.
        say(&pool, 3, "user", "thanks").await;
        say(&pool, 4, "assistant", "you're welcome").await;
        let dead = crate::db::models::Provider { base_url: "http://127.0.0.1:1/v1".into(), ..provider };
        let second = condense(&pool, &http, "c1", &zone, &dead, 13_000, Some(16_384)).await.unwrap();
        assert!(second.is_none());
    }

    /// T462: 6,000 characters of Japanese are about 6,000 tokens, not 1,500: worth summing up before the chat is too long.
    #[tokio::test]
    async fn a_japanese_chat_is_summed_up_before_it_is_too_long() {
        let pool = pool_with_chat().await;
        say(&pool, 1, "user", &"会議の決定事項".repeat(430)).await;
        say(&pool, 2, "assistant", &"会議の決定事項".repeat(430)).await;
        let provider = small_model(100_000).await;
        let zone = crate::commands::messages::quick_zone(&provider, "m".into());
        let done = condense(&pool, &reqwest::Client::new(), "c1", &zone, &provider, 13_000, Some(16_384)).await.unwrap();
        assert!(matches!(done, Some(Condensed::Summarized(_))));
    }

    #[tokio::test]
    async fn condense_skips_summary_when_fixed_prompt_dominates_small_window() {
        let pool = pool_with_chat().await;
        // Short conversation (~100 tokens), even though context_tokens (12,500) is past the 16k threshold
        // because of a large fixed system prompt and tool definitions.
        say(&pool, 1, "user", "hello").await;
        say(&pool, 2, "assistant", "hi there, how can I help?").await;
        let dead = crate::db::models::Provider {
            id: "p".into(),
            name: "P".into(),
            base_url: "http://127.0.0.1:1/v1".into(),
            api_key: None,
            default_model: None,
            created_at: 0,
            max_parallel: None,
            updated_at: 0,
        };
        let zone = crate::commands::messages::quick_zone(&dead, "m".into());
        let http = reqwest::Client::new();
        let res_16k = condense(&pool, &http, "c1", &zone, &dead, 12_500, Some(16_384)).await.unwrap();
        assert!(res_16k.is_none(), "must not summarise a ~100-token chat on a 16k window");
        let res_8k = condense(&pool, &http, "c1", &zone, &dead, 6_500, Some(8_192)).await.unwrap();
        assert!(res_8k.is_none(), "must not summarise a ~100-token chat on an 8k window");
    }

    #[test]
    fn overflow_errors_are_recognised_and_ordinary_ones_are_not() {
        assert!(is_context_overflow("This model's maximum context length is 32768 tokens. However, you requested 40011 tokens"));
        assert!(is_context_overflow("400: prompt is too long: 210000 tokens > 200000 maximum"));
        assert!(is_context_overflow("the request exceeds the model's context window"));
        assert!(is_context_overflow("request (16717 tokens) exceeds the available context size (16384 tokens), try increasing it"), "llama.cpp");
        assert!(is_context_overflow("Cannot truncate prompt with n_keep (9241) >= n_ctx (4096)"), "LM Studio");
        assert!(is_context_overflow("The input token count (131601) exceeds the maximum number of tokens allowed (131072)."), "Gemini");
        assert!(is_context_overflow("This model's maximum prompt length is 131072 but the request contains 136973 tokens."), "Grok");
        assert!(is_context_overflow("Invalid request: Your request exceeded model token limit: 262144"), "Kimi");
        assert!(is_context_overflow("Input token length too long"), "Kimi");
        assert!(is_context_overflow(r#"{"error":{"code":"1261","message":"Prompt exceeds max length"}}"#), "GLM");
        for not_too_long in [
            "429 rate_limit_reached_error: Organization-level TPM limit reached",
            "429 Too Many Requests: Rate limit reached for requests",
            "400 max_tokens is too large: 200000. This model supports at most 16384 completion tokens",
            "400 max_tokens exceeds max length for output",
            "413 Request Entity Too Large",
            "400 metadata.user_id exceeds max length",
        ] {
            assert!(!is_context_overflow(not_too_long), "{not_too_long}");
        }
        assert!(!is_context_overflow("401 Unauthorized"));
        assert!(!is_context_overflow("connection refused"));
    }
}
