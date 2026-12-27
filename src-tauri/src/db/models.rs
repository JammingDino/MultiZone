use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub api_key: Option<String>,
    /// Model used for "quick"/simple chats that aren't bound to a zone. Chosen
    /// alongside the provider during onboarding. None until set.
    pub default_model: Option<String>,
    pub created_at: i64,
    /// Requests at once that unattended runs may have open on this provider: None = by address
    /// (1 for a local or private one, else no limit), 0 = no limit, n = n. See `provider_queue`.
    #[sqlx(default)]
    pub max_parallel: Option<i64>,
    /// 0: not saved since the column came, or read by a query that leaves it out.
    #[sqlx(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Zone {
    pub id: String,
    pub name: String,
    pub provider_id: Option<String>,
    pub model: String,
    pub system_prompt: Option<String>,
    /// None = no override: the request omits `temperature` and the provider
    /// applies its own default. Stored in the `temperature_override` column.
    pub temperature: Option<f64>,
    pub max_tokens: Option<i64>,
    pub top_p: Option<f64>,
    /// JSON array of tool IDs
    pub tools_enabled: String,
    /// JSON object of per-tool config
    pub tool_config: String,
    pub thinking_enabled: bool,
    /// How hard to think when thinking is on: a rung of `llm::thinking::LADDER`.
    /// What that becomes on the wire depends on the model (0.17.9) — see
    /// `llm::thinking::controls_with`.
    pub thinking_effort: String,
    /// If false, inline thinking blocks (`<think>…</think>` and variants) in
    /// assistant content are stripped before this message is fed back to the
    /// model on subsequent turns. Off by default to keep context tight.
    pub include_thinking_in_context: bool,
    /// Lucide icon name (e.g. "Brain", "Bot"). None = default.
    pub icon: Option<String>,
    /// Hex accent color (e.g. "#3b82f6"). None = use global accent.
    pub accent_color: Option<String>,
    /// Response Leader: a zone configured to coordinate sub-agents. When true,
    /// the engine injects an orchestration preamble (listing the session's
    /// sub-agent roster) and the library/editor show a leader indicator.
    pub is_leader: bool,
    /// Another zone to answer with when this one's provider will not serve the
    /// request (0.14.1). Usually the same role pointed at a different provider.
    /// Used once per turn — a fallback whose own provider is also down is a
    /// dead run either way, and chaining them would hide that.
    pub fallback_zone_id: Option<String>,
    /// This zone's approval overrides as JSON (0.14.2), or `None` to inherit the
    /// global policy entirely. See [`crate::approvals`] for the shape — a scout
    /// that only reads, an implementer that may edit, and neither of them
    /// holding unreviewed shell.
    pub approvals: Option<String>,
    /// The library entry this zone was installed from (0.23.2), so the link
    /// survives a rename. None for a zone made by hand or installed earlier.
    #[serde(default)]
    pub library_entry_id: Option<String>,
    /// The one chat this zone belongs to (`chats::set_models`): left out of every
    /// list of zones until the user keeps it. None for an ordinary zone.
    #[serde(default)]
    pub chat_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// The column list every `SELECT … FROM zones` uses.
///
/// One definition, next to the struct it has to match, because four copies of
/// it drifted: the API's had been missing `is_leader` since the field was
/// added, so `GET /api/zones` failed to map a row and answered with an error —
/// silently, since nothing in the app reads that route. `sqlx::query_as`
/// requires every field, so a copy that falls behind does not fail to compile,
/// it fails at runtime, in whichever path nobody happens to be watching.
pub const ZONE_COLS: &str = "id, name, provider_id, model, system_prompt,
    temperature_override AS temperature, max_tokens, top_p,
    tools_enabled, tool_config, thinking_enabled, thinking_effort, include_thinking_in_context,
    icon, accent_color, is_leader, fallback_zone_id, approvals, library_entry_id, chat_id, created_at, updated_at";

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub zone_id: Option<String>,
    pub project_id: Option<String>,
    pub project_context_enabled: bool,
    /// Per-chat opt-in for project knowledge (RAG). When true and the chat's
    /// project has a non-empty index, the `search_knowledge` tool is offered.
    pub knowledge_enabled: bool,
    /// Per-chat override for how perspective zones run: `Some("sequential")`,
    /// `Some("parallel")`, or `None` to inherit the global app setting.
    pub perspective_mode: Option<String>,
    /// `Some("columns")` lays this chat's answers out side by side whatever the
    /// `zoneLayout` setting says; `None` follows the setting.
    pub zone_layout: Option<String>,
    /// When true, a router model picks the best zone to answer each turn
    /// (Smart chat). `zone_id` stays NULL while this is on.
    pub smart_routing: bool,
    /// Set on chats created via "Branch from here" — the chat this was forked
    /// from. Null for ordinary chats. Cleared to NULL if the parent is deleted.
    pub parent_chat_id: Option<String>,
    /// The message in the parent that this branch was forked at (history was
    /// copied up to and including it). Null for ordinary chats.
    pub branched_from_message_id: Option<String>,
    /// Set on subchats — the zone that spawned and drives this chat. A child
    /// chat with this set is a subchat (vs. a branch, which sets
    /// `branched_from_message_id` instead). Subchats are read-only from the
    /// user's perspective. Cleared to NULL if the owning zone is deleted.
    pub initiated_by_zone_id: Option<String>,
    /// Context compaction (0.9.3): the model's summary of this chat's older
    /// turns, written by `compact_context`. When set, every message created at
    /// or before `context_summary_through` is replaced by this summary in the
    /// history sent to the model. The messages themselves are never deleted —
    /// they stay in the DB and on screen.
    pub context_summary: Option<String>,
    pub context_summary_through: Option<i64>,
    /// Plan mode (0.12.0): while true, every mutating tool is withheld from
    /// this chat's requests and the model's job is to propose a plan the user
    /// approves. Cleared when a plan is approved, or by the user.
    pub plan_mode: bool,
    /// This chat's own `planEntry` (0.22.1): 'auto' | 'ask' | 'manual', or
    /// `None` to inherit the project's and then the app's.
    pub plan_entry: Option<String>,
    /// This session's own spend ceiling in billed tokens (0.14.4), or `None` to
    /// use the global default. `Some(0)` is a real answer meaning *no limit* —
    /// which is why this is an `Option` rather than a plain `0`-means-unset.
    ///
    /// Read from and written to the session root, since spend is counted across
    /// a chat and every sub-agent under it.
    pub spend_limit: Option<i64>,
    /// Rolling context limit in tokens (0.18). `None` inherits the global
    /// default, `Some(0)` is off. See `tools::rolling`.
    pub rolling_context_tokens: Option<i64>,
    /// Chat lock (0.20): `None`, `"chat"` (its own password) or `"app"` (the
    /// app password). Only the kind — the hash is never part of this row. A
    /// branch or sub-agent chat is also covered by its parent's lock; see
    /// `chat_lock`.
    pub lock_kind: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    /// When it was pinned to the top of the sidebar's Recent list; null: it isn't.
    pub pinned_at: Option<i64>,
    /// When it was archived; null: it is in the lists.
    pub archived_at: Option<i64>,
    /// A plan waits for the user's approval. Only the chat list reads it (the sidebar's and Home's "needs you").
    #[sqlx(default)]
    #[serde(default)]
    pub plan_waiting: bool,
    /// A sub-agent's latest turn ended badly: `"failed"` or `"stopped"`. Only the chat list reads it.
    #[sqlx(default)]
    #[serde(default)]
    pub agent_ended: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    pub accent_color: Option<String>,
    pub default_zone_id: Option<String>,
    pub context_snippet: Option<String>,
    /// Local filesystem directory the project is rooted at. Filesystem tools
    /// run relative to (and are scoped within) this directory when set.
    pub directory: Option<String>,
    /// When true, new chats created inside this project start with project
    /// context enabled automatically.
    pub default_context_enabled: bool,
    /// Commands run against this project's tree once a turn's edits have landed
    /// (0.14.5), so "the implementer thinks it is done" becomes evidence. None
    /// or empty means the project has none, and none are inferred.
    pub lint_command: Option<String>,
    pub test_command: Option<String>,
    /// Knowledge (RAG) embedding config, bound to the index. The provider+model
    /// define the vector space; `kb_dimensions` is the embedding length captured
    /// at index time. `kb_indexed_at` is the last successful index (None if the
    /// project has never been indexed).
    pub kb_provider_id: Option<String>,
    pub kb_embedding_model: Option<String>,
    pub kb_dimensions: Option<i64>,
    pub kb_indexed_at: Option<i64>,
    /// Per-project override for whether new chats start with knowledge enabled.
    /// None = inherit the global `knowledgeDefaultEnabled` setting.
    pub kb_default_enabled: Option<bool>,
    /// A project for learning its sources rather than working on them: chats
    /// answer only from them, and get the study tools (see `study`).
    pub study_mode: bool,
    /// Approval overrides for every chat in the project, as JSON: the zone
    /// `approvals` shape plus an optional `planEntry`. Applied between the
    /// global policy and the zone's own. None = inherit.
    pub approvals: Option<String>,
    /// Session token ceiling for chats here without their own. None = the
    /// global default, 0 = unmetered.
    pub spend_limit: Option<i64>,
    /// The reviewer for chats here (0.24), as JSON `{enabled, providerId?,
    /// model?}`. None = inherit app_settings `reviewDefault` (off by default).
    pub review: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    /// When it was archived; null: it is in the lists.
    pub archived_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Tag {
    pub id: String,
    pub name: String,
    pub color: Option<String>,
    pub context_snippet: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Joined row: tag info + per-chat context toggle.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ChatTagEntry {
    pub tag_id: String,
    pub name: String,
    pub color: Option<String>,
    pub context_snippet: Option<String>,
    pub context_enabled: bool,
}

/// A flat chat↔tag link for the sidebar — every chat's tags in one query so
/// chips and tag-filtering don't need a per-chat round trip.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ChatTagLink {
    pub chat_id: String,
    pub tag_id: String,
    pub name: String,
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ChatZone {
    pub chat_id: String,
    pub zone_id: String,
}

/// A node in a chat's sub-agent call tree (0.6.1 stack tracer). One row per
/// subchat descended (recursively) from a root chat, carrying the answering
/// zone, the owning/spawning zone, the parent link, and the conversational
/// message count — enough for the UI to assemble the leader→sub-agent(→nested)
/// tree and show each node's transcript on demand.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct SubchatNode {
    pub id: String,
    pub title: String,
    /// The zone that answers in this subchat (the sub-agent).
    pub zone_id: Option<String>,
    /// The zone that spawned and drives this subchat (the caller/leader).
    pub initiated_by_zone_id: Option<String>,
    pub parent_chat_id: Option<String>,
    /// Count of primary (zone_id IS NULL) user/assistant turns in the subchat.
    pub message_count: i64,
    /// How many of this subchat's turns loop detection stopped (0.14.1). A
    /// background sub-agent is the case this exists for: nobody is watching its
    /// stream, so without a mark on its node in the tree the only trace is a
    /// wrap-up message inside a transcript nobody opened.
    pub runaway_count: i64,
    pub created_at: i64,
}

/// A global, on-demand instruction set (Anthropic Agent Skills model). The
/// `name` + `description` of every enabled skill is shown to agents that have
/// the skills tool; the agent loads `content` on demand via `load_skill`.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Skill {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub content: String,
    /// When true, the skill appears in the catalog offered to agents.
    pub enabled: bool,
    /// Set when a zone wrote this skill itself via `create_skill` (0.9.2); NULL
    /// when the user wrote it. Self-authored skills are created disabled and stay
    /// out of every catalog until the user reviews and enables them.
    pub authored_by_zone_id: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A model-managed memory entry. `scope` is "global" | "project" | "chat";
/// `scope_id` is the owning project/chat id (NULL for global).
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Memory {
    pub id: String,
    pub scope: String,
    pub scope_id: Option<String>,
    pub content: String,
    pub created_at: i64,
    pub updated_at: i64,
    /// Shown every turn rather than recalled by relevance (058).
    pub pinned: bool,
    /// 'user' | 'model'; NULL on rows from before 058 (read as 'model').
    pub source: Option<String>,
    /// The chat it was remembered in (064): hidden while that chat is locked.
    pub origin_chat_id: Option<String>,
    /// The topic it sits under, in the same scope; NULL at the top level (066).
    pub parent_id: Option<String>,
    /// Set on a topic, whose `content` is then its summary (066).
    pub title: Option<String>,
    /// A fact's 1-3 word title, when one was given (076).
    pub label: Option<String>,
    /// The title derived from the content when none was given; filled by the
    /// listing, not stored.
    #[sqlx(skip)]
    #[serde(default)]
    pub auto_label: Option<String>,
    /// On a topic: when a fact last moved out of it or was deleted (083), which
    /// makes its summary stale as a newer fact under it does.
    #[sqlx(default)]
    #[serde(default)]
    pub contents_changed_at: Option<i64>,
}

/// Per-zone, per-tool call counters (0.9.3). Surfaced in the zone editor so a
/// user can see which tools a zone actually reaches for — every tool in a zone's
/// set costs context on every turn, so an unused one is pure tax.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ToolUsage {
    pub zone_id: String,
    /// The function name the model called, e.g. "read".
    pub tool_name: String,
    pub calls: i64,
    pub errors: i64,
    pub last_used_at: i64,
}

/// A registered MCP (Model Context Protocol) server. `transport` is "stdio"
/// (spawn `command` as a local subprocess) or "sse" (connect to the remote
/// `url`). Connection status is runtime-only and not stored here.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct McpServer {
    pub id: String,
    pub name: String,
    pub transport: String,
    pub command: Option<String>,
    pub url: Option<String>,
    /// JSON object of environment variables for the stdio child process.
    pub env: Option<String>,
    /// JSON object of HTTP headers sent with every request on the sse/http
    /// transport — where an `Authorization: Bearer …` lives. Ignored by stdio.
    pub headers: Option<String>,
    /// The connector-catalog entry this server was installed from, if any.
    pub catalog_id: Option<String>,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A tool advertised by an MCP server, captured at connect time. `danger_level`
/// (0 safe / 1 moderate / 2 dangerous) is user-assigned and feeds the same
/// approval pipeline as built-in tools.
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct McpTool {
    pub id: String,
    pub server_id: String,
    pub name: String,
    pub description: Option<String>,
    /// JSON schema string describing the tool's input.
    pub input_schema: Option<String>,
    pub danger_level: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: String,
    pub chat_id: String,
    pub role: String,
    /// JSON array of content parts (text/image/etc)
    pub content: String,
    pub tool_calls: Option<String>,
    pub tool_call_id: Option<String>,
    /// Reasoning / thinking text emitted by the model, if any.
    pub reasoning: Option<String>,
    /// Non-null for perspective assistant messages; identifies the zone that
    /// produced this turn. Null for all primary-conversation messages.
    pub zone_id: Option<String>,
    /// Zone that answered this primary assistant message. Null for user/tool
    /// messages and for messages saved before migration 012.
    pub active_zone_id: Option<String>,
    /// True when the user hand-edited this message's content after it was saved.
    pub edited: bool,
    pub created_at: i64,
    /// Set on a zone's answer to another zone's `ask_zone`: `<asking zone
    /// id>.<unique>`. Groups that answer's steps apart from the zone's own reply.
    #[sqlx(default)]
    pub consult_id: Option<String>,
    /// The user asked for sub-agents on this message (`/agents` and the like,
    /// 0.24); regenerating it asks again.
    #[sqlx(default)]
    pub agents_asked: bool,
    /// A guest's name on their message in a shared chat (docs/LIVE_SHARING.md);
    /// `None` is the host.
    #[sqlx(default)]
    pub author: Option<String>,
    /// That guest's id (names repeat) and icon, as they were when it was sent.
    #[sqlx(default)]
    pub author_id: Option<String>,
    #[sqlx(default)]
    pub author_icon: Option<String>,
    /// JSON list of the ids of the memories recalled for this answer's turn. The owner's alone.
    #[sqlx(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recalled_memories: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub id: String,
    pub message_id: Option<String>,
    pub chat_id: Option<String>,
    pub file_name: String,
    pub file_type: String,
    pub storage_path: String,
    pub content: Option<String>,
    pub page_count: Option<i64>,
    pub created_at: i64,
}
