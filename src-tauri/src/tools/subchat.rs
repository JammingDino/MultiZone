//! Subchat orchestration tools (0.5.1). Let a zone spawn and drive side
//! conversations ("subagents"): create a subchat assigned to another zone, send
//! it messages, and read its transcript back. Subchats are linked to their
//! parent via `parent_chat_id` and owned by `initiated_by_zone_id` (the calling
//! zone), and are read-only from the user's perspective.
//!
//! Unlike the other tools, these run nested LLM turns, so they receive the
//! engine context (`EngineCtx` + `StreamSink`) and call `run_send_entry`
//! directly. The recursive turn call is boxed to break the async cycle
//! (run_turn → dispatch → here → run_send_entry → run_turn).
//!
//! # Background subagents (0.9.10)
//!
//! A blocking spawn is one subagent at a time: the leader's own loop is parked
//! inside the tool call until the subagent has finished writing, so five
//! specialists cost five round trips end to end and the leader can't do anything
//! useful while it waits. `spawn_subagent { background: true }` instead returns
//! the subchat id immediately and runs the turn on a detached task, so a leader
//! can fan out to a whole panel in one step, keep reading code itself, and pick
//! the replies up later with `collect_subagents`.
//!
//! The registry below is what makes that collectable: one entry per in-flight
//! background run, holding a `watch` channel the runner closes out with `Done`
//! or `Failed`. `collect_subagents` waits on those channels (with a deadline)
//! and then reads each subagent's last message out of the database, which is
//! also why a collected result survives an app that was busy elsewhere — the
//! transcript, not the channel, is the source of truth.

use crate::api::credentials::Freer;
use crate::approvals::Decision;
use crate::commands::messages::{run_send_entry, stops_so_far, EngineCtx, InputPart, StreamSink, TurnOverride};
use crate::commands::{new_id, now_ts};
use crate::error::AppResult;
use crate::llm::types::{Tool, ToolFunction};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use tokio::sync::watch;
use tokio::time::{timeout, Duration, Instant};

/// Fallback when `subchatDepthLimit` isn't set in app settings.
const DEFAULT_DEPTH_LIMIT: i64 = 3;

/// Default and maximum wait for `collect_subagents`, in seconds. The default is
/// generous because a subagent doing real work (reading files, running a test
/// suite) routinely takes minutes on a local model; the ceiling stops a bad
/// argument from parking the leader's turn indefinitely.
const DEFAULT_COLLECT_TIMEOUT_SECS: u64 = 900;
const MAX_COLLECT_TIMEOUT_SECS: u64 = 3_600;

/// How long a finished-but-uncollected background run stays in the registry.
/// Six hours; after that the bookkeeping is dropped (the transcript remains on
/// disk and is still readable with `read_subchat`).
const STALE_RUN_MS: i64 = 6 * 60 * 60 * 1000;

/// How a background subagent run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RunState {
    Running,
    Done,
    Failed(String),
}

/// One in-flight (or finished-but-uncollected) background subagent run.
struct Pending {
    /// The chat that spawned it — how `collect_subagents` finds "my" subagents.
    parent_chat_id: String,
    zone_name: String,
    /// The brief it was given, truncated, so `list_subchats` can say what it is
    /// working on without reading the transcript back.
    task: String,
    started_at: i64,
    state: watch::Receiver<RunState>,
    /// Queue ids of the lead's own messages, so a user's can be told apart.
    lead_sent: Vec<String>,
    /// For each follow-up turn a user's message started: the reply so far, and
    /// what the user asked. `collect_subagents` reports both (5 Dec).
    earlier: Vec<(String, String)>,
}

/// Live background runs, keyed by subchat id. Entries are dropped once
/// collected, so the default "collect everything" can't return the same reply
/// twice. Process-global rather than per-`EngineCtx` because the GUI and the
/// HTTP API build their own contexts and both drive the same chats.
static PENDING: OnceLock<Mutex<HashMap<String, Pending>>> = OnceLock::new();

fn pending() -> &'static Mutex<HashMap<String, Pending>> {
    PENDING.get_or_init(|| Mutex::new(HashMap::new()))
}

/// A turn one agent is driving on another's behalf. Marks the run so `ask_user`
/// is stripped: the leader is the only one who can reach the user, and a
/// sub-agent's question would otherwise wait on an answer nobody can give.
fn agent_turn() -> TurnOverride {
    TurnOverride { agent_driven: true, stops_before: Some(stops_so_far()), ..Default::default() }
}

/// A foreground sub-agent's turn, run as a task of its own and awaited. Stop
/// drops the lead's running tool (0.23.2); cut off inline, the sub-agent's turn
/// never reached its end and its chat stayed "running" until a restart, so a
/// send to it queued for good and vacuum refused. Dropped, the wait instead
/// stops the sub-agent as Stop stops a chat, and its task ends the turn itself.
pub(crate) async fn run_turn_boxed(ctx: &EngineCtx, sink: &StreamSink, chat_id: &str, parts: Vec<InputPart>) -> AppResult<()> {
    run_turn_boxed_as(ctx, sink, chat_id, parts, agent_turn()).await
}

/// [`run_turn_boxed`] with the caller's own override (a goal's worker: autonomous, its sandbox switch).
pub(crate) async fn run_turn_boxed_as(ctx: &EngineCtx, sink: &StreamSink, chat_id: &str, parts: Vec<InputPart>, mut ov: TurnOverride) -> AppResult<()> {
    ov.stops_before.get_or_insert_with(stops_so_far); // before anything is awaited
    struct StopOnDrop(Option<(EngineCtx, tauri::AppHandle, String)>);
    impl Drop for StopOnDrop {
        fn drop(&mut self) {
            if let Some((ctx, app, id)) = self.0.take() {
                tokio::spawn(async move {
                    crate::commands::messages::cancel_chat(&app, &ctx.active_streams, &ctx.tool_approvals, &id).await
                });
            }
        }
    }
    let mut stop = StopOnDrop(Some((ctx.clone(), sink.app().clone(), chat_id.to_string())));
    let run = tokio::spawn(run_turn_owned_as(ctx.clone(), sink.clone(), chat_id.to_string(), parts, ov)).await;
    stop.0 = None;
    run.map_err(|e| crate::error::AppError::Other(format!("the sub-agent's turn failed unexpectedly: {e}")))?
}

/// The same erasure, but owning everything it needs so the future can be handed
/// to `tokio::spawn` (which requires `'static`). Without the trait object here
/// the spawned future's type would contain itself.
pub(crate) fn run_turn_owned(
    ctx: EngineCtx,
    sink: StreamSink,
    chat_id: String,
    parts: Vec<InputPart>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<()>> + Send + 'static>> {
    run_turn_owned_as(ctx, sink, chat_id, parts, agent_turn())
}

pub(crate) fn run_turn_owned_as(
    ctx: EngineCtx,
    sink: StreamSink,
    chat_id: String,
    parts: Vec<InputPart>,
    ov: TurnOverride,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<()>> + Send + 'static>> {
    // Built inside the leader's turn and spawned: it runs as whoever runs that
    // turn, so a sub-agent of a chat a phone unlocked is open to it too.
    Box::pin(crate::chat_lock::carry(async move {
        run_send_entry(&ctx, &sink, &chat_id, parts, ov).await
    }))
}

pub fn definitions() -> Vec<Tool> {
    vec![
        spawn_definition(),
        send_definition(),
        collect_definition(),
        list_definition(),
        read_definition(),
    ]
}

fn spawn_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "spawn_subagent".into(),
            description:
                "Delegate a task to another zone in its own subchat and return its reply. \
                 `background: true` returns the subchat id at once and runs the subagent while \
                 you keep working — several of those in one message run a whole panel in \
                 parallel; read them back with `collect_subagents`. Reuse an existing subagent \
                 (`list_subchats`) instead of spawning a duplicate."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "zone_id": {
                        "type": "string",
                        "description": "The zone to assign as the subagent — its id or its exact (case-insensitive) name. Call list_zones if unsure. Give this or `agent`."
                    },
                    "agent": {
                        "type": "object",
                        "description": "Instead of a zone: a one-off helper made for this task. It only gets tools you have yourself.",
                        "properties": {
                            "name": { "type": "string", "description": "Short name shown for it, e.g. \"Explorer\"." },
                            "preset": { "type": "string", "enum": ["read_only", "research", "code", "everything"], "description": "Its toolset. read_only cannot change anything: the right choice for looking things up or reviewing." },
                            "tools": { "type": "array", "items": { "type": "string" }, "description": "Exact tool ids instead of a preset." },
                            "instructions": { "type": "string", "description": "Its system prompt: who it is and how to report back." },
                            "model": { "type": "string", "description": "A different model on the same provider, e.g. a cheaper one for simple lookups. Default: yours." }
                        },
                        "required": ["name"]
                    },
                    "initial_message": {
                        "type": "string",
                        "description": "The task/prompt to send to the subagent as its first message. Self-contained: it cannot ask you or the user anything."
                    },
                    "context_mode": {
                        "type": "string",
                        "enum": ["full", "task_only", "summary"],
                        "description": "How much context to give the subagent. 'task_only' (default): only initial_message. 'full': the whole current conversation is included as hidden context. 'summary': you have summarized the relevant context yourself inside initial_message."
                    },
                    "background": {
                        "type": "boolean",
                        "description": "Return the subchat id at once and run the subagent in the background instead of waiting for its reply. Default false."
                    },
                    "show": {
                        "type": "string",
                        "enum": ["none", "beside", "window"],
                        "description": "Let the user watch the subagent work: 'beside' opens its chat in a pane next to yours, 'window' floats it over the screen. Default 'none' — it is still in the sidebar under this chat."
                    }
                },
                "required": ["initial_message"]
            }),
        },
    }
}

fn send_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "send_subchat_message".into(),
            description:
                "Send a follow-up to a subchat you already have and return the reply. Cheaper and \
                 better informed than a fresh spawn — the subagent keeps its own context. \
                 `background: true` returns at once; collect with `collect_subagents`. A subagent \
                 still working gets the message at its next step."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "subchat_id": { "type": "string", "description": "The subchat id from spawn_subagent or list_subchats." },
                    "message": { "type": "string", "description": "The message to send to the subagent." },
                    "background": {
                        "type": "boolean",
                        "description": "Return at once and let the subagent work in the background. Default false."
                    }
                },
                "required": ["subchat_id", "message"]
            }),
        },
    }
}

fn collect_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "collect_subagents".into(),
            description:
                "Wait for background subagents and return their replies. Omit `subchat_ids` to \
                 collect every one in flight for this conversation; `timeout_seconds: 0` reports \
                 who has finished without waiting."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "subchat_ids": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Specific subchat ids to collect. Omit for all of this conversation's background subagents."
                    },
                    "timeout_seconds": {
                        "type": "integer",
                        "description": "How long to wait in total. Default 900. 0 = report status now and don't wait."
                    }
                }
            }),
        },
    }
}

fn list_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "list_subchats".into(),
            description:
                "List the subagents this conversation already has — id, zone, turns, the task \
                 each was given, and whether it is busy. Check before spawning so you reuse one \
                 that is already briefed."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {},
            }),
        },
    }
}

fn read_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "read_subchat".into(),
            description:
                "Read the full transcript of a subchat (every user/assistant turn) so you can \
                 review what the subagent has done so far."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "subchat_id": { "type": "string", "description": "The subchat id to read." }
                },
                "required": ["subchat_id"]
            }),
        },
    }
}

// ─── Execution ────────────────────────────────────────────────────────────────

pub const SPAWN: &str = "spawn_subagent";

/// The zone a `spawn_subagent` call hands work to, or a `change_zone` call the chat, when it is freer than the zone the agent answers as.
pub async fn freer_helper(db: &SqlitePool, agent: &crate::api::FromAgent, tool: &str, args: &Value) -> AppResult<Option<(String, Freer)>> {
    let named = match tool {
        SPAWN if !args["agent"].is_object() => "zone_id",
        super::zone::CHANGE => "zone",
        _ => return Ok(None),
    };
    let Some((zone, _)) = resolve_zone(db, &str_arg(args, named)).await? else { return Ok(None) };
    Ok(crate::api::credentials::helper_named(db, agent, &zone).await?.map(|f| (zone, f)))
}

/// Handing work to a freer zone is the user's yes, whatever the categories say. In a goal, where every question is answered
/// yes and refusals hold, one that refuses less is refused; so is any on a guest's turn.
pub fn handed(decision: Decision, freer: &Freer, guest: bool, autonomous: bool) -> Decision {
    match decision {
        d @ Decision::Deny { .. } => d,
        _ if guest || autonomous && freer.refuses_less => Decision::Deny { reason: not_handed(freer), rule: "helperZone" },
        d if autonomous => d,
        _ => Decision::Ask,
    }
}

fn not_handed(freer: &Freer) -> String {
    json!({ "error": format!("Nothing was started or switched: this hands work to {}. That needs the user's yes, and it has none here. Use a zone as strict as yours, or tell the user", freer.why), "error_kind": "denied" }).to_string()
}

/// `spawn_subagent` — resolve the target zone, enforce the depth limit, create a
/// subchat owned by the caller, send the first message, and return the new id +
/// the subagent's response (or, in background mode, just the id).
pub async fn spawn(
    args: &Value,
    ctx: &EngineCtx,
    sink: &StreamSink,
    caller_zone_id: Option<&str>,
    parent_chat_id: &str,
) -> AppResult<String> {
    let zone_query = str_arg(args, "zone_id");
    let initial_message = str_arg(args, "initial_message");
    let agent = args.get("agent").filter(|a| a.is_object());
    if initial_message.is_empty() || zone_query.is_empty() == agent.is_none() {
        return Ok(err("spawn_subagent requires 'initial_message' and exactly one of 'zone_id' or 'agent'"));
    }
    let context_mode = args
        .get("context_mode")
        .and_then(|v| v.as_str())
        .unwrap_or("task_only");
    let background = bool_arg(args, "background");

    // A one-off helper runs on its caller's zone row with a spec laid over it
    // (see `apply_agent_spec`), narrowed to the tools the caller has now.
    let spec = match agent {
        Some(a) => match agent_spec(&ctx.db, parent_chat_id, caller_zone_id, a).await? {
            Ok(spec) => Some(spec),
            Err(message) => return Ok(err(&message)),
        },
        None => None,
    };
    let (target_zone_id, target_zone_name) = match &spec {
        Some(spec) => match caller_zone_id {
            Some(z) if zone_exists(&ctx.db, z).await? => {
                (z.to_string(), spec["name"].as_str().unwrap_or("Helper").to_string())
            }
            Some(z) if z != crate::commands::messages::SIMPLE_ZONE_ID => return Ok(err(
                "the zone that asked for this has been deleted. Call list_zones and spawn again with zone_id instead of agent.",
            )),
            _ => return Ok(err("a one-off agent needs a calling zone; name a zone with zone_id instead")),
        },
        None => match resolve_zone(&ctx.db, &zone_query).await? {
            Some(z) => z,
            None => return Ok(err(&format!(
                "no zone matching '{zone_query}'. Call list_zones to see available zones."
            ))),
        },
    };

    if spec.is_none() {
        let agent = crate::api::FromAgent { chat: parent_chat_id.into(), zone: caller_zone_id.map(String::from) };
        // The turn loop asked the user (`handed`); without their yes to this zone it goes no further.
        if let Some(freer) = crate::api::credentials::helper_named(&ctx.db, &agent, &target_zone_id).await? {
            if !super::take_approval(parent_chat_id, SPAWN, &json!(target_zone_id)) {
                return Ok(not_handed(&freer));
            }
        }
    }

    // Enforce the configured subchat nesting depth to prevent runaway recursion.
    let depth = subchat_depth(&ctx.db, parent_chat_id).await?;
    let limit = depth_limit(&ctx.db).await;
    if depth + 1 > limit {
        return Ok(err(&format!(
            "subchat depth limit reached ({limit}); cannot spawn deeper. This subchat is already {depth} level(s) deep."
        )));
    }

    if background && !room_for_another(running_children(parent_chat_id).len()) {
        return Ok(err(&format!(
            "{MAX_RUNNING_CHILDREN} sub-agents are already running under this chat; call collect_subagents to wait for some to finish, then spawn the rest."
        )));
    }

    // The subagent shares the parent's project so filesystem/knowledge tools
    // resolve against the same directory and index.
    let parent_project_id: Option<String> =
        sqlx::query_scalar("SELECT project_id FROM chats WHERE id = ?1")
            .bind(parent_chat_id)
            .fetch_optional(&ctx.db)
            .await?
            .flatten();

    // Owned by the calling zone (the orchestrator) so its prompts render with
    // that avatar; assigned to the target zone, which answers. The caller may be
    // a synthetic Quick-chat zone that isn't a real row — fall back to the target
    // (always real) so the initiated_by_zone_id foreign key holds.
    let owner_zone_id: &str = match caller_zone_id {
        Some(z) if zone_exists(&ctx.db, z).await? => z,
        _ => &target_zone_id,
    };
    let subchat_id = new_id();
    let now = now_ts();
    let spec_json = spec.as_ref().map(|s| s.to_string());
    insert_subchat(&ctx.db, &subchat_id, parent_chat_id, &target_zone_name, &target_zone_id,
        parent_project_id.as_deref(), owner_zone_id, now, spec_json.as_deref()).await?;
    if spec.is_some() {
        // On its caller's zone, as the caller's chat keeps it.
        crate::zone_snapshot::copy(&ctx.db, parent_chat_id, &subchat_id).await?;
    }

    // Tell any open GUI a new chat exists so the sidebar shows the subchat live.
    sink.notify_chats_changed();
    // And open it, when asked, before it starts — the point is watching it work.
    if let Some(show @ ("beside" | "window")) = args.get("show").and_then(|v| v.as_str()) {
        sink.show_chat(&subchat_id, parent_chat_id, show);
    }

    let parts = build_parts(&ctx.db, parent_chat_id, &initial_message, context_mode).await?;

    if background {
        start_background(
            ctx,
            sink,
            &subchat_id,
            parts,
            parent_chat_id,
            &target_zone_name,
            &initial_message,
        );
        return Ok(json!({
            "status": "running",
            "subchat_id": subchat_id,
            "zone": { "id": target_zone_id, "name": target_zone_name },
            "note": "Working in the background. Keep going, then call collect_subagents for the reply.",
        })
        .to_string());
    }

    run_turn_boxed(ctx, sink, &subchat_id, parts).await?;

    let response = last_response(&ctx.db, &subchat_id).await?;
    let out = json!({
        "status": "ok",
        "subchat_id": subchat_id,
        "zone": { "id": target_zone_id, "name": target_zone_name },
        "response": response,
    });
    let mut out = with_outcome(&ctx.db, &subchat_id, out).await;
    with_conflicts(&ctx.db, parent_chat_id, &mut out).await;
    Ok(out.to_string())
}

/// Make the chat of a one-off helper the app starts for `starter`, the zone answering in `parent` (compete, team research). It runs on
/// that zone, as `parent` keeps it, whichever zone is the chat's own; for Quick chat, on none.
pub async fn helper_chat(db: &SqlitePool, parent: &str, starter: Option<&str>, name: &str, spec: &Value, work_dir: Option<&str>) -> AppResult<String> {
    let zone_id: Option<String> = sqlx::query_scalar("SELECT id FROM zones WHERE id = ?1").bind(starter).fetch_optional(db).await?;
    // What makes it a sub-agent's chat: any zone will do.
    let owner: Option<String> = match &zone_id {
        Some(z) => Some(z.clone()),
        None => sqlx::query_scalar("SELECT id FROM zones WHERE chat_id IS NULL ORDER BY created_at LIMIT 1").fetch_optional(db).await?,
    };
    let owner = owner.ok_or_else(|| crate::error::AppError::Invalid("there is no zone to run this on; make one first".into()))?;
    let (id, now) = (new_id(), now_ts());
    sqlx::query(
        "INSERT INTO chats (id, title, zone_id, project_id, parent_chat_id, initiated_by_zone_id, created_at, updated_at, agent_spec, work_dir)
         VALUES (?1, ?2, ?3, (SELECT project_id FROM chats WHERE id = ?4), ?4, ?5, ?6, ?6, ?7, ?8)",
    )
    .bind(&id)
    .bind(format!("↳ {name}"))
    .bind(&zone_id)
    .bind(parent)
    .bind(&owner)
    .bind(now)
    .bind(spec.to_string())
    .bind(work_dir)
    .execute(db)
    .await?;
    crate::zone_snapshot::copy(db, parent, &id).await?;
    Ok(id)
}

/// Held from naming a sub-agent to inserting its chat. One process owns the database.
static NAMING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Make the sub-agent's chat, named and inserted under one lock: two lanes spawning
/// the same zone at once would otherwise both read the name as free and both take it.
#[allow(clippy::too_many_arguments)]
async fn insert_subchat(
    db: &SqlitePool,
    id: &str,
    parent_chat_id: &str,
    zone_name: &str,
    zone_id: &str,
    project_id: Option<&str>,
    owner_zone_id: &str,
    now: i64,
    spec: Option<&str>,
) -> AppResult<()> {
    let _naming = NAMING.lock().await;
    let title = distinct_title(db, parent_chat_id, zone_name).await?;
    sqlx::query(
        "INSERT INTO chats (id, title, zone_id, project_id, parent_chat_id, initiated_by_zone_id, created_at, updated_at, agent_spec)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8)",
    )
    .bind(id)
    .bind(&title)
    .bind(zone_id)
    .bind(project_id)
    .bind(parent_chat_id)
    .bind(owner_zone_id)
    .bind(now)
    .bind(spec)
    .execute(db)
    .await?;
    Ok(())
}

/// A sub-agent title no sibling has: a second "Audit tools" under one lead
/// makes the first "↳ Audit tools A" and itself "↳ Audit tools B".
async fn distinct_title(db: &SqlitePool, parent_chat_id: &str, name: &str) -> AppResult<String> {
    let base = format!("↳ {name}");
    let taken: Vec<String> = sqlx::query_scalar(
        "SELECT title FROM chats WHERE parent_chat_id = ?1 AND initiated_by_zone_id IS NOT NULL
            AND (title = ?2 OR (substr(title, 1, length(?2) + 1) = ?2 || ' ' AND length(title) <= length(?2) + 3))",
    )
    .bind(parent_chat_id)
    .bind(&base)
    .fetch_all(db)
    .await?;
    if taken.is_empty() {
        return Ok(base);
    }
    sqlx::query("UPDATE chats SET title = ?2 || ' A' WHERE parent_chat_id = ?1 AND initiated_by_zone_id IS NOT NULL AND title = ?2")
        .bind(parent_chat_id)
        .bind(&base)
        .execute(db)
        .await?;
    let label = |n: usize| if n < 26 { format!("{base} {}", (b'A' + n as u8) as char) } else { format!("{base} {}", n + 1) };
    // The first letter after A that no sibling holds: one deleted leaves a gap
    // that a count would hand out again over a live one.
    Ok((1..).map(label).find(|t| !taken.contains(t)).expect("an unbounded range finds one"))
}

/// Edit conflicts between the team's agents since the lead last heard, so it
/// can re-slice the work without reading the board.
async fn with_conflicts(db: &SqlitePool, leader: &str, out: &mut Value) {
    let conflicts = crate::tools::teamwork::new_conflicts(db, leader).await;
    if !conflicts.is_empty() {
        out["conflicts"] = json!(conflicts);
    }
}

/// `send_subchat_message` — send a follow-up to an existing subchat and return
/// the subagent's response (or, in background mode, return at once).
pub async fn send(args: &Value, ctx: &EngineCtx, sink: &StreamSink, chat_id: &str) -> AppResult<String> {
    let subchat_id = str_arg(args, "subchat_id");
    let message = str_arg(args, "message");
    if subchat_id.is_empty() || message.is_empty() {
        return Ok(err("send_subchat_message requires 'subchat_id' and 'message'"));
    }
    if !ours(&ctx.db, chat_id, &subchat_id).await? {
        return Ok(err(&not_ours(&subchat_id)));
    }
    // A sub-agent still working gets it as the user's mid-turn note does: at its
    // next step, or as a follow-up turn if it finishes first. Starting a second
    // turn would interleave two in one transcript.
    let asks = crate::triggers::restart::asks_first(&ctx.db, chat_id).await;
    if asks {
        // Before it reads the message: a turn already at work keeps to the rule from here on.
        crate::triggers::restart::ask_for_now(&ctx.db, &subchat_id).await?;
    }
    if steer_if_running(&subchat_id, &message, asks) {
        return Ok(json!({
            "status": "running",
            "subchat_id": subchat_id,
            "note": "Delivered to the running sub-agent: it reads this at its next step. \
                     Call collect_subagents for its reply, which will cover it.",
        })
        .to_string());
    }

    // The user's own turn in that chat: a message sent now would only be queued behind it, and the reply read back be an old one.
    if ctx.active_streams.read().await.contains_key(&subchat_id) {
        return Ok(err("That sub-agent is answering the user in its own chat right now, so nothing was sent. Go on with other work, then send it again."));
    }

    let background = bool_arg(args, "background");
    let parts = vec![InputPart::Text { text: message.clone() }];

    if background {
        let (parent_chat_id, zone_name) = subchat_meta(&ctx.db, &subchat_id).await?;
        start_background(
            ctx,
            sink,
            &subchat_id,
            parts,
            &parent_chat_id,
            &zone_name,
            &message,
        );
        return Ok(json!({
            "status": "running",
            "subchat_id": subchat_id,
            "note": "Working in the background. Keep going, then call collect_subagents for the reply.",
        })
        .to_string());
    }

    run_turn_boxed(ctx, sink, &subchat_id, parts).await?;

    let response = last_response(&ctx.db, &subchat_id).await?;
    let out = json!({ "status": "ok", "subchat_id": subchat_id, "response": response });
    Ok(with_outcome(&ctx.db, &subchat_id, out).await.to_string())
}

/// `collect_subagents` — wait for background runs and return their replies.
pub async fn collect(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let requested: Vec<String> = args
        .get("subchat_ids")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();

    let named = !requested.is_empty();
    // Snapshot the registry rather than holding its lock across the waits below.
    let ids: Vec<String> = if requested.is_empty() {
        let map = pending().lock().unwrap();
        let mut ids: Vec<(i64, String)> = map
            .iter()
            .filter(|(_, p)| p.parent_chat_id == chat_id)
            .map(|(id, p)| (p.started_at, id.clone()))
            .collect();
        ids.sort();
        ids.into_iter().map(|(_, id)| id).collect()
    } else {
        requested
    };

    if ids.is_empty() {
        return Ok(json!({
            "status": "ok",
            "collected": [],
            "note": "No background subagents are in flight for this conversation. Spawn one with background:true, or read a finished subchat with read_subchat.",
        })
        .to_string());
    }

    let secs = args
        .get("timeout_seconds")
        .and_then(|v| v.as_u64())
        .unwrap_or(DEFAULT_COLLECT_TIMEOUT_SECS)
        .min(MAX_COLLECT_TIMEOUT_SECS);
    let deadline = Instant::now() + Duration::from_secs(secs);

    let mut results: Vec<Value> = Vec::with_capacity(ids.len());
    let mut still_running = 0usize;

    for id in &ids {
        // Named ids are checked; the default list is this conversation's own runs already.
        if named && !ours(db, chat_id, id).await? {
            results.push(json!({ "subchat_id": id, "status": "not_found", "note": not_ours(id) }));
            continue;
        }
        // Take the receiver (and metadata) for this id, if it is a background run.
        let entry = {
            let map = pending().lock().unwrap();
            map.get(id)
                .map(|p| (p.state.clone(), p.zone_name.clone(), p.started_at))
        };

        let (state, zone_name, started_at) = match entry {
            Some(e) => e,
            None => {
                // Not a background run (already collected, or spawned blocking).
                // Its transcript is still the answer, so read it out rather than
                // making the model work out why the id "doesn't exist".
                let response = last_response(db, id).await?;
                let (_, zone_name) = subchat_meta(db, id).await.unwrap_or_default();
                let out = json!({
                    "subchat_id": id,
                    "zone": zone_name,
                    "status": if response.is_empty() { "unknown" } else { "ok" },
                    "response": response,
                    "note": "Not an in-flight background run — this is the subchat's latest reply.",
                });
                results.push(with_outcome(db, id, out).await);
                continue;
            }
        };

        let mut rx = state;
        let remaining = deadline.saturating_duration_since(Instant::now());
        let outcome: RunState = if !matches!(*rx.borrow(), RunState::Running) {
            rx.borrow().clone()
        } else if remaining.is_zero() {
            RunState::Running
        } else {
            match timeout(remaining, rx.wait_for(|s| !matches!(s, RunState::Running))).await {
                // The runner published a terminal state.
                Ok(Ok(state)) => (*state).clone(),
                // Sender dropped without publishing — the task died (panic).
                Ok(Err(_)) => RunState::Failed("the subagent run ended unexpectedly".into()),
                Err(_) => RunState::Running,
            }
        };

        match outcome {
            RunState::Running => {
                still_running += 1;
                results.push(json!({
                    "subchat_id": id,
                    "zone": zone_name,
                    "status": "still_running",
                    "running_for_seconds": (now_ts() - started_at) / 1000,
                }));
            }
            // Whatever a failed one managed to write before failing is still useful.
            RunState::Done | RunState::Failed(_) => {
                let earlier = pending().lock().unwrap().remove(id).map(|p| p.earlier).unwrap_or_default();
                let mut out = json!({
                    "subchat_id": id,
                    "zone": zone_name,
                    "status": "ok",
                    "response": with_earlier(&earlier, last_response(db, id).await?),
                });
                if let RunState::Failed(e) = outcome {
                    out["status"] = json!("failed");
                    out["error"] = json!(e);
                }
                results.push(with_outcome(db, id, out).await);
            }
        }
    }

    let mut out = json!({ "status": "ok", "collected": results });
    with_conflicts(db, chat_id, &mut out).await;
    if still_running > 0 {
        out["still_running"] = json!(still_running);
        out["note"] = json!(
            "Some subagents are still working. Do other useful work, then call collect_subagents \
             again for the rest — don't re-spawn them."
        );
    }
    Ok(out.to_string())
}

/// `list_subchats` — the subagents this chat already owns, so a leader reuses
/// them instead of spawning a fresh one per question.
pub async fn list(db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let rows: Vec<(String, Option<String>, i64, i64)> = sqlx::query_as(
        "SELECT c.id,
                z.name,
                (SELECT COUNT(*) FROM messages m
                  WHERE m.chat_id = c.id AND m.zone_id IS NULL
                    AND m.role IN ('user', 'assistant')) AS turns,
                c.updated_at
           FROM chats c LEFT JOIN zones z ON z.id = c.zone_id
          WHERE c.parent_chat_id = ?1 AND c.initiated_by_zone_id IS NOT NULL AND c.deleting_at IS NULL
          ORDER BY c.created_at ASC",
    )
    .bind(chat_id)
    .fetch_all(db)
    .await?;

    let mut out: Vec<Value> = Vec::with_capacity(rows.len());
    for (id, zone_name, turns, updated_at) in rows {
        out.push(json!({
            "subchat_id": id,
            "zone": zone_name.unwrap_or_else(|| "unknown".into()),
            "turns": turns,
            "task": truncate(&first_task(db, &id).await?, 200),
            "busy": is_running(&id),
            "updated_at": updated_at,
        }));
    }

    Ok(json!({
        "status": "ok",
        "subchats": out,
        "note": if out.is_empty() {
            "No subagents yet — spawn_subagent creates one."
        } else {
            "Continue one of these with send_subchat_message rather than spawning a duplicate."
        },
    })
    .to_string())
}

/// `read_subchat` — return the full user/assistant transcript of a subchat.
pub async fn read(args: &Value, db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let subchat_id = str_arg(args, "subchat_id");
    if subchat_id.is_empty() {
        return Ok(err("read_subchat requires 'subchat_id'"));
    }
    if !ours(db, chat_id, &subchat_id).await? {
        return Ok(err(&not_ours(&subchat_id)));
    }
    let transcript = transcript(db, &subchat_id).await?;
    Ok(json!({ "status": "ok", "subchat_id": subchat_id, "transcript": transcript }).to_string())
}

// ─── Background runs ──────────────────────────────────────────────────────────

/// Register a background run and drive its turn on a detached task. Returns as
/// soon as the task is spawned; the turn publishes `Done`/`Failed` when it ends.
fn start_background(
    ctx: &EngineCtx,
    sink: &StreamSink,
    subchat_id: &str,
    parts: Vec<InputPart>,
    parent_chat_id: &str,
    zone_name: &str,
    task: &str,
) {
    let (tx, rx) = watch::channel(RunState::Running);
    {
        let mut map = pending().lock().unwrap();
        // A reply nobody collected is stale after a few hours — the transcript is
        // still on disk, so all that is dropped here is the bookkeeping. Without
        // this the registry only ever grows for the life of the process.
        let cutoff = now_ts() - STALE_RUN_MS;
        map.retain(|_, p| {
            matches!(*p.state.borrow(), RunState::Running) || p.started_at > cutoff
        });
        map.insert(
            subchat_id.to_string(),
            Pending {
                parent_chat_id: parent_chat_id.to_string(),
                zone_name: zone_name.to_string(),
                task: truncate(task, 200),
                started_at: now_ts(),
                state: rx,
                lead_sent: Vec::new(),
                earlier: Vec::new(),
            },
        );
    }

    let ctx = ctx.clone();
    let sink = sink.clone();
    let chat_id = subchat_id.to_string();
    let mut ov = agent_turn(); // now: a Stop may come before the task has begun
    tokio::spawn(async move {
        let mut parts = parts;
        loop {
            // The user may have started a turn of their own here meanwhile: this one would come straight back, over and over.
            while ctx.active_streams.read().await.contains_key(&chat_id) {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            let result = run_turn_owned_as(ctx.clone(), sink.clone(), chat_id.clone(), parts, ov).await;
            let state = match result {
                // A provider's error ends the turn without being returned: the turn's own log says it.
                Ok(()) => match turn_error(&ctx.db, &chat_id).await {
                    Some(why) => RunState::Failed(why),
                    None => RunState::Done,
                },
                Err(e) => {
                    tracing::warn!("background subagent {chat_id} failed: {e}");
                    RunState::Failed(e.to_string())
                }
            };
            let next_ov = agent_turn(); // before the queue is taken: a Stop later than that finds nothing in it to hold
            let settled = settle(&chat_id, state, &tx);
            let going = settled.as_ref().map(|(_, _, ov)| ov.from_queue.as_slice()).unwrap_or_default();
            crate::commands::pending::sync_chat_but(&ctx.db, &chat_id, going).await;
            match settled {
                Some((next, asked, TurnOverride { asks_first, zone_id, model, from_queue, .. })) => {
                    keep_reply(&ctx.db, &chat_id, asked).await;
                    parts = next;
                    ov = TurnOverride { asks_first, zone_id, model, from_queue, ..next_ov };
                }
                None => break,
            }
        }
        // The sidebar shows subchat activity; a background run finishing is the
        // one state change no open chat's stream would otherwise announce.
        sink.notify_chats_changed();
    });
}

/// Queue `message` for a background run still in flight, under the registry's
/// lock so it cannot slip in after [`settle`] has looked. False when the
/// sub-agent is not running.
fn steer_if_running(subchat_id: &str, message: &str, asks: bool) -> bool {
    let mut map = pending().lock().unwrap();
    let Some(p) = map.get_mut(subchat_id).filter(|p| matches!(*p.state.borrow(), RunState::Running)) else {
        return false;
    };
    p.lead_sent.push(crate::commands::pending::push_as(subchat_id, None, message.to_string(), vec![], crate::commands::pending::Mode::Steer, Default::default(), asks, true, Some(stops_so_far())));
    true
}

/// A background turn has ended: a message sent too late for its last step is
/// the next turn's input, with the texts of those a user (not the lead) sent;
/// otherwise the run's end is published. A failed run holds what was queued,
/// as any failed turn does.
fn settle(chat_id: &str, state: RunState, tx: &watch::Sender<RunState>) -> Option<(Vec<InputPart>, Vec<String>, TurnOverride)> {
    let map = pending().lock().unwrap();
    let mut left = crate::commands::pending::take_all(chat_id);
    left.retain(|p| !p.stopped(chat_id));
    if left.is_empty() || state != RunState::Done {
        if !left.is_empty() {
            crate::commands::pending::hold(chat_id, left);
        }
        // A dropped receiver (nobody collected) is fine — the transcript is on
        // disk either way.
        let _ = tx.send(state);
        return None;
    }
    let left = crate::commands::pending::alike(chat_id, left);
    let lead = map.get(chat_id).map(|p| p.lead_sent.as_slice()).unwrap_or_default();
    let asked = left.iter().filter(|q| !lead.contains(&q.id)).map(|q| q.text.clone()).collect();
    Some((crate::commands::pending::as_parts(&left), asked, crate::commands::pending::turn_of(&left)))
}

/// A follow-up turn is about to start in `chat_id`: when it is a background
/// sub-agent's and a user's message (not the lead's) starts it, keep the reply
/// so far for `collect_subagents`. The send loop drains a user's queued message
/// itself, so it calls this too.
pub async fn keep_follow_up(db: &SqlitePool, chat_id: &str, queued: &[crate::commands::pending::Pending]) {
    let asked = {
        let map = pending().lock().unwrap();
        let Some(p) = map.get(chat_id) else { return };
        queued.iter().filter(|q| !p.lead_sent.contains(&q.id)).map(|q| q.text.clone()).collect()
    };
    keep_reply(db, chat_id, asked).await;
}

async fn keep_reply(db: &SqlitePool, chat_id: &str, asked: Vec<String>) {
    if asked.is_empty() {
        return;
    }
    let reply = last_response(db, chat_id).await.unwrap_or_default();
    if let Some(p) = pending().lock().unwrap().get_mut(chat_id) {
        p.earlier.push((reply, asked.join("\n\n")));
    }
}

/// A background run's reply for the lead. When a user's message started a
/// further turn, the reply to the task comes first and each exchange after it
/// is labelled, so the lead neither loses its answer nor mistakes the user's
/// question for its own.
fn with_earlier(earlier: &[(String, String)], last: String) -> String {
    let Some((first, _)) = earlier.first() else { return last };
    let mut out = format!("Reply to your task:\n{first}");
    for (i, (_, asked)) in earlier.iter().enumerate() {
        let reply = earlier.get(i + 1).map_or(last.as_str(), |(r, _)| r.as_str());
        out.push_str(&format!("\n\nThen the user asked: \"{asked}\"\nand it replied:\n{reply}"));
    }
    out
}

/// True when a background run for this subchat is still in flight.
fn is_running(subchat_id: &str) -> bool {
    pending()
        .lock()
        .unwrap()
        .get(subchat_id)
        .map_or(false, |p| matches!(*p.state.borrow(), RunState::Running))
}

/// Background sub-agents one chat may have running at once. The step's blocking spawns now start side by side
/// (`fan_out`), and a model can ask for dozens in one step: each is a streaming turn, so the width is capped and the
/// rest are told to collect first.
pub const MAX_RUNNING_CHILDREN: usize = 8;

/// Whether one more background sub-agent may start under a chat that has `running` already.
pub fn room_for_another(running: usize) -> bool {
    running < MAX_RUNNING_CHILDREN
}

/// Every helper under a chat, running or not, at every depth.
pub async fn helpers_of(db: &SqlitePool, chat_id: &str) -> Vec<String> {
    sqlx::query_scalar(
        "WITH RECURSIVE d(id) AS (
            SELECT ?1
            UNION
            SELECT c.id FROM chats c JOIN d ON c.parent_chat_id = d.id WHERE c.initiated_by_zone_id IS NOT NULL
         ) SELECT id FROM d WHERE id != ?1",
    )
    .bind(chat_id)
    .fetch_all(db)
    .await
    .unwrap_or_default()
}

/// How many generations of background subagents cancellation walks. The depth
/// limit setting caps nesting well below this; the bound only exists so a cyclic
/// parent link can't make the walk spin.
pub const MAX_CANCEL_DEPTH: usize = 8;

/// Ids of every in-flight background subagent under `parent_chat_id`. Used by
/// cancellation to stop children along with the chat that spawned them.
pub fn running_children(parent_chat_id: &str) -> Vec<String> {
    pending()
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, p)| {
            p.parent_chat_id == parent_chat_id && matches!(*p.state.borrow(), RunState::Running)
        })
        .map(|(id, _)| id.clone())
        .collect()
}

/// A one-line summary of the background subagents a chat has in flight, for the
/// leader's turn preamble. `None` when there are none.
pub fn in_flight_summary(parent_chat_id: &str) -> Option<String> {
    let map = pending().lock().unwrap();
    let mut lines: Vec<String> = map
        .iter()
        .filter(|(_, p)| p.parent_chat_id == parent_chat_id)
        .map(|(id, p)| {
            let state = match &*p.state.borrow() {
                RunState::Running => "working",
                RunState::Done => "finished, uncollected",
                RunState::Failed(_) => "failed, uncollected",
            };
            format!("• {} [{}] — {} ({})", p.zone_name, id, p.task, state)
        })
        .collect();
    if lines.is_empty() {
        return None;
    }
    lines.sort();
    Some(lines.join("\n"))
}

// ─── Helpers ──────────────────────────────────────────────────────────────────

/// Build a one-off agent's spec from the `agent` argument: its tools are the
/// preset's (or the given list), kept only where the `caller` (the zone calling, in that chat) has them itself, so
/// a helper never reaches further than whoever made it. `Err` is a message for
/// the model.
async fn agent_spec(db: &SqlitePool, parent_chat_id: &str, caller: Option<&str>, agent: &Value) -> AppResult<Result<Value, String>> {
    let name = agent.get("name").and_then(Value::as_str).map(str::trim).unwrap_or("");
    if name.is_empty() {
        return Ok(Err("agent.name is required".into()));
    }
    let (wanted, read_only): (Vec<String>, bool) = match agent.get("preset").and_then(Value::as_str) {
        Some(id) => match crate::tools::presets::find(id) {
            Some(p) => (p.tools.iter().map(|t| t.to_string()).collect(), p.read_only),
            None => return Ok(Err(format!("no tool preset '{id}': use read_only, research, code or everything"))),
        },
        None => (
            agent
                .get("tools")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())
                .unwrap_or_default(),
            false,
        ),
    };
    let (caller, _) = crate::commands::messages::answering_zone(db, parent_chat_id, caller).await?;
    let mine: Vec<String> = serde_json::from_str(&caller.tools_enabled).unwrap_or_default();
    let tools: Vec<String> = wanted.into_iter().filter(|t| mine.contains(t)).collect();
    Ok(Ok(json!({
        "name": name,
        "tools": tools,
        // A read-only caller makes read-only helpers, whatever preset it asks for.
        "read_only": read_only || crate::tools::presets::is_read_only(&caller.tool_config),
        "instructions": agent.get("instructions").and_then(Value::as_str).unwrap_or(""),
        "model": agent.get("model").and_then(Value::as_str).unwrap_or(""),
    })))
}

/// Lay a one-off agent's spec over the zone its chat resolved to (0.20.0): its
/// name, its instructions in place of the caller's prompt, its tools, and
/// optionally its model. A chat with no spec is left alone. Returns the
/// spec's provider when it names one (the reviewer's, 0.24), which the caller
/// swaps in for the zone's.
pub async fn apply_agent_spec(db: &SqlitePool, chat_id: &str, zone: &mut crate::db::models::Zone) -> Option<String> {
    let raw: Option<String> = sqlx::query_scalar("SELECT agent_spec FROM chats WHERE id = ?1")
        .bind(chat_id)
        .fetch_optional(db)
        .await
        .ok()
        .flatten()
        .flatten();
    let spec = raw.and_then(|r| serde_json::from_str::<Value>(&r).ok())?;
    overlay_spec(&spec, zone);
    spec.get("provider_id").and_then(Value::as_str).filter(|p| !p.is_empty()).map(str::to_string)
}

fn overlay_spec(spec: &Value, zone: &mut crate::db::models::Zone) {
    let text = |k: &str| spec.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    if let Some(name) = text("name") {
        zone.name = name.to_string();
    }
    zone.system_prompt = Some(text("instructions").map(String::from).unwrap_or_else(|| {
        "You are a helper another agent started for one task. Do it with the tools you have, \
         then report what you found or did, plainly and completely: your reply is all it will see."
            .to_string()
    }));
    if let Some(model) = text("model") {
        zone.model = model.to_string();
    }
    zone.tools_enabled = spec.get("tools").map(Value::to_string).unwrap_or_else(|| "[]".into());
    let mut config: Value = serde_json::from_str(&zone.tool_config).unwrap_or_else(|_| json!({}));
    if let Some(obj) = config.as_object_mut() {
        // The caller's description rewrites were written for the caller's job.
        obj.remove("tool_descriptions");
        if spec.get("read_only").and_then(Value::as_bool) == Some(true) {
            obj.insert("read_only".into(), json!(true));
        } else {
            obj.remove("read_only");
        }
    }
    zone.tool_config = config.to_string();
    zone.is_leader = false;
}

fn str_arg(args: &Value, key: &str) -> String {
    args.get(key).and_then(|v| v.as_str()).unwrap_or("").trim().to_string()
}

/// Two or more blocking `spawn_subagent` calls in one step would run one after
/// another (the step's calls are answered in order); started in the background
/// they all run at once, and the model collects the replies. Returns how many
/// calls were switched.
pub fn fan_out(calls: &mut [crate::llm::types::ToolCall]) -> usize {
    let blocking = |c: &crate::llm::types::ToolCall| {
        c.function.name == "spawn_subagent"
            && serde_json::from_str::<Value>(&c.function.arguments).map_or(false, |a| a.is_object() && !bool_arg(&a, "background"))
    };
    if calls.iter().filter(|c| blocking(c)).count() < 2 {
        return 0;
    }
    let mut n = 0;
    for c in calls.iter_mut().filter(|c| blocking(c)) {
        let mut a: Value = serde_json::from_str(&c.function.arguments).unwrap_or(Value::Null);
        a["background"] = json!(true);
        c.function.arguments = a.to_string();
        n += 1;
    }
    n
}

/// Read a boolean argument, tolerating the string forms small models emit.
fn bool_arg(args: &Value, key: &str) -> bool {
    match args.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => matches!(s.trim().to_lowercase().as_str(), "true" | "yes" | "1"),
        Some(Value::Number(n)) => n.as_i64().map_or(false, |i| i != 0),
        _ => false,
    }
}

fn err(message: &str) -> String {
    json!({ "error": message }).to_string()
}

/// Trim to `max` chars on a char boundary, marking the cut.
fn truncate(s: &str, max: usize) -> String {
    let s = s.trim().replace('\n', " ");
    if s.chars().count() <= max {
        return s;
    }
    let cut: String = s.chars().take(max).collect();
    format!("{cut}…")
}

/// Resolve a zone by id or exact case-insensitive name. Returns None if there's
/// no unambiguous match.
async fn resolve_zone(db: &SqlitePool, query: &str) -> AppResult<Option<(String, String)>> {
    let matches: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, name FROM zones WHERE id = ?1 OR (chat_id IS NULL AND lower(name) = lower(?1))",
    )
    .bind(query)
    .fetch_all(db)
    .await?;
    Ok(match matches.as_slice() {
        [one] => Some(one.clone()),
        _ => None,
    })
}

/// True when a zone row with this id exists.
async fn zone_exists(db: &SqlitePool, zone_id: &str) -> AppResult<bool> {
    let row: Option<String> = sqlx::query_scalar("SELECT id FROM zones WHERE id = ?1")
        .bind(zone_id)
        .fetch_optional(db)
        .await?;
    Ok(row.is_some())
}

/// True when the chat exists and is a subchat (owned by a zone).
async fn is_subchat(db: &SqlitePool, chat_id: &str) -> AppResult<bool> {
    let row: Option<Option<String>> =
        sqlx::query_scalar("SELECT initiated_by_zone_id FROM chats WHERE id = ?1")
            .bind(chat_id)
            .fetch_optional(db)
            .await?;
    Ok(matches!(row, Some(Some(_))))
}

/// A subchat of the caller's own conversation (the family `session_root` names).
/// Another conversation's subchats, and chats that are no subchat at all, are
/// not this model's to read, message or collect: an id was enough before
/// (sweep 24), which reached a locked chat's latest reply through collect_subagents.
async fn ours(db: &SqlitePool, caller: &str, id: &str) -> AppResult<bool> {
    use crate::tools::teamwork::session_root;
    Ok(is_subchat(db, id).await? && session_root(db, id).await? == session_root(db, caller).await?)
}

fn not_ours(id: &str) -> String {
    format!("'{id}' is not a subchat of this conversation. list_subchats shows the ones it has.")
}

/// A subchat's parent chat id and answering zone name.
async fn subchat_meta(db: &SqlitePool, subchat_id: &str) -> AppResult<(String, String)> {
    let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT c.parent_chat_id, z.name FROM chats c
         LEFT JOIN zones z ON z.id = c.zone_id WHERE c.id = ?1",
    )
    .bind(subchat_id)
    .fetch_optional(db)
    .await?;
    let (parent, zone) = row.unwrap_or((None, None));
    Ok((parent.unwrap_or_default(), zone.unwrap_or_else(|| "unknown".into())))
}

/// The brief a subchat was opened with (its first user message).
async fn first_task(db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let content: Option<String> = sqlx::query_scalar(
        "SELECT content FROM messages
         WHERE chat_id = ?1 AND zone_id IS NULL AND role = 'user'
         ORDER BY created_at ASC LIMIT 1",
    )
    .bind(chat_id)
    .fetch_optional(db)
    .await?;
    Ok(content.map(|c| extract_text(&c)).unwrap_or_default())
}

/// How many subchat levels deep `chat_id` is (a root chat is 0). Walks the
/// `parent_chat_id` chain, counting each ancestor that is itself a subchat.
async fn subchat_depth(db: &SqlitePool, chat_id: &str) -> AppResult<i64> {
    let mut depth = 0i64;
    let mut cur = chat_id.to_string();
    // Bounded by a hard cap so a cyclic parent link can never loop forever.
    for _ in 0..64 {
        let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT parent_chat_id, initiated_by_zone_id FROM chats WHERE id = ?1",
        )
        .bind(&cur)
        .fetch_optional(db)
        .await?;
        match row {
            Some((Some(parent), Some(_owner))) => {
                depth += 1;
                cur = parent;
            }
            _ => break,
        }
    }
    Ok(depth)
}

/// Configured subchat depth limit from app settings, or the default.
async fn depth_limit(db: &SqlitePool) -> i64 {
    let raw: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'app_settings'")
            .fetch_optional(db)
            .await
            .ok()
            .flatten()
            .flatten();
    raw.and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("subchatDepthLimit").and_then(|n| n.as_i64()))
        .filter(|n| *n > 0)
        .unwrap_or(DEFAULT_DEPTH_LIMIT)
}

/// Build the input parts for the subagent's first message based on context mode.
/// `full` prepends the parent transcript as hidden context (sent to the model,
/// invisible in the UI); `task_only`/`summary` send the message alone.
async fn build_parts(
    db: &SqlitePool,
    parent_chat_id: &str,
    initial_message: &str,
    context_mode: &str,
) -> AppResult<Vec<InputPart>> {
    let mut parts = Vec::new();
    if context_mode == "full" {
        let convo = transcript(db, parent_chat_id).await?;
        if !convo.trim().is_empty() {
            parts.push(InputPart::HiddenText {
                text: format!(
                    "Context — the conversation that led to this task:\n\n{convo}\n\n---\n"
                ),
            });
        }
    }
    parts.push(InputPart::Text { text: initial_message.to_string() });
    Ok(parts)
}

/// Plain-text transcript of a chat's primary user/assistant turns.
pub(crate) async fn transcript(db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT role, content FROM messages
         WHERE chat_id = ?1 AND zone_id IS NULL AND role IN ('user', 'assistant')
         ORDER BY created_at ASC",
    )
    .bind(chat_id)
    .fetch_all(db)
    .await?;
    let mut out = String::new();
    for (role, content) in rows {
        let text = extract_text(&content);
        if text.trim().is_empty() {
            continue;
        }
        let label = if role == "user" { "User" } else { "Assistant" };
        out.push_str(&format!("{label}: {text}\n\n"));
    }
    Ok(out.trim_end().to_string())
}

/// Why the chat's latest turn failed, if it did (one stopped, or by a limit, did not).
async fn turn_error(db: &SqlitePool, subchat_id: &str) -> Option<String> {
    crate::commands::messages::resume::stop_reason(db, subchat_id).await.filter(|why| why.starts_with(TURN_FAILED))
}
const TURN_FAILED: &str = "The turn failed";

/// A sub-agent's result for its leader: `ok`, `failed` with why, or `stopped` with why (0.22.0).
pub(crate) async fn with_outcome(db: &SqlitePool, subchat_id: &str, mut out: Value) -> Value {
    if let Some(why) = crate::commands::messages::resume::stop_reason(db, subchat_id).await {
        // A turn that ended on an error is not one somebody stopped: said so, or the leader takes it for one cut short.
        if why.starts_with(TURN_FAILED) {
            out["status"] = json!("failed");
            out["failed"] = json!(format!("The sub-agent failed, so this is not a finished answer. {why}"));
        } else {
            out["status"] = json!("stopped");
            out["stopped"] = json!(why);
        }
    }
    out
}

/// Last assistant turn's text for a chat (the subagent's response).
pub(crate) async fn last_response(db: &SqlitePool, chat_id: &str) -> AppResult<String> {
    let content: Option<String> = sqlx::query_scalar(
        "SELECT content FROM messages
         WHERE chat_id = ?1 AND zone_id IS NULL AND role = 'assistant'
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(chat_id)
    .fetch_optional(db)
    .await?;
    Ok(content.map(|c| extract_text(&c)).unwrap_or_default())
}

/// The answer to what was sent at `since`: empty when that turn said nothing, and not what the chat answered to a message
/// the user wrote meanwhile, which is run in the same go.
pub(crate) async fn response_since(db: &SqlitePool, chat_id: &str, since: i64) -> AppResult<String> {
    let rows: Vec<(String, String, Option<String>)> =
        sqlx::query_as("SELECT role, content, tool_calls FROM messages WHERE chat_id = ?1 AND zone_id IS NULL AND role IN ('user', 'assistant') AND created_at >= ?2 ORDER BY created_at, rowid")
            .bind(chat_id)
            .bind(since)
            .fetch_all(db)
            .await?;
    let (mut said, mut last) = (None, String::new());
    for (role, content, calls) in rows {
        if role == "user" {
            if said.is_some() {
                break;
            }
            continue;
        }
        last = extract_text(&content);
        if calls.is_none_or(|c| matches!(c.trim(), "" | "[]")) && !last.trim().is_empty() {
            said = Some(last.clone());
        }
    }
    Ok(said.unwrap_or(last))
}

/// Pull the concatenated text from a stored message content JSON (an array of
/// content parts). Falls back to the raw string if it isn't the expected shape.
fn extract_text(content: &str) -> String {
    match serde_json::from_str::<Value>(content) {
        Ok(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| {
                if p.get("type").and_then(|t| t.as_str()) == Some("text") {
                    p.get("text").and_then(|t| t.as_str())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join("\n\n"),
        _ => content.to_string(),
    }
}

#[cfg(test)]
mod agent_tests {
    use super::*;

    async fn pool_with_caller(tools: &str, tool_config: &str) -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&pool).await.unwrap();
        sqlx::query("INSERT INTO providers (id, name, base_url, default_model, created_at) VALUES ('p', 'p', 'http://x', 'm', 0)")
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, provider_id, model, system_prompt, tools_enabled, tool_config, is_leader, created_at, updated_at)
                     VALUES ('lead', 'Leader', 'p', 'm', 'You lead.', ?1, ?2, 1, 0, 0)")
            .bind(tools).bind(tool_config).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES ('parent', 't', 'lead', 0, 0)")
            .execute(&pool).await.unwrap();
        pool
    }

    #[tokio::test]
    async fn a_helper_gets_only_tools_its_caller_has() {
        let pool = pool_with_caller(r#"["file_system","grep_never_a_tool","subchat","smart_search"]"#, "{}").await;
        let spec = agent_spec(&pool, "parent", None, &json!({ "name": "Explorer", "preset": "read_only" }))
            .await.unwrap().unwrap();
        assert_eq!(spec["tools"], json!(["file_system", "smart_search"]));
        assert_eq!(spec["read_only"], json!(true));
    }

    #[tokio::test]
    async fn a_read_only_caller_only_makes_read_only_helpers() {
        let pool = pool_with_caller(r#"["file_system","shell_exec"]"#, r#"{"read_only":true}"#).await;
        let spec = agent_spec(&pool, "parent", None, &json!({ "name": "Coder", "preset": "code" }))
            .await.unwrap().unwrap();
        assert_eq!(spec["read_only"], json!(true));
    }

    /// Side by side, a helper is its starter's: that zone's tools, rules and keys, as the chat keeps them, not those of the chat's own zone.
    #[tokio::test]
    async fn a_helper_runs_as_the_zone_that_started_it() {
        let pool = pool_with_caller(r#"["file_system","shell_exec"]"#, r#"{"secrets":["DEPLOY"]}"#).await;
        for q in [
            r#"INSERT INTO zones (id, name, provider_id, model, tools_enabled, tool_config, approvals, created_at, updated_at)
               VALUES ('beside', 'Beside', 'p', 'm', '["file_system"]', '{"read_only":true}', '{"categories":{"edit":false}}', 0, 0)"#,
            "INSERT INTO chat_zones (chat_id, zone_id) VALUES ('parent', 'beside')",
            r#"INSERT INTO settings (key, value) VALUES ('app_settings', '{"zoneSnapshots":"keep"}')"#,
        ] {
            sqlx::query(q).execute(&pool).await.unwrap();
        }
        let spec = agent_spec(&pool, "parent", Some("beside"), &json!({ "name": "Coder", "preset": "code" })).await.unwrap().unwrap();
        assert_eq!((&spec["tools"], &spec["read_only"]), (&json!(["file_system"]), &json!(true)));
        // The zone is loosened after the chat began; the chat, and so its helper, keeps it as it was.
        crate::commands::messages::participant_zone(&pool, "parent", "beside").await.unwrap();
        sqlx::query("UPDATE zones SET approvals = NULL WHERE id = 'beside'").execute(&pool).await.unwrap();
        for (starter, zone, owner) in [("beside", Some("beside"), "beside"), ("lead", Some("lead"), "lead"), (crate::commands::messages::SIMPLE_ZONE_ID, None, "lead")] {
            let sub = helper_chat(&pool, "parent", Some(starter), "Part", &spec, None).await.unwrap();
            let row: (Option<String>, String) = sqlx::query_as("SELECT zone_id, initiated_by_zone_id FROM chats WHERE id = ?1").bind(&sub).fetch_one(&pool).await.unwrap();
            assert_eq!((row.0.as_deref(), &row.1[..]), (zone, owner), "{starter}");
            let (z, _) = crate::commands::messages::effective_zone_and_provider(&pool, &sub).await.unwrap();
            assert_eq!(z.approvals.is_some(), starter == "beside", "{starter}");
            assert_eq!(z.tool_config.contains("DEPLOY"), starter == "lead", "{starter}");
        }
        let (quick, _) = crate::commands::messages::answering_zone(&pool, "parent", Some(crate::commands::messages::SIMPLE_ZONE_ID)).await.unwrap();
        assert!(!quick.tools_enabled.contains("shell_exec"), "Quick chat's own tools, not the chat's zone's");
    }

    #[tokio::test]
    async fn the_spec_replaces_the_callers_role() {
        let pool = pool_with_caller(r#"["file_system"]"#, r#"{"tool_descriptions":{"read":"x"}}"#).await;
        let spec = json!({ "name": "Reviewer", "tools": ["file_system"], "read_only": true, "instructions": "Review it.", "model": "small" });
        sqlx::query("INSERT INTO chats (id, title, zone_id, parent_chat_id, agent_spec, created_at, updated_at) VALUES ('sub', 't', 'lead', 'parent', ?1, 0, 0)")
            .bind(spec.to_string()).execute(&pool).await.unwrap();
        let (zone, _) = crate::commands::messages::effective_zone_and_provider(&pool, "sub").await.unwrap();
        assert_eq!(zone.name, "Reviewer");
        assert_eq!(zone.system_prompt.as_deref(), Some("Review it."));
        assert_eq!(zone.model, "small");
        assert!(!zone.is_leader);
        assert!(crate::tools::presets::is_read_only(&zone.tool_config));
        assert!(!zone.tool_config.contains("tool_descriptions"));
        // The parent is untouched.
        let (lead, _) = crate::commands::messages::effective_zone_and_provider(&pool, "parent").await.unwrap();
        assert_eq!(lead.name, "Leader");
    }

    /// A lead reads, messages and collects its own family's subchats, and no
    /// other conversation's, nor a chat that is no subchat (sweep 24).
    #[tokio::test]
    async fn only_this_conversations_subchats_are_reachable() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Z', 'm', 0, 0)").execute(&db).await.unwrap();
        for (id, parent) in [("lead", None), ("other", None), ("mine", Some("lead")), ("nested", Some("mine")), ("theirs", Some("other"))] {
            sqlx::query("INSERT INTO chats (id, title, parent_chat_id, initiated_by_zone_id, created_at, updated_at) VALUES (?1, 't', ?2, ?3, 0, 0)")
                .bind(id).bind(parent).bind(parent.map(|_| "z")).execute(&db).await.unwrap();
        }
        assert!(ours(&db, "lead", "mine").await.unwrap());
        assert!(ours(&db, "lead", "nested").await.unwrap());
        // The zone that started them is deleted: they stay this conversation's.
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('y', 'Y', 'm', 1, 1)").execute(&db).await.unwrap();
        crate::commands::zones::delete_zone_in(&db, "z").await.unwrap();
        assert!(ours(&db, "lead", "nested").await.unwrap());
        assert!(ours(&db, "mine", "nested").await.unwrap());
        assert!(!ours(&db, "lead", "theirs").await.unwrap());
        assert!(!ours(&db, "lead", "other").await.unwrap());
        assert!(!ours(&db, "lead", "nope").await.unwrap());
        let read_theirs = read(&json!({ "subchat_id": "theirs" }), &db, "lead").await.unwrap();
        assert!(read_theirs.contains("not a subchat of this conversation"), "{read_theirs}");
        let got = collect(&json!({ "subchat_ids": ["other", "mine"], "timeout_seconds": 0 }), &db, "lead").await.unwrap();
        let v: Value = serde_json::from_str(&got).unwrap();
        assert_eq!(v["collected"][0]["status"], "not_found");
        assert_eq!(v["collected"][1]["subchat_id"], "mine");
        assert_ne!(v["collected"][1]["status"], "not_found");
    }

    /// Sub-agents on one zone under one lead get letters; the first is renamed
    /// when the second arrives, and another zone or lead is left alone.
    #[tokio::test]
    async fn sub_agents_on_one_zone_get_distinct_names() {
        let db = SqlitePool::connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Audit tools', 'm', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('lead', 'Lead', 0, 0)").execute(&db).await.unwrap();
        let add = |id: &'static str, title: String| {
            let db = db.clone();
            async move {
                sqlx::query("INSERT INTO chats (id, title, parent_chat_id, initiated_by_zone_id, created_at, updated_at) VALUES (?1, ?2, 'lead', 'z', 0, 0)")
                    .bind(id).bind(title).execute(&db).await.unwrap();
            }
        };
        let t = distinct_title(&db, "lead", "Audit tools").await.unwrap();
        assert_eq!(t, "↳ Audit tools");
        add("a", t).await;
        add("other", "↳ Audit tools extended".into()).await;
        let t = distinct_title(&db, "lead", "Audit tools").await.unwrap();
        assert_eq!(t, "↳ Audit tools B");
        add("b", t).await;
        assert_eq!(distinct_title(&db, "lead", "Audit tools").await.unwrap(), "↳ Audit tools C");
        let first: String = sqlx::query_scalar("SELECT title FROM chats WHERE id = 'a'").fetch_one(&db).await.unwrap();
        assert_eq!(first, "↳ Audit tools A");
        assert_eq!(distinct_title(&db, "lead", "Coder").await.unwrap(), "↳ Coder");
        // A deleted sibling's letter is not handed out again over a live one.
        sqlx::query("DELETE FROM chats WHERE id = 'a'").execute(&db).await.unwrap();
        add("c", "↳ Audit tools C".into()).await;
        let t = distinct_title(&db, "lead", "Audit tools").await.unwrap();
        assert!(t != "↳ Audit tools B" && t != "↳ Audit tools C", "{t}");
        assert_eq!(distinct_title(&db, "nobody", "Audit tools").await.unwrap(), "↳ Audit tools");
    }

    /// Two lanes of one chat spawning the same zone at the same moment get two names, on the
    /// app's own pool (several connections), not one each.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn two_spawns_at_once_get_two_names() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::init(dir.path()).await.unwrap();
        sqlx::query("INSERT INTO zones (id, name, model, created_at, updated_at) VALUES ('z', 'Coder', 'm', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('lead', 'Lead', 0, 0)").execute(&db).await.unwrap();
        let one = |id: &'static str| {
            let db = db.clone();
            async move { insert_subchat(&db, id, "lead", "Coder", "z", None, "z", 0, None).await.unwrap() }
        };
        tokio::join!(one("a"), one("b"));
        let titles: Vec<String> = sqlx::query_scalar("SELECT title FROM chats WHERE parent_chat_id = 'lead' ORDER BY title").fetch_all(&db).await.unwrap();
        assert_eq!(titles, ["↳ Coder A", "↳ Coder B"]);
    }

    #[tokio::test]
    async fn an_unknown_preset_is_explained() {
        let pool = pool_with_caller("[]", "{}").await;
        let out = agent_spec(&pool, "parent", None, &json!({ "name": "X", "preset": "wizard" })).await.unwrap();
        assert!(out.unwrap_err().contains("read_only"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A freer helper is asked about whatever the categories say, refused on a guest's turn, and in a goal goes ahead only where nothing refused here is let through.
    #[tokio::test]
    async fn work_goes_to_a_freer_helper_only_with_a_yes() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        for q in [
            r#"INSERT INTO zones (id, name, model, approvals, created_at, updated_at) VALUES
               ('lead', 'Lead', 'm', '{"categories":{"web":false,"spawn":true},"shellDeny":["git push"]}', 0, 0), ('same', 'Same', 'm', '{"categories":{"web":false},"shellDeny":["git push"]}', 0, 0),
               ('asks-less', 'Helper', 'm', '{"shellDeny":["git push"]}', 0, 0), ('refuses-less', 'Loose', 'm', '{"categories":{"web":false}}', 0, 0)"#,
            "INSERT INTO chats (id, title, zone_id, created_at, updated_at) VALUES ('c', 'c', 'lead', 0, 0)",
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        let agent = crate::api::FromAgent { chat: "c".into(), zone: Some("lead".into()) };
        let find = |args: Value| { let (db, agent) = (&db, &agent); async move { freer_helper(db, agent, SPAWN, &args).await.unwrap() } };
        for args in [json!({ "zone_id": "Same" }), json!({ "zone_id": "lead" }), json!({ "agent": { "name": "x" } }), json!({ "zone_id": "nobody" })] {
            assert!(find(args.clone()).await.is_none(), "{args}");
        }
        assert!(freer_helper(&db, &agent, "read_subchat", &json!({ "zone_id": "Helper" })).await.unwrap().is_none());

        let (zone, helper) = find(json!({ "zone_id": "helper" })).await.unwrap();
        assert_eq!((&zone[..], &helper.why[..]), ("asks-less", "“Helper”, which may do more than “Lead”: it asks less before it may use the web"));
        let (_, loose) = find(json!({ "zone_id": "refuses-less" })).await.unwrap();
        assert!(loose.why.ends_with("it doesn't refuse commands starting with “git push”"), "{}", loose.why);
        let no = |d: Decision| matches!(d, Decision::Deny { rule: "helperZone", .. });
        for freer in [&helper, &loose] {
            assert_eq!(handed(Decision::Auto, freer, false, false), Decision::Ask, "whatever the category says");
            assert!(no(handed(Decision::Auto, freer, true, false)) && no(handed(Decision::Ask, freer, true, true)), "a guest's turn");
        }
        assert_eq!(handed(Decision::Auto, &helper, false, true), Decision::Auto, "a goal's questions are answered yes");
        assert!(no(handed(Decision::Auto, &loose, false, true)), "its refusals hold");

        // One yes is to one zone, once.
        crate::tools::approve_call("c", SPAWN, &json!("asks-less").to_string());
        assert!(!crate::tools::take_approval("c", SPAWN, &json!("refuses-less")));
        assert!(crate::tools::take_approval("c", SPAWN, &json!("asks-less")) && !crate::tools::take_approval("c", SPAWN, &json!("asks-less")));
    }

    /// Small models write `"true"` and `1` as often as `true`.
    #[test]
    fn background_flag_accepts_the_shapes_models_send() {
        for raw in [json!({"background": true}), json!({"background": "true"}),
                    json!({"background": "Yes"}), json!({"background": 1})] {
            assert!(bool_arg(&raw, "background"), "{raw}");
        }
        for raw in [json!({}), json!({"background": false}), json!({"background": "false"}),
                    json!({"background": 0}), json!({"background": null})] {
            assert!(!bool_arg(&raw, "background"), "{raw}");
        }
    }

    #[test]
    fn several_blocking_spawns_in_a_step_go_to_the_background() {
        use crate::llm::types::{FunctionCall, ToolCall};
        let call = |id: &str, args: &str| ToolCall {
            id: id.into(),
            call_type: "function".into(),
            function: FunctionCall { name: "spawn_subagent".into(), arguments: args.into() },
            replay: None,
        };
        let mut one = vec![call("a", r#"{"zone_id":"z","initial_message":"x"}"#)];
        assert_eq!(fan_out(&mut one), 0);
        let mut two = vec![
            call("a", r#"{"zone_id":"z","initial_message":"x"}"#),
            call("b", r#"{"zone_id":"z","initial_message":"y","background":"false"}"#),
            call("c", r#"{"zone_id":"z","initial_message":"z","background":true}"#),
        ];
        assert_eq!(fan_out(&mut two), 2);
        for c in &two {
            assert!(bool_arg(&serde_json::from_str::<Value>(&c.function.arguments).unwrap(), "background"));
        }
    }

    #[test]
    fn only_so_many_background_sub_agents_run_at_once() {
        assert!(room_for_another(0));
        assert!(room_for_another(MAX_RUNNING_CHILDREN - 1));
        assert!(!room_for_another(MAX_RUNNING_CHILDREN));
    }

    fn register(id: &str) -> watch::Sender<RunState> {
        let (tx, rx) = watch::channel(RunState::Running);
        pending().lock().unwrap().insert(id.into(), Pending {
            parent_chat_id: "lead".into(), zone_name: "z".into(), task: "t".into(), started_at: now_ts(), state: rx,
            lead_sent: vec![], earlier: vec![],
        });
        tx
    }

    /// Started by the lead's last tool call, after Stop had looked for what was running.
    #[tokio::test]
    async fn a_sub_agent_started_while_stop_is_at_work_is_stopped_too() {
        use crate::commands::messages::{stop_turns, stopped_since};
        let asked = stops_so_far();
        let _tx = register("late-child"); // under "lead"
        let mut targets = vec!["lead".to_string()];
        stop_turns(&Default::default(), &mut targets).await;
        assert!(targets.contains(&"late-child".to_string()) && stopped_since("late-child", asked), "{targets:?}");
    }

    /// 4 Dec: a lead's message to a sub-agent still working reaches it, instead of
    /// being refused until it is collected.
    #[test]
    fn a_message_to_a_running_sub_agent_reaches_it() {
        let tx = register("steer-running");
        assert!(steer_if_running("steer-running", "also sum them", false));
        let queued = crate::commands::pending::take_steers("steer-running");
        assert_eq!(queued.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(), ["also sum them"]);
        // Not running: nothing is queued, and the caller starts a turn as before.
        tx.send(RunState::Done).unwrap();
        assert!(!steer_if_running("steer-running", "late", false));
        assert!(!steer_if_running("steer-unknown", "x", false));
        assert!(crate::commands::pending::take_all("steer-running").is_empty());
        assert!(crate::commands::pending::take_all("steer-unknown").is_empty());
    }

    /// One that arrives after the turn's last step becomes the next turn; the run
    /// only reads as finished once nothing is left.
    #[test]
    fn a_late_message_keeps_the_run_going() {
        let tx = register("steer-late");
        assert!(steer_if_running("steer-late", "one more thing", true));
        let (next, asked, TurnOverride { asks_first, .. }) = settle("steer-late", RunState::Done, &tx).expect("a follow-up turn");
        assert!(matches!(&next[0], InputPart::Text { text } if text == "one more thing"));
        assert!(asked.is_empty(), "the lead's own message is not the user's");
        assert!(asks_first, "sent by a lead on Run once's work: the turn it starts asks first too");
        assert!(is_running("steer-late"));
        assert!(settle("steer-late", RunState::Done, &tx).is_none());
        assert!(!is_running("steer-late"));
        // A failed run keeps what was queued, to send or discard, and starts no turn with it.
        let tx = register("steer-failed");
        assert!(steer_if_running("steer-failed", "x", false));
        assert!(settle("steer-failed", RunState::Failed("boom".into()), &tx).is_none());
        assert!(crate::commands::pending::take_all("steer-failed").is_empty());
        let held = crate::commands::pending::list("steer-failed");
        assert_eq!(held.iter().map(|p| (p.text.as_str(), p.held)).collect::<Vec<_>>(), [("x", true)]);
        assert!(in_flight_summary("lead").unwrap().contains("[steer-failed] — t (failed, uncollected)"));
    }

    /// 5 Dec: a user's message to a running background sub-agent starts a
    /// further turn; the lead still gets the reply to its task, and the
    /// exchange after it, labelled.
    #[test]
    fn a_users_follow_up_keeps_the_reply_to_the_task() {
        let tx = register("user-late");
        crate::commands::pending::push("user-late", None, "mind the tabs".into(), vec![], crate::commands::pending::Mode::Next);
        assert!(steer_if_running("user-late", "and b.txt", false));
        let (_, asked, _) = settle("user-late", RunState::Done, &tx).expect("a follow-up turn");
        assert_eq!(asked, ["mind the tabs"]);

        assert_eq!(with_earlier(&[], "done".into()), "done");
        let one = with_earlier(&[("fixed the parser".into(), "mind the tabs".into())], "tabs are fine".into());
        assert_eq!(
            one,
            "Reply to your task:\nfixed the parser\n\nThen the user asked: \"mind the tabs\"\nand it replied:\ntabs are fine"
        );
        let two = with_earlier(&[("A".into(), "q1".into()), ("B".into(), "q2".into())], "C".into());
        assert!(two.starts_with("Reply to your task:\nA") && two.contains("\"q1\"\nand it replied:\nB") && two.ends_with("\"q2\"\nand it replied:\nC"));
    }

    /// The task blurb is cut on a char boundary — a multi-byte brief must not
    /// panic the tool that is only trying to summarize it.
    #[test]
    fn truncate_is_char_safe() {
        let s = "日本語のタスク説明".repeat(40);
        let cut = truncate(&s, 20);
        assert_eq!(cut.chars().count(), 21); // 20 + the ellipsis
        assert!(cut.ends_with('…'));
        assert_eq!(truncate("short  \n brief", 200), "short    brief");
    }
}
