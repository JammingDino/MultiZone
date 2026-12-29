pub mod datetime;
// Hound-based searching tools — https://github.com/dondai1234/master-fetch
pub mod web_util;
pub mod smart_search;
pub mod smart_fetch;
pub mod smart_crawl;
pub mod code_exec;
pub mod filesystem;
pub mod outputs;
pub mod render_graph;
pub mod ask_user;
pub mod tags;
pub mod zone;
pub mod shell;
pub mod memory;
pub mod skills;
pub mod knowledge;
pub mod subchat;
pub mod ask_zone;
pub mod lead;
pub mod teamwork;
pub mod plan;
pub mod plan_mode;
pub mod http;
pub mod citations;
pub mod compact;
pub mod smart_compact;
pub mod rolling;
pub mod schedule;
pub mod context_usage;
pub mod wsl;
pub mod terminal;
pub mod app_control;
pub mod app_words;
pub mod study;
pub mod boards;
pub mod browser;
pub mod presets;
pub mod load_tools;
pub mod tool_search;

use crate::commands::messages::{EngineCtx, StreamSink};
use crate::error::AppResult;
use crate::llm::types::Tool;
use serde_json::Value;
use sqlx::SqlitePool;

/// Theme palette resolved from the user's settings at request time. Currently
/// only consumed by `render_graph` so the model can pick colors readable
/// against the active background, but every tool gets it via [`ToolContext`].
#[derive(Debug, Clone)]
pub struct ThemePalette {
    pub mode: &'static str,
    pub background: String,
    pub panel: String,
    pub text: String,
    pub accent: String,
}

impl ThemePalette {
    fn base(mode: &'static str, accent: String) -> Self {
        let colors = if mode == "light" { crate::theme::LIGHT_BASE } else { crate::theme::DARK_BASE };
        // Indices follow `theme::COLOR_KEYS`: bg, panel, panelHover, border,
        // text, textMuted.
        Self {
            mode,
            background: colors[0].to_string(),
            panel: colors[1].to_string(),
            text: colors[4].to_string(),
            accent,
        }
    }

    pub fn dark(accent: String) -> Self {
        Self::base("dark", accent)
    }

    /// Read the palette actually on screen out of the theme blob the frontend
    /// store persists. Falls back to dark on any error.
    ///
    /// The per-mode overrides (`colorsDark` / `colorsLight`) are applied, not
    /// only the mode and accent: a user who has repainted their background is
    /// exactly the user for whom `render_graph`'s "pick colors readable against
    /// the background" guidance was describing the wrong background.
    pub fn from_settings_json(raw: Option<&str>) -> Self {
        let v: Value = raw
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or(Value::Null);
        let mode = if v.get("mode").and_then(|m| m.as_str()) == Some("light") { "light" } else { "dark" };
        let accent = v
            .get("accent")
            .and_then(|a| a.as_str())
            .unwrap_or("#4f9cf9")
            .to_string();
        let mut palette = Self::base(mode, accent);

        let overrides = v.get(if mode == "light" { "colorsLight" } else { "colorsDark" });
        let get = |key: &str| {
            overrides
                .and_then(|o| o.get(key))
                .and_then(|c| c.as_str())
                .map(str::to_string)
        };
        if let Some(c) = get("bg") { palette.background = c; }
        if let Some(c) = get("panel") { palette.panel = c; }
        if let Some(c) = get("text") { palette.text = c; }
        palette
    }
}

#[derive(Debug, Clone)]
pub struct ToolContext {
    pub theme: ThemePalette,
    /// The chat's working directory, when it has one. The file tools name it in
    /// their descriptions so the model writes a path that resolves on the first
    /// try instead of learning the shape from a scope error.
    pub project_dir: Option<String>,
    /// Whether the answering model accepts image input (0.9.13). A tool that can
    /// return an image only offers that option to a model that can receive one —
    /// otherwise the request fails at the provider, which the model reads as the
    /// tool being broken rather than as a capability it never had.
    pub vision_capable: bool,
}

impl Default for ToolContext {
    fn default() -> Self {
        Self {
            theme: ThemePalette::dark("#4f9cf9".to_string()),
            project_dir: None,
            vision_capable: true,
        }
    }
}

/// Identifier for a tool that can be enabled per-zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolId {
    DateTime,
    /// Hound-based multi-engine keyless search (https://github.com/dondai1234/master-fetch).
    SmartSearch,
    /// Hound-based HTTP-first page/PDF reader.
    SmartFetch,
    /// Hound-based shallow same-site crawl.
    SmartCrawl,
    CodeExec,
    FileSystem,
    RenderGraph,
    AskUser,
    ManageTags,
    SwitchZone,
    Shell,
    Memory,
    Skills,
    Subchat,
    PresentFile,
    /// 0.9.1 — move/rename, copy, delete, create folder.
    FileManage,
    /// 0.9.1 — find_files (by name) + search_file_text (by content).
    FileSearch,
    /// 0.9.3 — the model's own multi-step checklist.
    Plan,
    /// 0.9.3 — general HTTP call (API access), distinct from `extract`'s page read.
    HttpRequest,
    /// 0.9.3 — the model summarizes its own older turns when a chat grows long.
    Compact,
    /// 0.17.10 — the model reads its own context meter: what the next request
    /// carries, what the chat has spent, how full the window is.
    ContextUsage,
    /// 0.9.5 — run Linux commands in WSL, optionally in a shell that persists
    /// across calls so multi-step work can build up state.
    Wsl,
    /// 0.9.10 — file claims and a shared note board, so several sub-agents can
    /// edit one working tree at the same time without overwriting each other.
    Teamwork,
    /// 0.9.11 — terminals that keep running between calls, so an agent can start
    /// a server or a REPL and go on typing into it.
    Terminal,
    /// 0.11.0 — MultiZone driving itself through its own API: appearance, zones,
    /// providers, projects, skills, settings. Everything the user can do in the
    /// app, because it is served by the same router the API is.
    AppControl,
    /// 0.18 — prompts put on a clock: once, every N minutes, daily, weekly.
    Schedule,
    /// 0.21 — read and write the user's drawing boards (docs/WORKINGS.md).
    Boards,
    /// Gmail and Google Calendar: reads, and Gmail drafts the user approves (docs/GOOGLE.md).
    Google,
    /// Comment on or label a GitHub issue, each one approved (docs/TRIGGERS.md).
    GitHub,
    /// The agent's own browser in a throwaway profile (docs/BROWSER.md).
    Browser,
}

impl ToolId {
    /// Parse a zone's stored tool id. Renamed tools keep their old id resolving
    /// here — a zone's `tools_enabled` array and the curated presets are stored
    /// data we don't get to migrate everywhere, so every rename adds an alias
    /// rather than breaking zones that predate it.
    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "date_time" => Some(Self::DateTime),
            // 1.0: the single-provider `web_search` and the `extract` page reader
            // were removed in favour of the keyless multi-engine `smart_search`
            // and `smart_fetch`, which do the same jobs strictly better. Their
            // ids stay as aliases so a zone that still lists them (or an imported
            // zone JSON, or a curated preset predating the change) silently gets
            // the modern tool instead of losing the capability.
            "smart_search" | "web_search" => Some(Self::SmartSearch),
            "smart_fetch" | "extract" => Some(Self::SmartFetch),
            "smart_crawl" => Some(Self::SmartCrawl),
            "code_exec" => Some(Self::CodeExec),
            "file_system" => Some(Self::FileSystem),
            "render_graph" => Some(Self::RenderGraph),
            "ask_user" => Some(Self::AskUser),
            "manage_tags" => Some(Self::ManageTags),
            "switch_zone" => Some(Self::SwitchZone),
            "shell_exec" => Some(Self::Shell),
            "memory" => Some(Self::Memory),
            "skills" => Some(Self::Skills),
            "subchat" => Some(Self::Subchat),
            "file_manage" => Some(Self::FileManage),
            "file_search" => Some(Self::FileSearch),
            "plan" => Some(Self::Plan),
            "http_request" => Some(Self::HttpRequest),
            "compact" => Some(Self::Compact),
            "context_usage" => Some(Self::ContextUsage),
            "wsl_exec" => Some(Self::Wsl),
            "teamwork" => Some(Self::Teamwork),
            "terminal" => Some(Self::Terminal),
            "app_control" => Some(Self::AppControl),
            "schedule" => Some(Self::Schedule),
            "boards" => Some(Self::Boards),
            "google" => Some(Self::Google),
            "github" => Some(Self::GitHub),
            "browser" => Some(Self::Browser),
            // `save_output` is the legacy id for this group (briefly shipped as a
            // write+present tool); it now maps to the present-only tool.
            "present_file" | "save_output" => Some(Self::PresentFile),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::DateTime => "date_time",
            Self::SmartSearch => "smart_search",
            Self::SmartFetch => "smart_fetch",
            Self::SmartCrawl => "smart_crawl",
            Self::CodeExec => "code_exec",
            Self::FileSystem => "file_system",
            Self::RenderGraph => "render_graph",
            Self::AskUser => "ask_user",
            Self::ManageTags => "manage_tags",
            Self::SwitchZone => "switch_zone",
            Self::Shell => "shell_exec",
            Self::Memory => "memory",
            Self::Skills => "skills",
            Self::Subchat => "subchat",
            Self::PresentFile => "present_file",
            Self::FileManage => "file_manage",
            Self::FileSearch => "file_search",
            Self::Plan => "plan",
            Self::HttpRequest => "http_request",
            Self::Compact => "compact",
            Self::ContextUsage => "context_usage",
            Self::Wsl => "wsl_exec",
            Self::Teamwork => "teamwork",
            Self::Terminal => "terminal",
            Self::AppControl => "app_control",
            Self::Schedule => "schedule",
            Self::Boards => "boards",
            Self::Google => "google",
            Self::GitHub => "github",
            Self::Browser => "browser",
        }
    }

    /// Build the JSON-schema tool definition for the OpenAI API. Tools that
    /// vary with the user's theme or other request-time state read it from
    /// `ctx`; the rest ignore it.
    pub fn definitions(self, ctx: &ToolContext) -> Vec<Tool> {
        match self {
            Self::DateTime => vec![datetime::definition()],
            Self::SmartSearch => vec![smart_search::definition()],
            Self::SmartFetch => vec![smart_fetch::definition()],
            Self::SmartCrawl => vec![smart_crawl::definition()],
            Self::CodeExec => vec![code_exec::definition()],
            Self::FileSystem => {
                filesystem::definitions(ctx.project_dir.as_deref(), ctx.vision_capable)
            }
            Self::RenderGraph => render_graph::definitions(ctx),
            Self::AskUser => vec![ask_user::definition()],
            Self::ManageTags => vec![tags::definition()],
            Self::SwitchZone => zone::definitions(),
            Self::Shell => vec![shell::definition()],
            Self::Wsl => vec![wsl::definition()],
            Self::Memory => memory::definitions(),
            // The skills group is load + author: `load_skill` reads the catalog,
            // `create_skill` / `update_skill` write to it (0.9.2).
            Self::Skills => {
                let mut defs = vec![skills::definition()];
                defs.extend(skills::authoring_definitions());
                defs
            }
            Self::Subchat => subchat::definitions(),
            Self::PresentFile => filesystem::present_file_definitions(ctx.project_dir.as_deref()),
            Self::FileManage => filesystem::manage_definitions(ctx.project_dir.as_deref()),
            Self::FileSearch => filesystem::search_definitions(ctx.project_dir.as_deref()),
            Self::Plan => vec![plan::definition()],
            Self::HttpRequest => vec![http::definition()],
            Self::Compact => vec![compact::definition(), smart_compact::definition()],
            Self::ContextUsage => vec![context_usage::definition()],
            Self::Teamwork => teamwork::definitions(),
            Self::Terminal => terminal::definitions(),
            Self::AppControl => app_control::definitions(),
            Self::Schedule => schedule::definitions(),
            Self::Boards => boards::definitions(),
            Self::Google => crate::google::definitions(),
            Self::GitHub => crate::triggers::github::definitions(),
            Self::Browser => browser::definitions(ctx.vision_capable),
        }
    }

    /// Safety classification: 0 = safe, 1 = moderate, 2 = dangerous.
    pub fn safety_level(self) -> u8 {
        match self {
            // PresentFile only surfaces an existing file inline — read-only, no writes.
            // Plan is pure bookkeeping. Skills groups load + create (safe: a created
            // skill is disabled until the user enables it) with update (moderate) —
            // per-call gating by name keeps the group in the safe default set while
            // still prompting before an agent rewrites an existing skill.
            // Teamwork only writes coordination metadata — claims and notes the
            // other agents read. Nothing it does reaches the user's files.
            // ContextUsage reads the app's own bookkeeping about this chat.
            Self::DateTime | Self::AskUser | Self::ManageTags | Self::RenderGraph
            | Self::Memory | Self::Skills | Self::PresentFile | Self::Plan
            | Self::Teamwork | Self::ContextUsage => 0,
            // Subchat groups reads (read/list/collect: safe) + spawn/send (moderate); classed moderate
            // here so it isn't in the safe default set. Per-call gating uses the
            // function name (see `tool_safety_by_name`). FileSearch reads file
            // contents, so it is gated like the other file reads rather than as safe.
            // Compact is a lossy rewrite of what the model can see, so the user
            // approves it rather than having it happen behind their back.
            // The smart_* web tools read the network — moderate, so they're not in
            // the safe default set but need no per-call approval once a zone
            // enables them.
            Self::SmartSearch | Self::SmartFetch
            | Self::SmartCrawl | Self::FileSystem | Self::FileSearch
            | Self::SwitchZone | Self::Subchat | Self::Compact
            // Boards add to what the user sees and can undo or delete; nothing leaves the app.
            | Self::Boards
            // Mail is the most private data on the machine and goes to the model provider.
            | Self::Google
            // Browsing reaches the network like smart_fetch; a submit, sign-in or
            // payment is asked about per call (the `submit` approval category).
            | Self::Browser => 1,
            // FileManage contains `delete_file`; the group is dangerous so it never
            // lands in a default toolset, and per-call gating keeps move/copy at
            // moderate while every delete prompts.
            // HttpRequest can send data off the machine and mutate remote state;
            // the approval prompt is its security boundary (see http.rs).
            // Terminal groups reads (read/list: safe) with start/write, which run
            // and drive arbitrary programs; the group is dangerous so it never
            // lands in a default toolset, and per-call gating keeps watching a
            // terminal cheap while starting or typing into one prompts.
            // AppControl groups `app_read` (moderate — it reads the user's own
            // app, including provider settings) with `app_control`, which
            // rewrites it: the group is dangerous so it never lands in a default
            // toolset, and per-call gating keeps reading the route table cheap
            // while every change prompts.
            // Schedule starts turns later with nobody at the keyboard; every
            // `schedule_run` prompts, listing is a read.
            Self::CodeExec | Self::Shell | Self::FileManage | Self::HttpRequest | Self::Wsl
            | Self::Terminal | Self::AppControl | Self::Schedule
            // Writes on GitHub in the user's name; every call asks (`ALWAYS_ASK`).
            | Self::GitHub => 2,
        }
    }
}

/// Every built-in tool group. The single source of truth for enumerating tools
/// (e.g. `list_tool_functions`, which flattens each group into the functions the
/// model actually sees). Keep in step with the `ToolId` variants.
pub const ALL_TOOL_IDS: [ToolId; 29] = [
    ToolId::DateTime,
    ToolId::SmartSearch,
    ToolId::SmartFetch,
    ToolId::SmartCrawl,
    ToolId::HttpRequest,
    ToolId::CodeExec,
    ToolId::FileSystem,
    ToolId::FileSearch,
    ToolId::FileManage,
    ToolId::PresentFile,
    ToolId::RenderGraph,
    ToolId::AskUser,
    ToolId::ManageTags,
    ToolId::SwitchZone,
    ToolId::Shell,
    ToolId::Memory,
    ToolId::Skills,
    ToolId::Compact,
    ToolId::ContextUsage,
    ToolId::Plan,
    ToolId::Subchat,
    ToolId::Teamwork,
    ToolId::Terminal,
    ToolId::AppControl,
    ToolId::Schedule,
    ToolId::Boards,
    ToolId::Google,
    ToolId::GitHub,
    ToolId::Browser,
];

/// Tools that act outside the app in the user's name (docs/TRIGGERS.md, "Approved
/// actions"). Every call asks, whatever the categories, a trusted automation or a
/// goal's autonomy say, and the call runs only with the user's approval of exactly
/// those arguments (`approve_call`). There is deliberately no send-email tool.
pub const ALWAYS_ASK: &[&str] = &["gmail_create_draft", "github_comment", "github_add_label"];

pub fn always_asks(name: &str) -> bool {
    ALWAYS_ASK.contains(&name)
}

fn approved_calls() -> &'static std::sync::Mutex<Vec<(String, String, Value)>> {
    static A: std::sync::Mutex<Vec<(String, String, Value)>> = std::sync::Mutex::new(Vec::new());
    &A
}

/// The user approved this call: it may run once, with exactly these arguments.
pub fn approve_call(chat_id: &str, name: &str, arguments: &str) {
    let args: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
    if let Ok(mut a) = approved_calls().lock() {
        a.push((chat_id.to_string(), name.to_string(), args));
    }
}

fn take_approval(chat_id: &str, name: &str, args: &Value) -> bool {
    let Ok(mut a) = approved_calls().lock() else { return false };
    match a.iter().position(|(c, n, v)| c == chat_id && n == name && v == args) {
        Some(i) => {
            a.remove(i);
            true
        }
        None => false,
    }
}

/// Run an always-asked tool, refusing unless the user approved this very call.
pub async fn run_outward(name: &str, args: &Value, chat_id: &str, db: &SqlitePool, http: &reqwest::Client) -> String {
    if !take_approval(chat_id, name, args) {
        return serde_json::json!({ "error": format!("`{name}` needs the user's approval of this exact call, and it has none. Nothing was sent."), "error_kind": "denied" }).to_string();
    }
    let out = match name {
        "gmail_create_draft" => crate::google::create_draft(db, http, args).await,
        _ => crate::triggers::github::act(db, http, name, args).await,
    };
    match out {
        Ok(v) => v.to_string(),
        Err(e) => serde_json::json!({ "error": e.to_string() }).to_string(),
    }
}

/// Tool ids classified as "safe" (safety level 0). Used as the default toolset
/// for quick/simple chats so the default model is useful out of the box without
/// exposing anything that needs approval.
pub fn safe_tool_ids() -> Vec<&'static str> {
    [
        ToolId::DateTime,
        ToolId::CodeExec,
        ToolId::FileSystem,
        ToolId::RenderGraph,
        ToolId::AskUser,
        ToolId::ManageTags,
        ToolId::SwitchZone,
        ToolId::Shell,
        ToolId::Memory,
        ToolId::Skills,
        ToolId::Plan,
        ToolId::ContextUsage,
    ]
    .into_iter()
    .filter(|t| t.safety_level() == 0)
    .map(ToolId::as_str)
    .collect()
}

/// Tool functions that need a computer (docs/PHONE_STANDALONE.md): files, the
/// shell and terminals, the app driving itself, schedules and compete. A phone
/// offers the rest: chat, the web, memory, knowledge, plans, research and hosted
/// MCP servers (`mcp` itself leaves out and refuses one that starts a program).
pub fn needs_computer(name: &str) -> bool {
    name.starts_with("browser_")
        || matches!(
            canonical_name(name),
            "execute_code" | "bash" | "wsl_exec" | "read" | "write" | "edit" | "glob" | "grep"
                | "move_file" | "copy_file" | "create_folder" | "delete_file" | "present_file"
                | "terminal_start" | "terminal_write" | "terminal_read" | "terminal_list" | "terminal_stop"
                | "team_status" | "claim_files" | "release_files" | "post_note"
                | "app_control" | "app_read"
                | "schedule_run" | "cancel_scheduled_run" | "list_scheduled_runs"
                | "compete" | "compete_pick" | "compete_wait"
                | "goal_plan" | "goal_card" | "goal_finish"
        )
}

/// Map a raw tool function name to its safety level.
/// 0 = safe, 1 = moderate, 2 = dangerous.
pub fn tool_safety_by_name(name: &str) -> u8 {
    match name {
        "get_current_datetime" | "ask_user" | "tag_chat"
        // Hands the browser to the user, in a window; a run nobody watches asks first (browser::asks_first).
        | "browser_show" | "browser_hide"
        // Only changes which schemas the next request carries.
        | "load_tools" | "tool_search"
        | "plot_function" | "draw_diagram" | "render_chart"
        | "save_memory" | "read_memory" | "delete_memory"
        // Everything (the second brain) is a read of the user's own index.
        | "ask_everything"
        // Reading a subchat, listing the ones a chat already has, and waiting on
        // background subagents are all reads of work the user already approved
        // when the spawn went through.
        | "load_skill" | "read_subchat" | "list_subchats" | "collect_subagents" | "compete_wait"
        // Asking a zone the user put in this chat; `zoneAsk: off` withholds it.
        | "ask_zone"
        // A few lines of advice from the zone's lead; changes nothing.
        | "consult_lead"
        // `claim_files`/`release_files` answer "not needed" until 0.24 (teamwork::retired_claim).
        | "team_status" | "claim_files" | "release_files" | "post_note"
        // Watching a terminal someone already approved starting is a read.
        | "terminal_read" | "terminal_list"
        | "present_file" | "update_plan"
        // Entering plan mode only takes capabilities away; filing a plan asks
        // the user for something, which is its own gate. Drafting a step writes
        // only to the plan the user has not been shown yet, and reading a plan
        // back is a read of the app's own record.
        | "enter_plan_mode" | "exit_plan_mode" | "draft_plan_step" | "read_plan"
        // A created skill is disabled until the user enables it, so writing one
        // changes nothing an agent can act on — safe. Revising an existing skill
        // does, so `update_skill` is moderate below.
        | "create_skill"
        // The context meter is a read of the app's own accounting.
        | "read_context"
        // Smart compaction costs nothing and hides nothing from the user; it
        // only trims what the model re-reads of its own old tool traffic.
        | "smart_compact"
        // Rolling context's notes are the model's own bookkeeping (0.18).
        | "mark_important" | "forget_important"
        | "list_scheduled_runs"
        // The study tools write only to the project's own study state, which
        // the user is shown the moment it exists.
        // Reading a board is a read of the user's own drawing; writing is moderate below.
        | "board_read"
        // Reading the calendar; mail reads stay moderate (docs/GOOGLE.md §5).
        | "calendar_list_events"
        | "make_flashcards" | "make_quiz" | "make_cheatsheet" | "scratchpad_write" | "study_progress"
        // A research run's notebook (0.22.x): its own row, nothing else.
        | "research_note"
        // `search_knowledge` is the pre-0.9.0 name for `search_local_files`;
        // stored tool-call history still carries it.
        | "search_local_files" | "search_knowledge" => 0,
        "web_search" | "extract_url"
        | "smart_search" | "smart_fetch" | "smart_crawl"
        | "read"
        | "write" | "edit" | "list_zones" | "change_zone"
        | "spawn_subagent" | "send_subchat_message" | "compete" | "compete_pick"
        | "update_skill" | "board_write" | "board_fill"
        | "glob" | "grep"
        | "move_file" | "copy_file" | "create_folder"
        | "compact_context"
        // Reading the app's own state is a read like any other; changing it is
        // the user's app being rewritten, so it prompts.
        | "app_read"
        | "terminal_stop"
        | "cancel_scheduled_run" => 1,
        "execute_code" | "bash" | "delete_file" | "http_request"
        | "app_control"
        | "terminal_start" | "terminal_write"
        | "schedule_run"
        | "gmail_create_draft" | "github_comment" | "github_add_label" => 2,
        _ => 1,
    }
}

/// Every tool function the model can be shown, with the JSON size of its
/// definition. The tool list is rendered before the system prompt and the
/// conversation on every single request, so it is the one part of the context
/// the user never sees and always pays for.
///
/// Test-only: this measures the whole built-in surface, which is a budget check
/// rather than anything a request needs. `#[cfg(test)]` keeps it from being dead
/// code in the shipped build — a warning on every compile is a warning nobody
/// reads.
#[cfg(test)]
pub fn definition_sizes(ctx: &ToolContext) -> Vec<(&'static str, usize)> {
    let mut out = Vec::new();
    for id in ALL_TOOL_IDS {
        for def in id.definitions(ctx) {
            let bytes = serde_json::to_string(&def).map(|s| s.len()).unwrap_or(0);
            out.push((id.as_str(), bytes));
        }
    }
    out
}

/// Dispatch a tool call by name to the appropriate handler. `db` and `chat_id`
/// are only used by tools that touch app state (e.g. `tag_chat`). `ctx`, `sink`
/// and `caller_zone_id` are used by the subchat tools, which run nested turns.
///
/// `turn_id` groups every call of one turn, so the checkpoint taken before the
/// turn's first file change is the one every later change in that turn extends —
/// "revert this turn" is then one action however many files it touched.
/// The current name of a tool function, given any name it has ever had.
///
/// The file and shell tools took Claude Code / opencode's names in 0.18 (`read`,
/// `write`, `edit`, `glob`, `grep`, `bash`) — the names most models were trained
/// on. A model can still emit an old name it saw earlier in the same chat, and
/// stored history carries them, so every consumer of a tool name goes through
/// here first.
pub fn canonical_name(name: &str) -> &str {
    // Ours from before 0.20, then other harnesses' names models are trained on
    // (Gemini CLI, Cline/Roo, Claude Code, Codex). No built-in tool is named
    // any of these, and MCP tools are always `mcp__…`, so none is shadowed.
    match name {
        "read_file" | "list_directory" | "list_files" | "ls" => "read",
        "create_file" | "write_file" | "write_to_file" => "write",
        "edit_file" | "replace" | "replace_in_file" | "multi_edit" | "multiedit" | "str_replace" => "edit",
        "find_files" => "glob",
        "search_file_text" | "search_file_content" | "search_files" => "grep",
        "run_command" | "run_shell_command" | "execute_command" | "shell" => "bash",
        "create_directory" | "make_directory" | "mkdir" => "create_folder",
        // Our own retired names: renamed here, so a call to one is checked against
        // what the zone offers under the name it runs as.
        "web_search" => "smart_search",
        "extract_url" => "smart_fetch",
        "search_knowledge" => "search_local_files",
        other => other,
    }
}

pub async fn dispatch(
    name: &str,
    arguments: &str,
    zone_config: &Value,
    db: &SqlitePool,
    chat_id: &str,
    turn_id: &str,
    project_dir: Option<&str>,
    http: &reqwest::Client,
    ctx: &EngineCtx,
    sink: &StreamSink,
    caller_zone_id: Option<&str>,
) -> AppResult<String> {
    if crate::util::on_phone() && needs_computer(name) {
        return Ok(serde_json::json!({ "error": format!("`{name}` needs a computer; this is the phone app on its own.") }).to_string());
    }
    let args: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
    // Again for each call: a sub-agent started this turn has results to read too.
    let mut zone_config = zone_config.clone();
    outputs::allow(&mut zone_config, db, chat_id).await;
    let zone_config = &zone_config;

    if let Some(refused) = crate::key_guard::elsewhere(name, &args, zone_config, project_dir, db).await {
        return Ok(refused);
    }
    // Places with saved keys, and folders this run wasn't given (`key_guard`): the turn loop asked the user, or
    // refused; whatever still needs their yes here has none.
    let needs = crate::key_guard::needs(name, &args, zone_config, project_dir, db).await;
    if !needs.is_empty() {
        return Ok(crate::key_guard::refusal(&needs, zone_config));
    }

    // Applies a compete winner as this turn's change: checkpointed by the run itself.
    if name == crate::compete::run::PICK {
        return crate::compete::run::pick_tool(&args, ctx, sink, caller_zone_id, chat_id, turn_id).await;
    }

    // Checkpoint the paths this call is about to change, before it changes them
    // (0.10.0). A no-op for every tool that doesn't write, which is nearly all
    // of them. Best-effort in both directions: a checkpoint that cannot be
    // taken is logged and the tool still runs, because refusing to edit a file
    // because we could not back it up would be a worse failure than the one it
    // guards against. Its card says so.
    // How they were left is noted after it, also when it is cut off, so a later restore can tell "the agent wrote
    // this" from "somebody edited it afterwards". A command names no file: what changed
    // while it ran may be the user's edit, so undo asks about it.
    // Review queue (0.10.2): with review mode on, a content write is staged for the user to read rather than landing, so
    // there is nothing to copy. Off by default. Asked once: a write must not land uncopied as the setting changes.
    let staged = crate::review::is_reviewable(name) && crate::review::queue_enabled(db).await;
    let changes = if staged { vec![] } else { crate::checkpoints::targets(name, &args, zone_config, project_dir) };
    let run = async {
        let out = if staged {
            crate::review::stage_call(db, chat_id, caller_zone_id, name, &args, zone_config, project_dir).await
        } else {
            dispatch_inner(name, &args, zone_config, db, chat_id, project_dir, http, ctx, sink, caller_zone_id).await
        };
        match out {
            // An edit that ran into another agent's change names them, and goes on the board.
            Ok(o) if matches!(name, "edit" | "write") => {
                Ok(relative_error(teamwork::after_edit(db, chat_id, caller_zone_id, project_dir, o).await, project_dir))
            }
            o => o,
        }
    };
    let (out, cant_undo) = crate::checkpoints::around(db, chat_id, turn_id, caller_zone_id, name, changes, run).await;
    match cant_undo {
        Some(why) => out.map(|o| say_cant_undo(o, &why)),
        None => out,
    }
}

/// `cantUndo` on the result of a call that changed something.
fn say_cant_undo(out: String, why: &str) -> String {
    match serde_json::from_str::<Value>(&out) {
        Ok(Value::Object(mut o)) if !o.contains_key("error") => {
            o.insert("cantUndo".into(), why.into());
            Value::Object(o).to_string()
        }
        _ => out,
    }
}

async fn dispatch_inner(
    name: &str,
    args: &Value,
    zone_config: &Value,
    db: &SqlitePool,
    chat_id: &str,
    project_dir: Option<&str>,
    http: &reqwest::Client,
    ctx: &EngineCtx,
    sink: &StreamSink,
    caller_zone_id: Option<&str>,
) -> AppResult<String> {
    // MCP tools (`mcp__<server>__<tool>`) route through the global MCP manager,
    // which connects lazily and forwards `tools/call`.
    if crate::mcp::is_mcp_tool(name) {
        let call_args = if args.is_null() {
            Value::Object(Default::default())
        } else {
            args.clone()
        };
        // Same flag the `read` tool honours: images only go to a model that sees.
        let can_see = zone_config
            .get("vision_capable")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        return match crate::mcp::manager().call(name, call_args, can_see, chat_id).await {
            // A failed request quotes the server's address, which may hold its key.
            Err(e) => Err(crate::error::AppError::Other(crate::api::credentials::hide(db, e.to_string()).await?)),
            ok => ok,
        };
    }

    // With review mode on, a read is served the staged version — so an agent
    // that edits one file three times is working against its own last version
    // instead of silently against the stale disk.
    if name == "read" && crate::review::queue_enabled(db).await {
        if let Some(path) = args.get("path").and_then(|v| v.as_str()) {
            // Anything else is the tool's to refuse, below.
            let resolved = filesystem::opens(name, path, zone_config, project_dir);
            let staged = match &resolved { Some(p) => crate::review::staged_content(db, chat_id, p).await, None => None };
            if let (Some(resolved), Some(text)) = (resolved, staged) {
                return Ok(serde_json::json!({
                    "path": resolved.to_string_lossy(),
                    "content": text,
                    "staged": true,
                    "note": "This is your queued version of the file, awaiting the \
                             user's review — it is not yet what is on disk.",
                })
                .to_string());
            }
        }
    }

    // Study mode's second lock: the web tools are withheld from a study
    // project's request, but a model can still name one. Same reasoning as
    // plan mode's refusal in the turn loop; the lookup only runs for a web tool.
    if crate::study::withholds(name) && crate::study::study_project_for_chat(db, chat_id).await.is_some() {
        return Ok(crate::study::refusal(name));
    }

    // A subchat id from the model can name any chat's sub-agent, not only this
    // chat's own; one under another chat's lock is out of reach (0.20).
    if matches!(name, "read_subchat" | "send_subchat_message") {
        let target = args.get("subchat_id").and_then(|v| v.as_str()).unwrap_or("");
        if let Err(e) = crate::chat_lock::ensure_reachable(db, Some(chat_id), target).await {
            return Ok(serde_json::json!({ "error": e.to_string() }).to_string());
        }
    }

    match name {
        "get_current_datetime" => datetime::run(args).await,
        load_tools::NAME => Ok(load_tools::run(args, db, chat_id, caller_zone_id).await),
        tool_search::NAME => Ok(tool_search::run(args, db, chat_id, &tool_search::held(db, caller_zone_id).await).await),
        // The retired `web_search` / `extract_url` names still route here: they
        // are arg-compatible with their replacements (`query`, and `urls`/`url`
        // respectively), so a model that reaches for an old name — from a skill,
        // a hand-written zone prompt, or its own priors — gets the modern tool
        // rather than an "unknown tool" error. Nothing offers these names in a
        // definition any more.
        "smart_search" | "web_search" => smart_search::run(db, args).await,
        "smart_fetch" | "extract_url" => smart_fetch::run(args).await,
        "smart_crawl" => smart_crawl::run(args).await,
        "execute_code" => code_exec::run(args, zone_config, project_dir).await,
        // `sink` carries the window handle: a PDF's pages are rasterized by the
        // frontend's PDF.js (see `pdf_bridge`).
        "read" => filesystem::read_file(args, zone_config, project_dir, chat_id, sink).await,
        "write" => filesystem::create_file(args, zone_config, project_dir, chat_id).await,
        "edit" => filesystem::edit_file(args, zone_config, project_dir, chat_id).await,
        "present_file" => filesystem::present_file(args, project_dir).await,
        "plot_function" => render_graph::plot(args).await,
        "render_chart" => render_graph::chart(args).await,
        "draw_diagram" => render_graph::draw(args).await,
        "ask_user" => ask_user::run(args).await,
        "tag_chat" => tags::run(args, db, chat_id).await,
        "list_zones" => zone::list_zones(db).await,
        "change_zone" => zone::change_zone(args, db, chat_id).await,
        "bash" => shell::run(args, zone_config, project_dir, Some(chat_id)).await,
        "wsl_exec" => wsl::run(args, chat_id, zone_config, project_dir).await,
        "save_memory" => memory::save(args, db, chat_id).await,
        "read_memory" => memory::read(args, db, chat_id).await,
        "delete_memory" => memory::delete(args, db, chat_id).await,
        "ask_everything" => crate::brain::run_tool(args, db, http).await,
        "load_skill" => skills::run(args, db, project_dir.map(std::path::Path::new)).await,
        "create_skill" => skills::create(args, db, caller_zone_id).await,
        "update_skill" => skills::update(args, db).await,
        // `search_knowledge` is the pre-0.9.0 name; kept so a zone or a replayed
        // tool call written before the rename still dispatches.
        "search_local_files" | "search_knowledge" => knowledge::run(args, db, chat_id, http).await,
        "move_file" => filesystem::move_file(args, zone_config, project_dir).await,
        "copy_file" => filesystem::copy_file(args, zone_config, project_dir).await,
        "delete_file" => filesystem::delete_file(args, zone_config, project_dir).await,
        "create_folder" => filesystem::create_folder(args, zone_config, project_dir).await,
        "glob" => filesystem::find_files(args, zone_config, project_dir).await,
        "grep" => filesystem::search_file_text(args, zone_config, project_dir).await,
        "update_plan" => plan::run(args, db, chat_id, caller_zone_id).await,
        "enter_plan_mode" => plan_mode::enter(args, db, chat_id).await,
        "exit_plan_mode" => plan_mode::exit(args, db, chat_id, caller_zone_id).await,
        "draft_plan_step" => plan_mode::draft_step(args, db, chat_id, caller_zone_id).await,
        "read_plan" => plan_mode::read(args, db, chat_id).await,
        "http_request" => http::run(args, http).await,
        "compact_context" => {
            let out = compact::run(args, db, chat_id).await;
            // The summary lives on the chat row, and the context meter reads it
            // from the store's copy of that row — re-pull it or the meter keeps
            // showing the pre-compaction figure.
            sink.notify_chats_changed();
            out
        }
        "smart_compact" => {
            let out = smart_compact::run(args, db, chat_id).await;
            sink.notify_chats_changed();
            out
        }
        "schedule_run" => schedule::schedule(args, db, chat_id, caller_zone_id).await,
        "list_scheduled_runs" => schedule::list(db).await,
        "cancel_scheduled_run" => schedule::cancel(args, db).await,
        "mark_important" => rolling::mark(args, db, chat_id).await,
        "forget_important" => rolling::forget(args, db, chat_id).await,
        "read_context" => context_usage::run(args, db, chat_id, http).await,
        "make_flashcards" | "make_quiz" | "make_cheatsheet" | "scratchpad_write" => {
            let out = match name {
                "make_quiz" => study::make_quiz(args, db, chat_id).await,
                "scratchpad_write" => study::scratchpad_write(args, db, chat_id).await,
                "make_cheatsheet" => study::make_cheatsheet(args, db, chat_id).await,
                _ => study::make_flashcards(args, db, chat_id).await,
            };
            use tauri::Emitter;
            let _ = sink.app().emit("study-changed", serde_json::json!({ "chatId": chat_id }));
            out
        }
        "study_progress" => study::progress(db, chat_id).await,
        "compete" => crate::compete::run::run_tool(args, ctx, sink, caller_zone_id, chat_id).await,
        "compete_wait" => crate::compete::run::wait_tool(args, ctx, sink, chat_id).await,
        "goal_plan" => crate::goals::plan_tool(args, sink.app(), db, chat_id).await,
        "goal_card" => crate::goals::card_tool(args, sink.app(), db, chat_id).await,
        "goal_finish" => crate::goals::finish_tool(args, db, chat_id).await,
        "spawn_subagent" => subchat::spawn(args, ctx, sink, caller_zone_id, chat_id).await,
        "send_subchat_message" => subchat::send(args, ctx, sink, chat_id).await,
        "collect_subagents" => subchat::collect(args, db, chat_id).await,
        "list_subchats" => subchat::list(db, chat_id).await,
        "read_subchat" => subchat::read(args, db, chat_id).await,
        "ask_zone" => ask_zone::run(args, ctx, sink, chat_id, caller_zone_id).await,
        "terminal_start" => terminal::start(args, db, chat_id, project_dir, zone_config).await,
        "terminal_write" => terminal::write(args, db, chat_id, zone_config).await,
        "terminal_read" => terminal::read(args, db, chat_id).await,
        "terminal_list" => terminal::list(db, chat_id).await,
        "terminal_stop" => terminal::stop(args, db, chat_id).await,
        "board_read" if args["view"] == true => boards::view(args, db, sink.app(), zone_config.get("vision_capable").and_then(Value::as_bool).unwrap_or(true)).await,
        "board_read" => boards::read(args, db, chat_id, Some(sink.app())).await,
        "gmail_search" | "gmail_read_message" | "calendar_list_events" => crate::google::run_tool(name, args, db, http).await,
        n if always_asks(n) => Ok(run_outward(n, args, chat_id, db, http).await),
        "board_fill" => {
            let running = ctx.active_streams.read().await.keys().cloned().collect();
            let (out, board) = crate::grid::tool(&args, db, &running, chat_id).await?;
            if let Some(b) = board { crate::commands::boards::announce(sink.app(), &b, false, None); }
            Ok(out)
        }
        "board_write" => {
            // In a shared board's room the agent draws on that board only, and never makes another.
            let mut a = args.clone();
            if let Some(b) = crate::remote::share::room_board(db, chat_id).await {
                a["board_id"] = serde_json::json!(b);
                if let Some(o) = a.as_object_mut() { o.remove("title"); }
            }
            boards::write(&a, db, chat_id, sink.app()).await
        }
        "app_read" => app_control::read(args, ctx, sink).await,
        "app_control" => app_control::control(args, ctx, sink, &crate::api::FromAgent { chat: chat_id.into(), zone: caller_zone_id.map(String::from) }, crate::key_guard::alone(zone_config)).await,
        n if browser::NAMES.contains(&n) => browser::run(n, args, zone_config, db, chat_id, project_dir, caller_zone_id).await,
        "team_status" => teamwork::status(db, chat_id).await,
        "claim_files" | "release_files" => Ok(teamwork::retired_claim()),
        "post_note" => teamwork::note(args, db, chat_id, caller_zone_id).await,
        other => Ok(serde_json::json!({
            "error": format!("unknown tool: {other}")
        }).to_string()),
    }
}

/// An edit's refusal names files the way the agents write them, relative to
/// the project, not by the absolute path the tool resolved (stale, unread,
/// conflict…). Only the `error` text changes: `path` fields stay absolute for
/// the code that reads them.
fn relative_error(out: String, project_dir: Option<&str>) -> String {
    let Some(dir) = project_dir.map(|d| d.trim_end_matches(['/', '\\'])).filter(|d| !d.is_empty()) else { return out };
    if !out.contains("\"error\"") {
        return out;
    }
    let Ok(mut v) = serde_json::from_str::<Value>(&out) else { return out };
    let Some(err) = v.get("error").and_then(Value::as_str) else { return out };
    let short = err.replace(&format!("{dir}/"), "").replace(&format!("{dir}\\"), "");
    if short == err {
        return out;
    }
    v["error"] = Value::String(short);
    v.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_change_that_cant_be_undone_says_so_only_where_it_was_made() {
        assert_eq!(serde_json::from_str::<Value>(&say_cant_undo(r#"{"ok":true}"#.into(), "why")).unwrap(), serde_json::json!({ "ok": true, "cantUndo": "why" }));
        assert_eq!(say_cant_undo(r#"{"error":"no such text"}"#.into(), "why"), r#"{"error":"no such text"}"#);
    }

    /// Retiring a tool must not silently strip a capability from existing zones.
    ///
    /// `web_search` and `extract` were removed at 1.0 in favour of `smart_search`
    /// and `smart_fetch`. A zone's `tools_enabled` is stored data we don't get to
    /// migrate everywhere (it also arrives via zone JSON imports and old curated
    /// presets), so the retired ids resolve to their replacements instead of to
    /// `None` — which would have quietly left a research zone unable to search.
    #[test]
    fn retired_web_tool_ids_resolve_to_their_replacements() {
        assert_eq!(ToolId::from_str("web_search"), Some(ToolId::SmartSearch));
        assert_eq!(ToolId::from_str("extract"), Some(ToolId::SmartFetch));
        // The replacements still resolve to themselves.
        assert_eq!(ToolId::from_str("smart_search"), Some(ToolId::SmartSearch));
        assert_eq!(ToolId::from_str("smart_fetch"), Some(ToolId::SmartFetch));
        // An alias is not a round trip: the canonical id is what gets written back.
        assert_eq!(ToolId::from_str("web_search").unwrap().as_str(), "smart_search");
        assert_eq!(ToolId::from_str("extract").unwrap().as_str(), "smart_fetch");
        // A call by a retired name runs as its replacement, so a zone offering that is
        // not refused for "a tool it does not offer" (sweep 8).
        assert_eq!(canonical_name("web_search"), "smart_search");
        assert_eq!(canonical_name("extract_url"), "smart_fetch");
        assert_eq!(canonical_name("search_knowledge"), "search_local_files");
        // Every function the computer-only tool groups define is kept off a phone.
        for id in [
            ToolId::CodeExec, ToolId::FileSystem, ToolId::Shell, ToolId::PresentFile, ToolId::FileManage,
            ToolId::FileSearch, ToolId::Wsl, ToolId::Teamwork, ToolId::Terminal, ToolId::AppControl, ToolId::Schedule,
        ] {
            for def in id.definitions(&ToolContext::default()) {
                assert!(needs_computer(&def.function.name), "{} reaches a phone", def.function.name);
            }
        }
        // The editor on a phone hides just those groups.
        let phone = include_str!("../../../src/lib/remote/phone.ts");
        let hidden = phone.split_once("COMPUTER_TOOL_IDS = new Set([").and_then(|(_, r)| r.split_once(']')).unwrap().0;
        for id in ALL_TOOL_IDS {
            let defs = id.definitions(&ToolContext::default());
            let gone = !defs.is_empty() && defs.iter().all(|d| needs_computer(&d.function.name));
            assert_eq!(hidden.contains(&format!("\"{}\"", id.as_str())), gone, "{} in src/lib/remote/phone.ts", id.as_str());
        }
        for name in [tool_search::NAME, "mcp__0a1b2c3d__echo", "smart_search", "smart_fetch", "save_memory", "search_local_files", "update_plan", "research_note"] {
            assert!(!needs_computer(name), "{name} should work on a phone");
        }
        // Nothing offers the retired names in a definition any more.
        for id in ALL_TOOL_IDS {
            for def in id.definitions(&ToolContext::default()) {
                assert_ne!(def.function.name, "web_search");
                assert_ne!(def.function.name, "extract_url");
            }
        }
    }

    /// A budget on the size of the tool definitions themselves.
    ///
    /// Tool schemas are rendered ahead of the system prompt and the whole
    /// conversation on every request, so every word in a description is billed
    /// on every turn, forever, whether or not the tool is used. Descriptions
    /// still have to earn their length — the guidance that holds up is to say
    /// *when* to call a tool, not to restate what its own schema already says —
    /// but "explain it thoroughly" has no natural stopping point, and a
    /// description only ever grows. This test is the stopping point.
    ///
    /// If it fails, first look for prose that repeats the parameter schema, or
    /// the same paragraph pasted into several tools in a group; that is almost
    /// always where the growth is. Raising the ceiling is a legitimate outcome —
    /// deliberately, not by reflex.
    #[test]
    fn toolset_is_concise() {
        // The full built-in surface. No real zone enables all of it at once, so
        // this is the worst case rather than a typical request — a zone in the
        // Code Team enables six of the twenty-three groups.
        //
        // Measured at 39,165 bytes before the 0.9.10 pass and 30,348 after. The
        // multi-agent work took it to 34,411 across six new *functions*
        // (`collect_subagents`, `list_subchats`, and the four coordination tools),
        // at ~600 bytes each — in line with the existing surface rather than a
        // re-inflation of it, and none of them lands in the top five.
        //
        // 0.9.11 adds the five `terminal_*` functions, taking it to 38,093. Three
        // of them carry the same `wait_for`/`timeout_ms`/`wait_ms` block, which is
        // repetition of the kind this test exists to catch — but the timing
        // vocabulary is the whole point of the group, and a model that only sees
        // it on one function will reach for that function. Shared verbatim from
        // one helper so it cannot drift into three explanations of one thing.
        //
        // The first draft of the group came in at 4,380 bytes and put `terminal`
        // in the top five; trimmed to 3,682, it is back in line with the rest of
        // the surface. The ceiling is raised for the new capabilities and no
        // further — under a kilobyte of slack, which is a rounding error against
        // one tool, not room to grow the descriptions.
        //
        // 0.16.0 adds `render_chart` to the `render_graph` group, taking it to
        // 40,727. Its first draft was 3,590 bytes on its own — the largest
        // single function on the surface, which is exactly what this test is for
        // — because the schema explained when to use each chart type twice, once
        // in the description and once per enum value. Trimmed to 1,464 (the
        // group to 2,201, third-largest), which is a charting schema priced like
        // the rest of the surface rather than like a style guide. Same slack as
        // before, and the same reason for it.
        // 0.17.6 adds `until` to the three terminal functions that can wait,
        // taking it to 42,008. The cost is threefold by construction — it lives
        // in the shared `wait_props`, which is the same trade the group made for
        // the timing vocabulary at 0.9.11, and for the same reason: a model that
        // sees the way to wait on only one function will reach for that
        // function. The first draft was 42,955, with `terminal` holding three of
        // the five largest slots because the enum values were explained twice,
        // once in the enum and again in the prose beside it. Trimmed to one
        // explanation each, the group is back to third-largest. Ceiling raised
        // for the capability and no further, on the same slack as before.
        // 0.17.10 adds `read_context`, the model's view of the context meter,
        // taking it to 43,010. One function, one optional argument; the
        // description spends its bytes on when to call it and on which of the
        // figures are estimates, because a model that reads an estimate as the
        // provider's word draws the wrong conclusion from it. Same slack.
        // 0.18 adds `smart_compact` beside `compact_context`: one function, one
        // optional argument, 750 bytes.
        // 0.18 also adds the `schedule` group: `schedule_run` carries a real
        // schema (when, how often, where), and list/cancel are one line each.
        // 0.24 adds the picture options to `board_read` (view, items, around, rect): ~600 bytes.
        // Triggers add the `google` group (Gmail and Calendar, read-only): three short functions, ~1,000 bytes.
        // Approved actions add `gmail_create_draft` to it and the `github` group (comment, label), both on demand.
        // Second brain phase 1 adds `ask_everything` to the memory group: one query, an optional kinds filter, ~330 bytes.
        // The browser group (docs/BROWSER.md) adds ten small functions, ~3 KB,
        // sent only to zones that enable it.
        // That took the full surface to 52,999 of 53,000. Tools on demand
        // (docs/TOOLS_ON_DEMAND.md) then sent eight heavy, rarely used groups as
        // one index line each in `load_tools`: the budget now measures what a
        // zone with every group gets by default (core + index, ~32.6 KB), and
        // `each_tool_group_stays_under_its_cap` bounds any one group, loaded or not.
        const BUDGET_BYTES: usize = 35_000;

        let ctx = ToolContext {
            project_dir: Some(r"C:\Users\me\project".to_string()),
            ..Default::default()
        };
        let full: usize = definition_sizes(&ctx).iter().map(|(_, n)| n).sum();
        let deferred: Vec<ToolId> = ALL_TOOL_IDS.into_iter().filter(|id| load_tools::summary(*id).is_some()).collect();
        let mut sizes: Vec<(&str, usize)> =
            definition_sizes(&ctx).into_iter().filter(|(id, _)| ToolId::from_str(id).and_then(load_tools::summary).is_none()).collect();
        sizes.push((load_tools::NAME, serde_json::to_string(&load_tools::definition(&deferred)).unwrap().len()));
        let total: usize = sizes.iter().map(|(_, n)| n).sum();
        eprintln!("full surface (send everything): {full} bytes");

        let mut report: Vec<_> = sizes.clone();
        report.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        let worst: Vec<String> = report
            .iter()
            .take(5)
            .map(|(id, n)| format!("{id}={n}B"))
            .collect();

        eprintln!(
            "tool definitions: {total} bytes across {} functions (budget {BUDGET_BYTES}). \
             Largest: {}",
            sizes.len(),
            worst.join(", "),
        );

        assert!(
            total <= BUDGET_BYTES,
            "tool definitions total {total} bytes across {} functions, over the \
             {BUDGET_BYTES} byte budget. Largest: {}",
            sizes.len(),
            worst.join(", "),
        );
    }

    /// No group, loaded on demand or core, may grow past its own cap: loading
    /// one adds it to every later request of the chat.
    #[test]
    fn each_tool_group_stays_under_its_cap() {
        const GROUP_CAP_BYTES: usize = 6_000;
        let ctx = ToolContext { project_dir: Some(r"C:\Users\me\project".to_string()), ..Default::default() };
        for id in ALL_TOOL_IDS {
            let n: usize = id.definitions(&ctx).iter().map(|t| serde_json::to_string(t).unwrap().len()).sum();
            assert!(n <= GROUP_CAP_BYTES, "{} is {n} bytes, over the {GROUP_CAP_BYTES} byte cap per group", id.as_str());
        }
    }

    /// Where paths resolve is said once, in the system prompt, never inside a
    /// tool description, where it would ship once per tool on every request.
    #[test]
    fn no_tool_description_repeats_the_working_directory() {
        let ctx = ToolContext {
            project_dir: Some(r"C:\Users\me\project".to_string()),
            ..Default::default()
        };
        for group in [ToolId::FileSystem, ToolId::FileManage, ToolId::FileSearch, ToolId::PresentFile] {
            for def in group.definitions(&ctx) {
                let json = serde_json::to_string(&def).unwrap();
                assert!(!json.contains("PATHS:"), "{} carries the path hint", def.function.name);
                assert!(!json.contains("Users"), "{} spells out the cwd", def.function.name);
            }
        }
    }

    /// Stale, unread and conflict refusals name the file relative to the
    /// project; `path` stays absolute, and a file outside it stays whole.
    #[test]
    fn an_edit_refusal_names_the_file_relative_to_the_project() {
        let stale = json!({ "error": "/p/src/f.ts has changed since you read it.", "error_kind": "stale", "path": "/p/src/f.ts" });
        let v: Value = serde_json::from_str(&relative_error(stale.to_string(), Some("/p/"))).unwrap();
        assert_eq!(v["error"], "src/f.ts has changed since you read it.");
        assert_eq!(v["path"], "/p/src/f.ts");
        let unread = json!({ "error": "Read /p/a.rs before changing it.", "error_kind": "unread" }).to_string();
        assert!(relative_error(unread, Some("/p")).contains("Read a.rs before"));
        let outside = json!({ "error": "Read /pq/a.rs before changing it." }).to_string();
        assert_eq!(relative_error(outside.clone(), Some("/p")), outside);
        assert_eq!(relative_error("{\"ok\":true}".into(), Some("/p")), "{\"ok\":true}");
    }
}
