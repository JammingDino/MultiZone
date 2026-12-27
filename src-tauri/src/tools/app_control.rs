//! `app_read` / `app_control` — the model driving MultiZone itself (0.11.0).
//!
//! Every other tool reaches outward: the filesystem, the web, a terminal. This
//! one reaches back into the app the conversation is happening in, so the
//! answer to "make this dark" or "give me a zone for code review" is the thing
//! happening rather than a description of which menu to open.
//!
//! It is deliberately not a hand-written list of app actions. Both functions
//! forward to [`crate::api::call_in_process`], which serves the request through
//! the same axum router the HTTP API serves — so the model's reach is exactly
//! the API's surface, by construction, and a route added next release is
//! callable the day it lands with nothing here to update. `GET /api/routes` is
//! the catalog, which is why neither description tries to be one: the surface
//! is ~180 routes, and pasting it into a tool schema would bill every request
//! for a list that is already one call away.

use crate::api::{credentials::provider_moved, FromAgent};
use crate::commands::messages::{EngineCtx, StreamSink};
use crate::error::AppResult;
use crate::llm::types::{Tool, ToolFunction};
use serde_json::{json, Value};

pub fn definitions() -> Vec<Tool> {
    vec![read_definition(), control_definition()]
}

fn read_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "app_read".into(),
            description:
                "Read MultiZone's own state through its API — chats, zones, projects, tags, \
                 skills, settings, usage. Start with path \"/api/routes\", which lists every \
                 route this build serves with a one-line description; that is the catalog of \
                 what you and `app_control` can do."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "An API path, with query string if any, e.g. /api/routes, /api/zones, /api/settings/theme"
                    }
                },
                "required": ["path"]
            }),
        },
    }
}

fn control_definition() -> Tool {
    Tool {
        tool_type: "function".into(),
        function: ToolFunction {
            name: "app_control".into(),
            description:
                "Change MultiZone itself: appearance, zones, providers, projects, tags, skills, \
                 settings — anything the user could do in the app. Call app_read \"/api/routes\" \
                 first for the route and its shape. PATCH /api/theme with {\"mode\":\"dark\"} \
                 switches to dark mode (app_read \"/api/theme\" first for the palette, the \
                 effects and the custom-CSS field, each with its range); POST /api/zones creates \
                 or updates a zone. To set up a project, app_read \"/api/projects/schema\" (icons, \
                 colours, zones, approval keys), then POST /api/projects with {\"name\":\"Garden \
                 Planner\",\"icon\":\"Leaf\",\"accentColor\":\"#22c55e\",\"directory\":\"<absolute path>\",\
                 \"defaultZoneId\":\"<zone id>\",\"approvals\":{\"categories\":{\"edit\":true},\
                 \"editAllow\":[\"{project}\"]}}; PATCH /api/projects/<id> changes only the fields sent. \
                 Automations (POST /api/triggers) and goals (POST /api/goals): app_read \
                 \"/api/routes?q=trigger\" or \"?q=goal\" for the fields and an example. \
                 Changes are live in the open window immediately."
                    .into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "method": {
                        "type": "string",
                        "enum": ["POST", "PUT", "PATCH", "DELETE"],
                        "description": "Use app_read for GET."
                    },
                    "path": { "type": "string", "description": "An API path, e.g. /api/settings/theme" },
                    "body": { "type": "object", "description": "JSON body, when the route takes one." }
                },
                "required": ["method", "path"]
            }),
        },
    }
}

/// Routes this tool will not call, and why.
///
/// Both refusals are about the tool being *inside* a running turn:
///
/// - Sending or regenerating a message re-enters the engine. Aimed at the
///   current chat that is a turn calling itself; aimed at another it is a
///   second engine with no supervision and no stream anyone is reading. There
///   is already a tool for delegating work to another chat — `subchat` — which
///   the user approves as such and can watch.
/// - Answering a tool approval is the model granting itself permission. The
///   approval prompt is the boundary between "the model asked" and "the user
///   agreed", and a model that can answer one has removed it.
/// - Opening a chat lock is the same boundary for a chat (0.20). A model may
///   lock a chat (`POST /api/chats/:id/lock`) but never unlock one, remove a
///   lock or set a password. `POST /api/chats/:id/unlock` exists since 0.21,
///   for a paired device's own unlock, and refuses the static token this tool
///   uses besides; the other names have no route and are refused anyway, so
///   one added later is not reachable by a model by default. Loosening the
///   idle relock is refused where the setting is written (`FromAgent`).
/// - Writing a file (`PUT /api/fs/file`) is the edit tools' job: they carry the
///   user's edit rules (deny lists, the `.git` guard, the approval category),
///   and this tool, approved as app state, carries none of them.
/// - Approving an MCP server's command, and saving, changing or deleting a saved
///   secret, are the user's: either would undo the promise its setting makes.
///   Adding a server is allowed; it waits in Settings → MCP.
/// - So is the approval an automation's run waits on, and driving a browser the
///   user took over: the `browser_*` tools do that, and ask before a submit.
pub(super) fn refusal(method: &str, path: &str) -> Option<&'static str> {
    // Judge the path the router will see: the URI parser drops `?query` and `#fragment`.
    let uri = path.parse::<axum::http::Uri>().ok();
    let p = uri.as_ref().map_or(path, |u| u.path());
    if p == "/api/fs/file" && !method.eq_ignore_ascii_case("GET") {
        return Some("writing a file is what the `write` and `edit` tools are for — they keep the user's edit rules");
    }
    if p.starts_with("/api/secrets") && !method.eq_ignore_ascii_case("GET") {
        return Some("saving, changing or deleting a secret is the user's to do, in Settings → Secrets");
    }
    if p == "/api/keychain" && !method.eq_ignore_ascii_case("GET") {
        return Some("letting MultiZone read the keychain is the user's: ask them to press Ask again in Settings → Secrets");
    }
    // Signing in or out of an account, and a goal's review cards, are the user's own yes.
    if p == "/api/google/connect" || p == "/api/google/disconnect" {
        return Some("signing in to or out of Google is the user's, in Settings → Connections, Gmail & Calendar");
    }
    if p == "/api/app/restart" {
        return Some("restarting MultiZone would end this turn and every other one running; ask the user to restart it (Settings → Data, or the Restart now button)");
    }
    if p.starts_with("/api/connections/") {
        return Some("looking for servers on this computer and trying a sign-in are the user's buttons, in Settings → Connections; tell them what to connect there");
    }
    if p.starts_with("/api/boards/") && p.trim_end_matches('/').ends_with("/host-ask") && !method.eq_ignore_ascii_case("GET") {
        return Some("this starts a turn on the host's computer, at their cost and in the user's name, so it is the user's to send: give them the question, and they press Ask the host's agent on that board. GET it to read what was said");
    }
    if p.starts_with("/api/notebooks/") && p.trim_end_matches('/').ends_with("/record") {
        return Some("switching the microphone on is the user's: tell them the notebook is ready, and they press Record in it");
    }
    if p == "/api/old-results" && !method.eq_ignore_ascii_case("GET") {
        return Some("deleting old command results is the user's: tell them the button is in Settings → Data");
    }
    // An agent's arrow stays a line until the owner's Connect (The Grid, step 4).
    if p.starts_with("/api/boards/") && p.contains("/arrows/") && p.ends_with("/connect") {
        return Some("connecting an arrow into a chat is the user's yes: ask them to right-click it and pick Connect");
    }
    if p.starts_with("/api/goals/") && p.ends_with("/apply") && method.eq_ignore_ascii_case("POST") {
        return Some("applying a goal's changes to the user's folder is their yes: ask them to review and Apply on the goal's page");
    }
    if p.starts_with("/api/goals/") && p.ends_with("/merge") && method.eq_ignore_ascii_case("POST") {
        return Some("merging a goal's branch into the user's branch is their yes: ask them to press Merge on the goal's page");
    }
    // A phone's sync push carries card answers: it is the user's phone, not a model.
    if p.starts_with("/api/sync/") && !method.eq_ignore_ascii_case("GET") {
        return Some("phone sync is between the user's phone and this computer; a goal's cards are the user's review");
    }
    if p.starts_with("/api/goal-templates/") && method.eq_ignore_ascii_case("DELETE") {
        return Some("deleting a goal template is the user's: tell them which one to remove (Goals, From a template)");
    }
    if p.starts_with("/api/goal-cards/") && !method.eq_ignore_ascii_case("GET") {
        return Some("a goal's cards are the user's review: only they rate, tick and answer them");
    }
    // What waits for the user's yes on a review card (The Grid, step 5): an agent's question, a change staged for review.
    if p.starts_with("/api/questions/") && p.ends_with("/answer") {
        return Some("a question an agent asked is the user's to answer; tell them it is waiting");
    }
    if (p.starts_with("/api/staged-edits/") || (p.starts_with("/api/chats/") && p.contains("/staged-edits"))) && !method.eq_ignore_ascii_case("GET") {
        return Some("a change waiting for review goes in only with the user's yes; tell them it is waiting");
    }
    let last = p.rsplit('/').next().unwrap_or("");
    // A plan and a competition's winner wait for the same yes. Turning a plan down, or stopping one, is not risky.
    if p.starts_with("/api/plans/") && !matches!(last, "reject" | "stop") && !method.eq_ignore_ascii_case("GET") {
        return Some("a plan is the user's to approve, change or carry on with, on its card; tell them it is waiting");
    }
    if p.starts_with("/api/chats/") && matches!(last, "plan-mode" | "plan-entry") {
        return Some("plan mode, and who may start it in a chat, are the user's switches in that chat; `enter_plan_mode` is how you ask for it in yours");
    }
    if p.starts_with("/api/compete/") && last == "pick" {
        return Some("the winner is the user's yes: use `compete_pick`, which asks them, or tell them to press Use this one on the candidate");
    }
    // Firing a schedule runs its turn now; Teach next sends one (its `send` is in the body, unseen here).
    let fires_schedule = last == "run" && p.starts_with("/api/schedules/");
    match last {
        _ if fires_schedule => Some(
            "running a turn from inside a turn is what the `subchat` tool is for — \
             it runs under the user's supervision and streams where they can see it",
        ),
        // `send` is Send now on a message the user is holding back.
        "messages" | "regenerate" | "regenerate-participant" | "queue" | "study-teach" | "send" => Some(
            "running a turn from inside a turn is what the `subchat` tool is for — \
             it runs under the user's supervision and streams where they can see it",
        ),
        "resume" | "now" if p.starts_with("/api/chats/") && method.eq_ignore_ascii_case("POST") => Some("carrying on a stopped answer is the user's to say: tell them it stopped, and they press Continue in that chat"),
        "review" if p == "/api/usage/review" => Some("a usage review is a turn of its own, which is the user's to start (Usage, Review); GET /api/usage/review gives you its facts to answer from"),
        "automation" if p.starts_with("/api/reminders/") => {
            Some("running an automation spends and may send or write, which is the user's to say: tell them it is ready, and they run it from the to-do")
        }
        "approval" => {
            Some("a tool approval is the user's answer to give, not the model's")
        }
        "retry" if p.starts_with("/api/trigger-runs/") => {
            Some("retrying an automation's run spends, which is the user's to say: tell them it failed, and they press Retry on it")
        }
        "stop" if p.starts_with("/api/trigger-runs/") => {
            Some("stopping an automation's run is the user's to say: tell them it is going, and they press Stop on it")
        }
        _ if p.starts_with("/api/triggers/") && last == "fire" || p.starts_with("/api/hooks/") => {
            Some("running an automation spends and may send or write, which is the user's to say: tell them it is ready, and they press Run once on its board or Run now in Settings → Automations")
        }
        "answer" if p.starts_with("/api/trigger-runs/") => {
            Some("an automation that waits for approval waits for the user's answer, not the model's; tell them it is waiting")
        }
        "input" if p.ends_with("/browser/input") => {
            Some("this is the user's own hand on a browser they took over; the `browser_*` tools drive it, and ask before a submit")
        }
        "take-over" | "window" if p.contains("/browser/") => {
            Some("who drives the browser is the user's to say; the `browser_show` tool gives them a window and the controls, and they hand back")
        }
        "browser" if p.starts_with("/api/chats/") && method.eq_ignore_ascii_case("DELETE") => Some("`browser_close` closes your browser, once the user has handed it back"),
        "approve" | "approve-all" if p.starts_with("/api/mcp/") => {
            Some("an MCP server's command runs on the user's computer, so only they approve it, in Settings → MCP; tell them it is waiting there")
        }
        "unlock" | "remove-lock" | "lock-password" | "app-password" => Some(
            "a chat lock is opened only by the user, with its password, in the window or on their own device;              agents may lock a chat but never unlock it, remove a lock or set a password",
        ),
        _ => None,
    }
}

/// Normalize what the model wrote into a path this API will recognise. Models
/// reach for a full URL about as often as a path, and refusing one over the
/// other teaches nothing.
pub(crate) fn normalize(path: &str) -> String {
    let p = path.trim();
    let p = p
        .strip_prefix("http://")
        .or_else(|| p.strip_prefix("https://"))
        .and_then(|rest| rest.find('/').map(|i| &rest[i..]))
        .unwrap_or(p);
    if p.starts_with('/') {
        p.to_string()
    } else {
        format!("/{p}")
    }
}

pub async fn read(args: &Value, ctx: &EngineCtx, sink: &StreamSink) -> AppResult<String> {
    let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
    if path.is_empty() {
        return Ok(json!({ "error": "app_read requires a 'path', e.g. /api/routes" }).to_string());
    }
    call(ctx, sink, &FromAgent { chat: String::new(), zone: None }, "GET", &normalize(path), None).await
}

/// What the user's yes to a provider's new address is kept under.
pub const MOVED: &str = "provider address";

/// The question for the user when an `app_control` call would give one of their providers another address.
pub async fn moves_provider(args: &Value, db: &sqlx::SqlitePool) -> AppResult<Option<String>> {
    let text = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("");
    provider_moved(db, &text("method").trim().to_uppercase(), &normalize(text("path")), args.get("body")).await
}

pub async fn control(args: &Value, ctx: &EngineCtx, sink: &StreamSink, agent: &FromAgent, alone: bool) -> AppResult<String> {
    match prepare(args, ctx, agent, alone).await {
        Ok((method, path, body)) => {
            // Whatever way the call came, the user said yes to this very address.
            if let Some(moved) = provider_moved(&ctx.db, &method, &path, body.as_ref()).await? {
                if !super::take_approval(&agent.chat, MOVED, &json!(moved)) {
                    return Ok(json!({ "error": "giving a provider another address needs the user's yes to it, and there is none. Nothing was saved.", "error_kind": "denied" }).to_string());
                }
            }
            call(ctx, sink, agent, &method, &path, body).await
        }
        Err(refused) => Ok(refused),
    }
}

/// The result of an `app_control` call that can only be refused, whatever the user presses: asked before its approval
/// card, by the same code that would refuse it after. None: it may go through, so ask.
pub async fn foreseen(args: &str, ctx: &EngineCtx, app: &tauri::AppHandle, agent: &FromAgent, alone: bool) -> Option<String> {
    let args: Value = serde_json::from_str(args).ok()?;
    let (method, path, body) = match prepare(&args, ctx, agent, alone).await {
        Ok(call) => call,
        Err(refused) => return Some(refused),
    };
    if let Some(refused) = barred(&method, &path, &body) {
        return Some(refused);
    }
    let (status, raw) = crate::api::ask_in_process(app.clone(), ctx, agent, &method, &path, body).await.ok()?;
    matches!(status, 400 | 403).then(|| answer(status, raw))
}

/// An `app_control` call as it goes to the API, or what it is told instead.
async fn prepare(args: &Value, ctx: &EngineCtx, agent: &FromAgent, alone: bool) -> Result<(String, String, Option<Value>), String> {
    let method = args.get("method").and_then(|v| v.as_str()).unwrap_or("").trim().to_uppercase();
    let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
    if path.is_empty() {
        return Err(json!({ "error": "app_control requires a 'path'" }).to_string());
    }
    if method.is_empty() {
        return Err(json!({ "error": "app_control requires a 'method'" }).to_string());
    }
    if method == "GET" {
        return Err(json!({ "error": "use app_read for GET requests" }).to_string());
    }
    let body = args.get("body").filter(|b| b.is_object()).cloned();
    let path = normalize(path);
    // A goal runs for days on its own chats, outside the automation's daily cap, so an automation
    // step may not start one (counting it would mean linking the goal's chats to the run).
    if method == "POST" && path.split(['?', '#']).next() == Some("/api/goals") && in_automation(&ctx.db, &agent.chat).await {
        return Err(json!({ "error": "an automation step can't start a goal: a goal's spend would sit outside the automation's daily cap" }).to_string());
    }
    if alone && runs_unfenced(&path) {
        return Err(json!({ "error": "a terminal opened this way runs outside the shell sandbox, so a sandboxed or unattended run can't start one or type into one; use `terminal_start` and `terminal_write`", "error_kind": "denied" }).to_string());
    }
    Ok((method, path, body))
}

/// The user's own terminals: what runs in one is never sandboxed.
fn runs_unfenced(path: &str) -> bool {
    let path = path.split(['?', '#']).next().unwrap_or("");
    matches!(path.split('/').filter(|s| !s.is_empty()).collect::<Vec<_>>()[..], ["api", "chats", _, "terminals"] | ["api", "chats", _, "terminals", _, "input"])
}

/// Whether this chat is an automation step's chat (or a schedule's, where it has a daily cap or an automation made it), or a sub-agent under one: by
/// the run's own log, and by the note every step's chat opens with (`triggers::run_step`), which stays when the run is gone.
async fn in_automation(db: &sqlx::SqlitePool, chat_id: &str) -> bool {
    sqlx::query_scalar::<_, i64>(
        "WITH RECURSIVE up(id) AS (SELECT ?1 UNION SELECT c.parent_chat_id FROM chats c JOIN up ON c.id = up.id WHERE c.parent_chat_id IS NOT NULL)
         SELECT EXISTS (SELECT 1 FROM messages WHERE role = 'user' AND chat_id IN (SELECT id FROM up)
            AND content LIKE '%\"hidden_text\"%This message was sent by the trigger %')
         OR EXISTS (SELECT 1 FROM trigger_runs r JOIN triggers t ON t.id = r.trigger_id
            WHERE (NOT t.as_schedule OR t.daily_cap_micros IS NOT NULL OR t.made_by IN (SELECT id FROM triggers WHERE NOT as_schedule OR daily_cap_micros IS NOT NULL)) AND (r.chat_id IN (SELECT id FROM up) OR EXISTS (
               SELECT 1 FROM json_tree(CASE WHEN json_valid(r.steps_log) THEN r.steps_log ELSE '[]' END) j WHERE j.key = 'chatId' AND j.value IN (SELECT id FROM up))))",
    )
    .bind(chat_id)
    .fetch_one(db)
    .await
    .map_or(true, |n| n > 0) // not known: then it is held to the cap
}

async fn call(
    ctx: &EngineCtx,
    sink: &StreamSink,
    agent: &FromAgent,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> AppResult<String> {
    if let Some(refused) = barred(method, path, &body) {
        return Ok(refused);
    }

    let (status, raw) =
        match crate::api::call_in_process(sink.app().clone(), ctx, agent, method, path, body).await {
            Ok(out) => out,
            Err(e) => return Ok(json!({ "error": e.to_string() }).to_string()),
        };

    Ok(answer(status, raw))
}

/// What a call is told before it reaches the router.
fn barred(method: &str, path: &str, body: &Option<Value>) -> Option<String> {
    if let Some(reason) = refusal(method, path) {
        return Some(json!({ "error": format!("{method} {path} is not available here: {reason}") }).to_string());
    }
    // A path in the query or the body that names one of the app's own files with keys in it, whatever the route does with it.
    let query = reqwest::Url::parse(&format!("http://app{path}"))
        .map(|u| u.query_pairs().map(|(_, v)| Value::String(v.into_owned())).collect())
        .unwrap_or_default();
    crate::own_data::named_in(&json!([Value::Array(query), body])).map(|why| json!({ "error": why }).to_string())
}

/// The route's answer as the model reads it.
fn answer(status: u16, raw: String) -> String {
    // Hand back parsed JSON where the route returns JSON, so the model reads a
    // structure rather than a string of one. 204 and friends carry no body.
    let parsed: Option<Value> = serde_json::from_str(&raw).ok();
    let ok = (200..300).contains(&status);
    let mut out = json!({ "status": status, "ok": ok });
    match parsed {
        Some(v) if !raw.trim().is_empty() => out["result"] = v,
        _ if !raw.trim().is_empty() => out["result"] = Value::String(raw),
        _ => {}
    }
    if !ok && status == 404 {
        out["note"] =
            Value::String("call app_read \"/api/routes\" for the paths this build serves".into());
    }
    out.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_url_is_accepted_as_a_path() {
        assert_eq!(normalize("http://127.0.0.1:8765/api/zones"), "/api/zones");
        assert_eq!(normalize("/api/zones"), "/api/zones");
        assert_eq!(normalize("api/zones"), "/api/zones");
        assert_eq!(normalize("  /api/settings/theme  "), "/api/settings/theme");
    }

    /// Every route whose handler can reach the start of a turn, found by following the calls in the source: refused here, or let through only
    /// where nothing is sent, or a goal's, which runs under its cap.
    #[test]
    fn a_route_that_starts_a_turn_is_the_users() {
        use std::collections::{HashMap, HashSet};
        fn read(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    read(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    let of = if p.ends_with("mod.rs") { dir } else { &p };
                    out.push((of.file_stem().unwrap().to_string_lossy().into(), std::fs::read_to_string(&p).unwrap()));
                }
            }
        }
        let mut files = vec![];
        read(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let re = |r: &str| regex::Regex::new(r).unwrap();
        let (func, import, group, call) = (
            re(r"(?m)^( *)(?:pub(?:\([a-z]+\))? )?(?:async )?fn (\w+)"),
            re(r"(?m)^\s*(?:pub )?use ([^;]+);"),
            re(r"(\w+)::\{([^{}]*)\}|(\w+)::(\w+)$"),
            re(r"(\.?)(?:(\w+)::)?(\w+)\("),
        );
        // (file, function) → what it calls, as (file, function), and its text.
        let mut fns: Vec<((String, String), HashSet<(String, String)>, &str)> = vec![];
        for (stem, src) in &files {
            let mut from: HashMap<&str, &str> = HashMap::new();
            for u in import.captures_iter(src) {
                for g in group.captures_iter(u.get(1).unwrap().as_str().trim()) {
                    match g.get(1) {
                        Some(q) => from.extend(g.get(2).unwrap().as_str().split(',').map(|n| (n.trim(), q.as_str()))),
                        None => drop(from.insert(g.get(4).unwrap().as_str(), g.get(3).unwrap().as_str())),
                    }
                }
            }
            for f in func.captures_iter(src) {
                let start = f.get(0).unwrap().end();
                let body = &src[start..src[start..].find(&format!("\n{}}}\n", &f[1])).map_or(src.len(), |e| start + e)];
                let calls = call.captures_iter(body).filter(|c| c[1].is_empty()).map(|c| {
                    let file = c.get(2).map(|q| q.as_str()).filter(|q| !matches!(*q, "self" | "super" | "crate"));
                    (file.or(from.get(&c[3]).copied()).unwrap_or(stem).to_string(), c[3].to_string())
                });
                fns.push(((stem.clone(), f[2].to_string()), calls.collect(), body));
            }
        }
        let mut starts: HashSet<(String, String)> = [
            ("messages", "run_send_entry"), ("messages", "run_regenerate_entry"), ("messages", "run_regenerate_participant_entry"), ("resume", "run_resume_entry"), ("resume", "run_resume_owned_as"),
        ].map(|(f, n)| (f.to_string(), n.to_string())).into();
        assert!(starts.iter().all(|s| fns.iter().any(|(f, ..)| f == s)), "one of them was renamed");
        loop {
            let more: Vec<_> = fns.iter().filter(|(f, calls, _)| !starts.contains(f) && !calls.is_disjoint(&starts)).map(|(f, ..)| f.clone()).collect();
            if more.is_empty() {
                break;
            }
            starts.extend(more);
        }

        let (path, verb) = (re(r#"^\s*"([^"]+)""#), re(r"\b(get|post|put|patch|delete)\((?:(\w+)::)?(\w+)\)"));
        let mut found = vec![];
        for part in include_str!("../api/mod.rs").split(".route(").skip(1) {
            let Some(p) = path.captures(part) else { continue };
            for v in verb.captures_iter(part) {
                let file = if v.get(2).is_some() { "routes" } else { "api" };
                let handler = (file.to_string(), v[3].to_string());
                if !starts.contains(&handler) {
                    continue;
                }
                let sends_none = fns.iter().any(|(f, _, body)| *f == handler && body.contains("agent_sends_no_turn("));
                let capped = p[1].starts_with("/api/goals");
                assert!(capped || sends_none || refusal(&v[1], &p[1]).is_some(), "{} {} starts a turn", &v[1], &p[1]);
                found.push(p[1].to_string());
            }
        }
        for known in ["/api/chats/:id/messages", "/api/chats/:id/resume/now", "/api/usage/review", "/api/schedules/:id/run", "/api/reminders/:id/automation", "/api/triggers/:id/fire", "/api/goals"] {
            assert!(found.iter().any(|f| f == known), "{known} not among {found:?}");
        }
    }

    /// A wait for a plan's limit (a chat's or a helper's) can be seen and cancelled; going on now spends, so it is the user's.
    #[test]
    fn a_limit_wait_can_be_seen_and_cancelled_but_not_run() {
        for m in ["GET", "DELETE"] {
            assert!(refusal(m, "/api/chats/abc/resume").is_none(), "{m}");
        }
        assert!(refusal("POST", "/api/chats/abc/resume").is_some() && refusal("POST", "/api/chats/abc/resume/now?x=1").is_some());
    }

    /// The two refusals are the tool's whole safety story beyond the approval
    /// prompt, so they hold whatever the path is dressed up as.
    #[test]
    fn turn_running_and_self_approval_are_refused() {
        assert!(refusal("POST", "/api/chats/abc/messages").is_some());
        assert!(refusal("POST", "/api/app/restart").is_some());
        assert!(refusal("POST", "/api/boards/b1/arrows/%233/connect").is_some());
        assert!(refusal("POST", "/api/chats/abc/messages?wait=true").is_some());
        assert!(refusal("POST", "/api/chats/abc/regenerate").is_some());
        assert!(refusal("POST", "/api/chats/abc/approval").is_some());
        // A fragment is dropped before routing, so it must not hide the path.
        let routed: axum::http::Uri = "/api/chats/abc/approval#x".parse().unwrap();
        assert_eq!(routed.path(), "/api/chats/abc/approval");
        assert!(refusal("POST", "/api/chats/abc/approval#x").is_some());
        assert!(refusal("POST", "/api/chats/abc/unlock#").is_some());
        assert!(refusal("POST", "/api/chats/abc/messages#?wait=true").is_some());
        // Chat locks: opening, removing and passwords are the user's.
        assert!(refusal("POST", "/api/chats/abc/unlock").is_some());
        assert!(refusal("POST", "/api/chats/abc/remove-lock?x=1").is_some());
        assert!(refusal("POST", "/api/settings/app-password").is_some());
        // A scheduled run or a Teach next step is a turn too.
        assert!(refusal("POST", "/api/schedules/s1/run").is_some());
        assert!(refusal("POST", "/api/chats/abc/study-teach").is_some());
        // An MCP server may be added, never approved (security review 1).
        assert!(refusal("POST", "/api/mcp/servers").is_none());
        assert!(refusal("POST", "/api/mcp/servers/s1/approve").unwrap().contains("Settings → MCP"));
        assert!(refusal("POST", "/api/mcp/servers/s1/approve?x=1#y").is_some());
        assert!(refusal("POST", "/api/mcp/servers/approve-all").unwrap().contains("Settings → MCP"));
        assert!(refusal("POST", "/api/mcp/servers/s1/revoke").is_none(), "taking an approval back is allowed");
        // Secrets: names may be read; saving, changing and deleting are the user's (2).
        assert!(refusal("GET", "/api/secrets").is_none());
        for (m, p) in [("POST", "/api/secrets"), ("PATCH", "/api/secrets/T"), ("DELETE", "/api/secrets/T")] {
            assert!(refusal(m, p).unwrap().contains("Settings → Secrets"), "{m} {p}");
        }
        assert!(refusal("GET", "/api/keychain").is_none() && refusal("POST", "/api/keychain").is_some());
        // The other two places the user's yes is given: an automation's approval step, a browser submit.
        assert!(refusal("POST", "/api/trigger-runs/r1/answer").unwrap().contains("the user's answer"));
        assert!(refusal("POST", "/api/chats/abc/browser/input").unwrap().contains("ask before a submit"));
        for p in ["/api/chats/abc/browser/window", "/api/chats/abc/browser/take-over", "/api/chats/abc/browser/take-over?x=1"] {
            assert!(refusal("POST", p).unwrap().contains("browser_show"), "{p}");
        }
        assert!(refusal("DELETE", "/api/chats/abc/browser").is_some() && refusal("GET", "/api/chats/abc/browser").is_none());
        assert!(refusal("POST", "/api/chats/abc/terminals/t1/input").is_none(), "asked about as shell");
        for (p, is) in [("/api/chats/abc/terminals", true), ("/api/chats/abc/terminals?x=1", true), ("//api/chats/abc/terminals/t1/input#y", true), ("/api/chats/abc/terminals/t1/stop", false), ("/api/chats/abc/title", false)] {
            assert_eq!(runs_unfenced(p), is, "{p}");
        }
        assert!(refusal("POST", "/api/study/questions/q1/answer").is_none());
        // A review card's answers (The Grid, step 5): an agent's question, a change staged for review.
        assert!(refusal("POST", "/api/questions/q1/answer").unwrap().contains("user's to answer"));
        assert!(refusal("POST", "/api/questions/q1/answer?x=1#y").is_some());
        for (m, p) in [("POST", "/api/staged-edits/e1/apply"), ("DELETE", "/api/staged-edits/e1"), ("POST", "/api/chats/abc/staged-edits/apply"), ("DELETE", "/api/chats/abc/staged-edits")] {
            assert!(refusal(m, p).unwrap().contains("review"), "{m} {p}");
        }
        for p in ["plans/p1/approve", "plans/p1/approve?x=1#y", "plans/p1/continue", "plans/p1/steps", "plans/p1/steps/s1/skip", "plans/p1/discard", "chats/abc/plan-mode", "chats/abc/plan-entry", "compete/r1/pick"] {
            assert!(refusal("POST", &format!("/api/{p}")).is_some(), "{p}");
        }
        for p in ["plans/p1/reject", "plans/p1/stop", "compete/r1/stop"] {
            assert!(refusal("POST", &format!("/api/{p}")).is_none(), "{p}: turning down and stopping are fine");
        }
        assert!(refusal("GET", "/api/plans/p1").is_none() && refusal("GET", "/api/chats/abc/plans/pending").is_none());
        assert!(refusal("GET", "/api/chats/abc/staged-edits").is_none() && refusal("GET", "/api/boards/b1/reviews").is_none(), "reading what waits is fine");
        // A message the user is holding back is not the model's to send (12).
        assert!(refusal("POST", "/api/chats/abc/pending/p1/send").is_some());
        // A microphone goes on when the user presses Record; stopping one is fine. Old results are deleted by their button.
        for p in ["/api/notebooks/n1/record", "/api/notebooks/n1/record?x=1#y"] {
            assert!(refusal("POST", p).unwrap().contains("press Record"), "{p}");
        }
        assert!(refusal("POST", "/api/notebooks/n1/record/stop").is_none() && refusal("GET", "/api/notebooks/n1/record/level").is_none());
        assert!(refusal("DELETE", "/api/old-results?files=3").unwrap().contains("Settings → Data") && refusal("GET", "/api/old-results").is_none());
        // Locking itself is allowed.
        assert!(refusal("POST", "/api/chats/abc/lock").is_none());
        // The host's agent answers on the host's computer, at their cost, to the user's name; what it said may be read.
        for p in ["/api/boards/b1/host-ask", "/api/boards/b1/host-ask/?x=1#y"] {
            assert!(refusal("POST", p).unwrap().contains("Ask the host's agent"), "{p}");
        }
        assert!(refusal("GET", "/api/boards/b1/host-ask").is_none() && refusal("POST", "/api/boards/b1/items").is_none());
        // Everything else is the API's business, not this file's.
        assert!(refusal("POST", "/api/settings/theme").is_none());
        assert!(refusal("POST", "/api/zones").is_none());
        assert!(refusal("POST", "/api/chats").is_none());
        // Sign-in and a goal's cards are the user's.
        assert!(refusal("POST", "/api/google/connect").unwrap().contains("Google"));
        assert!(refusal("POST", "/api/google/disconnect").is_some());
        assert!(refusal("POST", "/api/goal-cards/c1").unwrap().contains("cards"));
        assert!(refusal("POST", "/api/sync/apply").is_some() && refusal("GET", "/api/sync/changes").is_none());
        assert!(refusal("POST", "/api/goals/g1/apply").unwrap().contains("Apply") && refusal("GET", "/api/goals/g1/changes").is_none());
        assert!(refusal("POST", "/api/goals/g1/merge?x=1").unwrap().contains("Merge") && refusal("GET", "/api/goals/g1/merge").is_none());
        assert!(refusal("GET", "/api/google").is_none());
        for p in ["/api/connections/find", "/api/connections/check", "/api/connections/check?x=1#y"] {
            assert!(refusal("POST", p).unwrap().contains("Settings → Connections"), "{p}");
        }
        assert!(refusal("POST", "/api/triggers").is_none() && refusal("POST", "/api/goals/g1/resume").is_none());
        assert!(refusal("DELETE", "/api/goal-templates/t1").is_some() && refusal("POST", "/api/goal-templates").is_none());
        assert!(refusal("POST", "/api/triggers/t1/fire").unwrap().contains("Run once"));
        assert!(refusal("POST", "/api/trigger-runs/r1/stop").unwrap().contains("press Stop") && refusal("POST", "/api/chats/abc/stop").is_none());
        assert!(refusal("POST", "/api/trigger-runs/r1/retry").is_some() && refusal("POST", "/api/triggers/t1/board").is_none());
        // A file is written by the edit tools, under the user's edit rules; reading one is fine.
        assert!(refusal("PUT", "/api/fs/file").is_some());
        assert!(refusal("PUT", "/api/fs/file?x=1").is_some());
        assert!(refusal("POST", "/api/fs/file").is_some(), "nor a new one");
        assert!(refusal("GET", "/api/fs/file?path=/tmp/a").is_none());
    }

    #[tokio::test]
    async fn an_automations_chat_and_its_sub_agents_are_found() {
        let db = sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect("sqlite::memory:").await.unwrap();
        crate::db::MIGRATOR.run(&db).await.unwrap();
        sqlx::query("PRAGMA foreign_keys = OFF").execute(&db).await.unwrap();
        sqlx::query("INSERT INTO chats (id, title, created_at, updated_at) VALUES ('run', 't', 0, 0), ('sub', 't', 0, 0), ('other', 't', 0, 0)").execute(&db).await.unwrap();
        sqlx::query("UPDATE chats SET parent_chat_id = 'run' WHERE id = 'sub'").execute(&db).await.unwrap();
        let note = r#"[{"type":"hidden_text","text":"This message was sent by the trigger \"Nightly\" (webhook) at 2026-12-13 07:55"}]"#;
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m', 'run', 'user', ?1, 0)").bind(note).execute(&db).await.unwrap();
        sqlx::query("INSERT INTO messages (id, chat_id, role, content, created_at) VALUES ('m2', 'other', 'user', 'This message was sent by the trigger \"x\"', 0)").execute(&db).await.unwrap();
        assert!(in_automation(&db, "run").await);
        assert!(in_automation(&db, "sub").await, "a sub-agent of the step counts");
        assert!(!in_automation(&db, "other").await);
        // The run knows its chats itself, a try before this one's too, whatever is in them.
        for q in [
            "INSERT INTO triggers (id, name, kind, prompt, config, daily_cap_micros, as_schedule, created_at, updated_at) VALUES ('t', 'T', 'folder', 'p', '{}', NULL, 0, 0, 0), ('s', 'S', 'schedule', 'p', '{}', NULL, 1, 0, 0), ('c', 'C', 'schedule', 'p', '{}', 5, 1, 0, 0), ('m', 'M', 'schedule', 'p', '{}', NULL, 1, 0, 0)",
            "UPDATE triggers SET made_by = 't' WHERE id = 'm'",
            "INSERT INTO chats (id, title, created_at, updated_at) VALUES ('first', 't', 0, 0), ('again', 't', 0, 0), ('timed', 't', 0, 0), ('capped', 't', 0, 0), ('made', 't', 0, 0)",
            r#"INSERT INTO trigger_runs (id, trigger_id, fired_at, source, event, status, steps_log) VALUES ('r', 't', 0, 'x', '{}', 'running', '[{"chatId":"again","attempts":[{"chatId":"first"}]}]'), ('r2', 's', 0, 'x', '{}', 'running', '[{"chatId":"timed"}]'), ('r3', 'c', 0, 'x', '{}', 'running', '[{"chatId":"capped"}]'), ('r4', 'm', 0, 'x', '{}', 'running', '[{"chatId":"made"}]')"#,
        ] {
            sqlx::query(q).execute(&db).await.unwrap();
        }
        for (chat, found) in [("first", true), ("again", true), ("timed", false), ("capped", true), ("made", true), ("other", false)] {
            assert_eq!(in_automation(&db, chat).await, found, "{chat}");
        }
    }
}
